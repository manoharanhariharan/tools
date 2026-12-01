//! Kite market-data provider.
//!
//! Responsibilities:
//! * load the persisted web session (`LATEST_KITE_ENC_KEY`, user id);
//! * build the cross-broker instrument-token map from `STOCK.INSTRUMENT`;
//! * prove the session is still accepted before routing keys to Kite;
//! * own the live ticker task and translate Kite ticks into the app's frames.
//!
//! Tokens are never logged and never returned to the UI.

use crate::session;
use futures_util::StreamExt;
use fv_core::{Price, SymbolKey};
use fv_feed::kite::{
    KiteFeedCommand, KiteFeedState, KiteTick, KiteTickMode, KiteTickerConfig, KITE_WS_ROOT,
};
use fv_feed::Frame;
use fv_master::Instrument;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

/// Kite can carry far more instruments than the Shoonya web socket. This is the
/// planned overflow capacity, not a live subscription count.
const KITE_SECONDARY_CAPACITY: usize = 3_000;

#[derive(Clone)]
pub struct KiteSession {
    pub user_id: String,
    pub enc_token: String,
}

impl std::fmt::Debug for KiteSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiteSession")
            .field("user_id", &self.user_id)
            .field("enc_token", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Missing,
    Checking,
    Ready,
    Rejected,
    Unverified,
    Disabled,
}

impl SessionState {
    fn as_str(self) -> &'static str {
        match self {
            SessionState::Missing => "missing",
            SessionState::Checking => "checking",
            SessionState::Ready => "ready",
            SessionState::Rejected => "rejected",
            SessionState::Unverified => "unverified",
            SessionState::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct KiteStatusDto {
    /// A persisted session was found (it may still be rejected).
    pub configured: bool,
    /// Session accepted and the instrument map is available.
    pub ready: bool,
    pub user_id: Option<String>,
    pub ws_host: String,
    pub session_state: String,
    pub message: String,
    /// Instruments in the cross-broker token map.
    pub instruments: usize,
    /// Instruments currently subscribed on the Kite socket.
    pub subscribed: usize,
    pub connected: bool,
    pub last_error: Option<String>,
    pub secondary_capacity: usize,
}

pub struct KiteRuntime {
    pub initialized: bool,
    pub ready: bool,
    pub session: Option<KiteSession>,
    pub map: Option<Arc<KiteInstrumentMap>>,
    pub session_state: SessionState,
    pub message: String,
    pub connected: bool,
    pub subscribed: usize,
    pub last_error: Option<String>,
    /// Desired token set, so dynamic subscriptions keep the count honest.
    pub tokens: BTreeSet<u64>,
}

impl Default for KiteRuntime {
    fn default() -> Self {
        Self {
            initialized: false,
            ready: false,
            session: None,
            map: None,
            session_state: SessionState::Missing,
            message: "Kite session has not been checked yet.".to_string(),
            connected: false,
            subscribed: 0,
            last_error: None,
            tokens: BTreeSet::new(),
        }
    }
}

impl KiteRuntime {
    pub fn status(&self) -> KiteStatusDto {
        KiteStatusDto {
            configured: self.session.is_some(),
            ready: self.ready,
            user_id: self.session.as_ref().map(|session| session.user_id.clone()),
            ws_host: KITE_WS_ROOT.to_string(),
            session_state: self.session_state.as_str().to_string(),
            message: self.message.clone(),
            instruments: self.map.as_ref().map(|map| map.len()).unwrap_or(0),
            subscribed: self.subscribed,
            connected: self.connected,
            last_error: self.last_error.clone(),
            secondary_capacity: KITE_SECONDARY_CAPACITY,
        }
    }
}

pub fn status(state: &Arc<crate::AppState>) -> KiteStatusDto {
    state.kite.lock().unwrap().status()
}

/// True when the provider can serve ticks right now.
pub fn available(state: &Arc<crate::AppState>) -> bool {
    state.kite.lock().unwrap().ready
}

/// `FV_KITE_FEED=0` disables the provider; it is enabled by default now that the
/// live transport exists.
fn enabled() -> bool {
    env::var("FV_KITE_FEED")
        .map(|value| value.trim() != "0")
        .unwrap_or(true)
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

/// Normalize a token that may have travelled through a URL. Mirrors the sibling
/// `kite-client` so a rotated token is stored identically regardless of origin.
pub fn normalize_token(value: &str) -> String {
    value
        .replace("%2B", "+")
        .replace("%20", "+")
        .trim()
        .to_string()
}

pub fn credential_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(explicit) = env::var("KITE_CRED_PATH") {
        if !explicit.trim().is_empty() {
            paths.push(PathBuf::from(explicit));
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("kite-cred.json"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let mut current = Some(cwd.as_path());
        for _ in 0..4 {
            let Some(dir) = current else { break };
            paths.push(dir.join("kite-cred.json"));
            current = dir.parent();
        }
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        paths.push(PathBuf::from(home).join(".kite").join("kite-cred.json"));
    }
    paths.push(PathBuf::from("C:/repo/kite-cred.json"));
    paths
}

/// Read `authparams.user_id` (or `KITE_USERID`) from the first credential file.
pub fn user_id_from_file() -> Option<String> {
    for path in credential_paths() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let object = value.get("authparams").unwrap_or(&value);
        let user = object
            .get("user_id")
            .or_else(|| object.get("userid"))
            .or_else(|| object.get("KITE_USERID"))
            .or_else(|| object.get("uid"))
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(user) = user {
            return Some(user.to_string());
        }
    }
    None
}

/// Resolve the web session without ever logging in. A browser/TOTP login is the
/// sibling tool's job; this provider only adopts what is persisted.
pub async fn load_session() -> Result<KiteSession, String> {
    let values = session::config_values(&["LATEST_KITE_ENC_KEY", "KITE_USERID"]).await;

    let enc_token = env::var("FV_KITE_ENCTOKEN")
        .ok()
        .map(|value| normalize_token(&value))
        .filter(|value| !value.is_empty())
        .or_else(|| {
            values
                .get("LATEST_KITE_ENC_KEY")
                .map(|value| normalize_token(value))
                .filter(|value| !value.is_empty())
        })
        .ok_or("no LATEST_KITE_ENC_KEY in CONFIGS_GLOBAL (set it or FV_KITE_ENCTOKEN)")?;

    let user_id = env::var("KITE_USERID")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            values
                .get("KITE_USERID")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .or_else(user_id_from_file)
        .ok_or("no Kite user id (set KITE_USERID or add authparams.user_id to kite-cred.json)")?;

    Ok(KiteSession { user_id, enc_token })
}

// ---------------------------------------------------------------------------
// Instrument-token map
// ---------------------------------------------------------------------------

/// Cross-broker identity. Shoonya and Kite encode option symbols differently
/// (`NIFTY01DEC26C31050` vs `NIFTY26D0131050CE`), so matching is done on the
/// economic identity rather than the trading-symbol string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum KiteIdentity {
    Cash {
        exchange: String,
        symbol: String,
    },
    Index {
        exchange: String,
        symbol: String,
    },
    Future {
        exchange: String,
        underlying: String,
        expiry: String,
    },
    Option {
        exchange: String,
        underlying: String,
        expiry: String,
        strike: i64,
        kind: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct KiteInstrumentMap {
    by_identity: HashMap<KiteIdentity, u64>,
    /// Exact trading-symbol lookup. BSE derivatives carry an internal
    /// underlying code (`RELIOPT`) but the same trading symbol as Kite.
    by_symbol: HashMap<(String, String), u64>,
    skipped: usize,
}

impl KiteInstrumentMap {
    pub fn len(&self) -> usize {
        self.by_symbol.len()
    }

    pub fn skipped(&self) -> usize {
        self.skipped
    }

    #[cfg(test)]
    pub fn from_documents(documents: &[bson::Document]) -> Self {
        let mut map = KiteInstrumentMap::default();
        for document in documents {
            map.insert_document(document);
        }
        map
    }

    /// Insert one `INSTRUMENT` document. Returns `true` when it contributed at
    /// least one identity.
    pub fn insert_document(&mut self, document: &bson::Document) -> bool {
        let Some(exchange) = document
            .get_str("exchange")
            .ok()
            .map(|value| value.trim().to_ascii_uppercase())
            .filter(|value| !value.is_empty())
        else {
            self.skipped += 1;
            return false;
        };
        let Some(token) = document.get("instrument_token").and_then(as_u64) else {
            self.skipped += 1;
            return false;
        };
        let Some(trading_symbol) = document.get_str("tradingsymbol").ok() else {
            self.skipped += 1;
            return false;
        };

        let instrument_type = document
            .get_str("instrument_type")
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let segment = document
            .get_str("segment")
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let normalized_symbol = normalize_symbol(trading_symbol);
        let expiry = document.get("expiry").and_then(bson_date);
        let strike = document.get("strike").and_then(as_strike_paisa);
        let name = document.get_str("name").ok().map(normalize_symbol);

        let key_exchange = exchange.clone();
        // Exact symbols are enough for BSE derivatives (whose `name` is an
        // internal code) and for cash. Index them before the identity so a
        // document with incomplete derivative fields still contributes.
        self.by_symbol
            .insert((key_exchange.clone(), normalized_symbol), token);
        self.by_symbol
            .insert((key_exchange, cash_base(trading_symbol)), token);

        let identity = match instrument_type.as_str() {
            "CE" | "PE" => {
                let underlying = name.filter(|value| !value.is_empty());
                match (underlying, expiry) {
                    (Some(underlying), Some(expiry)) => Some(KiteIdentity::Option {
                        exchange,
                        underlying,
                        expiry,
                        strike: strike.unwrap_or(0),
                        kind: instrument_type,
                    }),
                    _ => None,
                }
            }
            "FUT" => {
                let underlying = name.filter(|value| !value.is_empty());
                match (underlying, expiry) {
                    (Some(underlying), Some(expiry)) => Some(KiteIdentity::Future {
                        exchange,
                        underlying,
                        expiry,
                    }),
                    _ => None,
                }
            }
            _ if segment == "INDICES" => Some(KiteIdentity::Index {
                exchange,
                symbol: normalize_symbol(trading_symbol),
            }),
            _ => Some(KiteIdentity::Cash {
                exchange,
                symbol: cash_base(trading_symbol),
            }),
        };

        if let Some(identity) = identity {
            self.by_identity.insert(identity, token);
        }
        true
    }

    /// Resolve an app instrument to its Kite `instrument_token`.
    ///
    /// Exact trading symbols are tried first (BSE derivatives and cash), then
    /// the economic identity (NSE options, where the two brokers encode expiry
    /// differently).
    pub fn resolve(&self, instrument: &Instrument) -> Option<u64> {
        let exchange = instrument.key.exchange().to_ascii_uppercase();
        let symbol = normalize_symbol(&instrument.trading_symbol);

        if let Some(token) = self.by_symbol.get(&(exchange.clone(), symbol.clone())) {
            return Some(*token);
        }
        if let Some(token) = self
            .by_symbol
            .get(&(exchange.clone(), cash_base(&instrument.trading_symbol)))
        {
            return Some(*token);
        }

        if fv_master::is_index(instrument) {
            if let Some(alias) = index_alias(&symbol) {
                return self
                    .by_symbol
                    .get(&(exchange.clone(), alias.clone()))
                    .copied()
                    .or_else(|| {
                        self.by_identity
                            .get(&KiteIdentity::Index {
                                exchange,
                                symbol: alias,
                            })
                            .copied()
                    });
            }
            return None;
        }

        if instrument.is_future() {
            return self
                .by_identity
                .get(&KiteIdentity::Future {
                    exchange,
                    underlying: underlying_of(instrument)?,
                    expiry: expiry_of(instrument)?,
                })
                .copied();
        }

        if instrument.is_option() {
            let kind = match instrument.strike_type {
                fv_master::StrikeType::Call => "CE",
                fv_master::StrikeType::Put => "PE",
                fv_master::StrikeType::Other => return None,
            };
            return self
                .by_identity
                .get(&KiteIdentity::Option {
                    exchange,
                    underlying: underlying_of(instrument)?,
                    expiry: expiry_of(instrument)?,
                    strike: strike_paisa(instrument.strike),
                    kind: kind.to_string(),
                })
                .copied();
        }

        self.by_identity
            .get(&KiteIdentity::Cash {
                exchange,
                symbol: cash_base(&instrument.trading_symbol),
            })
            .copied()
    }
}

fn normalize_symbol(value: &str) -> String {
    value
        .trim()
        .to_ascii_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Remove the Finvasia series suffix (`RELIANCE-EQ` → `RELIANCE`). Only known
/// suffixes are stripped so symbols that legitimately contain a dash
/// (`BAJAJ-AUTO`) survive.
fn cash_base(value: &str) -> String {
    let normalized = normalize_symbol(value);
    for suffix in ["-EQ", "-BE", "-BZ", "-E1", "-E2", "-N1", "-N2"] {
        if let Some(base) = normalized.strip_suffix(suffix) {
            if !base.is_empty() {
                return base.to_string();
            }
        }
    }
    normalized
}

fn index_alias(symbol: &str) -> Option<String> {
    let alias = match symbol {
        "NIFTY FIN SERVICES" | "NIFTY FINANCIAL SERVICES" => "NIFTY FIN SERVICE",
        "NIFTY MIDCAP SELECT" | "NIFTY MIDCAP SELECT 50" => "NIFTY MID SELECT",
        "NIFTY BANK" | "BANK NIFTY" => "NIFTY BANK",
        _ => return None,
    };
    Some(alias.to_string())
}

fn underlying_of(instrument: &Instrument) -> Option<String> {
    instrument
        .underlying
        .as_deref()
        .map(normalize_symbol)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            instrument
                .name
                .as_deref()
                .map(normalize_symbol)
                .filter(|value| !value.is_empty())
        })
}

fn expiry_of(instrument: &Instrument) -> Option<String> {
    instrument.expiry.as_deref().and_then(normalize_expiry)
}

fn normalize_expiry(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.len() >= 10 {
        let date = &trimmed[..10];
        if date.as_bytes().get(4) == Some(&b'-') && date.as_bytes().get(7) == Some(&b'-') {
            return Some(date.to_string());
        }
    }
    None
}

fn strike_paisa(strike: Price) -> i64 {
    strike.to_paisa()
}

fn as_u64(value: &bson::Bson) -> Option<u64> {
    match value {
        bson::Bson::Int32(value) if *value >= 0 => Some(*value as u64),
        bson::Bson::Int64(value) if *value >= 0 => Some(*value as u64),
        bson::Bson::Double(value) if *value >= 0.0 => Some(*value as u64),
        bson::Bson::String(value) => value.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn as_strike_paisa(value: &bson::Bson) -> Option<i64> {
    match value {
        bson::Bson::Int32(value) => Some(i64::from(*value) * 100),
        bson::Bson::Int64(value) => Some(value.saturating_mul(100)),
        bson::Bson::Double(value) => Some((value * 100.0).round() as i64),
        bson::Bson::String(value) => value
            .trim()
            .parse::<f64>()
            .ok()
            .map(|value| (value * 100.0).round() as i64),
        _ => None,
    }
}

fn bson_date(value: &bson::Bson) -> Option<String> {
    match value {
        bson::Bson::DateTime(value) => {
            let millis = value.timestamp_millis();
            chrono::DateTime::from_timestamp_millis(millis)
                .map(|value| value.date_naive().format("%Y-%m-%d").to_string())
        }
        bson::Bson::String(value) => normalize_expiry(value),
        _ => None,
    }
}

/// Read every `STOCK.INSTRUMENT` row once and build the identity→token map.
pub async fn load_instrument_map() -> Result<KiteInstrumentMap, String> {
    use bson::doc;
    use mongodb::Client;

    let uri = env::var("FV_MONGO_URI").unwrap_or_else(|_| "mongodb://127.0.0.1:27017".to_string());
    let database = env::var("FV_MONGO_DB").unwrap_or_else(|_| "STOCK".to_string());

    let client = Client::with_uri_str(&uri)
        .await
        .map_err(|error| format!("mongo: {error}"))?;
    let collection = client
        .database(&database)
        .collection::<bson::Document>("INSTRUMENT");
    let mut cursor = collection
        .find(doc! {})
        .projection(doc! {
            "_id": 0,
            "exchange": 1,
            "instrument_token": 1,
            "tradingsymbol": 1,
            "name": 1,
            "expiry": 1,
            "strike": 1,
            "instrument_type": 1,
            "segment": 1,
        })
        .batch_size(5_000)
        .await
        .map_err(|error| format!("INSTRUMENT: {error}"))?;

    let mut map = KiteInstrumentMap::default();
    while let Some(item) = cursor.next().await {
        let document = item.map_err(|error| format!("INSTRUMENT cursor: {error}"))?;
        map.insert_document(&document);
    }
    drop(cursor);
    client.shutdown().await;
    tracing::info!(
        mapped = map.len(),
        skipped = map.skipped(),
        "Kite instrument map built"
    );
    Ok(map)
}

// ---------------------------------------------------------------------------
// Readiness
// ---------------------------------------------------------------------------

/// Load the session and instrument map once, then prove the session opens a
/// ticker socket. Idempotent and safe to await from the live-connect path.
pub async fn ensure_ready(state: &Arc<crate::AppState>) -> bool {
    if !enabled() {
        let mut runtime = state.kite.lock().unwrap();
        if !runtime.initialized {
            runtime.initialized = true;
            runtime.ready = false;
            runtime.session_state = SessionState::Disabled;
            runtime.message = "Kite feed disabled (FV_KITE_FEED=0).".to_string();
        }
        return false;
    }

    {
        let runtime = state.kite.lock().unwrap();
        if runtime.initialized {
            return runtime.ready;
        }
    }

    let _guard = state.kite_init.lock().await;
    {
        let runtime = state.kite.lock().unwrap();
        if runtime.initialized {
            return runtime.ready;
        }
    }
    {
        let mut runtime = state.kite.lock().unwrap();
        runtime.session_state = SessionState::Checking;
        runtime.message = "Checking the persisted Kite session...".to_string();
    }

    let (session_result, map_result) = tokio::join!(load_session(), load_instrument_map());

    let mut map_error = None;
    let map = match map_result {
        Ok(map) => Some(Arc::new(map)),
        Err(error) => {
            tracing::warn!(%error, "Kite instrument map unavailable");
            map_error = Some(error);
            None
        }
    };

    let mut session = None;
    let session_state;
    let mut message;

    match session_result {
        Ok(resolved) => {
            session = Some(resolved.clone());
            if crate::offline_mode() {
                session_state = SessionState::Unverified;
                message = "Offline mode: the Kite session was read but not verified.".to_string();
            } else {
                let config = KiteTickerConfig::new(&resolved.user_id, &resolved.enc_token);
                match fv_feed::kite::probe(&config).await {
                    Ok(()) => {
                        session_state = SessionState::Ready;
                        message = "Kite session accepted.".to_string();
                    }
                    Err(error) => {
                        session_state = SessionState::Rejected;
                        message = error.to_string();
                    }
                }
            }
        }
        Err(error) => {
            session_state = SessionState::Missing;
            message = error;
        }
    }

    if let Some(error) = map_error {
        message = format!("{message} Instrument map unavailable: {error}");
    }

    let ready = session_state == SessionState::Ready && map.is_some();
    if ready {
        message = "Kite session accepted and the instrument map is loaded.".to_string();
    } else if session_state == SessionState::Missing {
        message = format!("{message} Kite-mapped instruments will use the default broker.");
    } else if session_state == SessionState::Rejected {
        message = format!(
            "{message} Kite-mapped instruments will use the default broker until the session is refreshed."
        );
    }

    let mut runtime = state.kite.lock().unwrap();
    runtime.initialized = true;
    runtime.ready = ready;
    runtime.session = session;
    runtime.map = map;
    runtime.session_state = session_state;
    runtime.message = message;
    runtime.last_error = if session_state == SessionState::Rejected {
        Some(runtime.message.clone())
    } else {
        None
    };
    drop(runtime);

    tracing::info!(
        ready,
        state = session_state.as_str(),
        "Kite provider readiness resolved"
    );
    ready
}

// ---------------------------------------------------------------------------
// Live provider
// ---------------------------------------------------------------------------

/// Resolve one app key to a Kite token using the loaded map.
pub fn resolve_token(state: &Arc<crate::AppState>, key: &SymbolKey) -> Option<u64> {
    let map = {
        let runtime = state.kite.lock().unwrap();
        runtime.map.clone()?
    };
    let market = state.market.lock().unwrap();
    let instrument = market.master()?.get(key)?;
    map.resolve(instrument)
}

/// Start the ticker for `keys`. Returns how many instruments were mapped.
pub fn start_provider(
    state: &Arc<crate::AppState>,
    app: &AppHandle,
    keys: &[SymbolKey],
) -> Result<usize, String> {
    let (session, map) = {
        let runtime = state.kite.lock().unwrap();
        (runtime.session.clone(), runtime.map.clone())
    };
    let session = session.ok_or("Kite session is not loaded")?;
    let map = map.ok_or("Kite instrument map is not loaded")?;

    let mut tokens: Vec<u64> = Vec::new();
    let mut by_token: HashMap<u64, (SymbolKey, String)> = HashMap::new();
    let mut skipped: Vec<String> = Vec::new();
    {
        let market = state.market.lock().unwrap();
        let master = market.master().ok_or("instrument master is not loaded")?;
        for key in keys {
            let Some(instrument) = master.get(key) else {
                skipped.push(key.as_wire());
                continue;
            };
            let Some(token) = map.resolve(instrument) else {
                skipped.push(key.as_wire());
                continue;
            };
            if by_token
                .insert(token, (key.clone(), instrument.trading_symbol.clone()))
                .is_none()
            {
                tokens.push(token);
            }
        }
    }

    if !skipped.is_empty() {
        tracing::warn!(
            skipped = skipped.len(),
            sample = ?skipped.iter().take(5).collect::<Vec<_>>(),
            "Kite keys without an instrument-token match"
        );
    }

    let subscribed = tokens.len();
    let token_set: BTreeSet<u64> = tokens.iter().copied().collect();
    let config = KiteTickerConfig::new(&session.user_id, &session.enc_token);
    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel::<KiteFeedCommand>();
    *state.kite_cmd.lock().unwrap() = Some(command_tx);

    let tx = state.tx.clone();
    let runtime = state.clone();
    let status_state = state.clone();
    let handle = app.clone();
    let status_handle = app.clone();
    let producer = tauri::async_runtime::spawn(async move {
        let result = fv_feed::kite::run_forever(
            config,
            tokens,
            move |tick| {
                if let Some((key, symbol)) = by_token.get(&u64::from(tick.instrument_token)) {
                    let frame = tick_frame(&tick, key, symbol);
                    let _ = tx.send(frame);
                }
            },
            move |event| apply_state(&runtime, &handle, event),
            command_rx,
        )
        .await;

        {
            let mut guard = status_state.kite.lock().unwrap();
            guard.connected = false;
            guard.subscribed = 0;
            if let Err(error) = result {
                guard.last_error = Some(error.to_string());
            }
        }
        let _ = status_handle.emit("kite:status", status_of(&status_state));
    });
    *state.kite_producer.lock().unwrap() = Some(producer);

    {
        let mut runtime = state.kite.lock().unwrap();
        runtime.subscribed = subscribed;
        runtime.tokens = token_set;
        runtime.connected = false;
        runtime.last_error = None;
    }
    let _ = app.emit("kite:status", status_of(state));
    Ok(subscribed)
}

fn status_of(state: &Arc<crate::AppState>) -> KiteStatusDto {
    state.kite.lock().unwrap().status()
}

fn apply_state(state: &Arc<crate::AppState>, app: &AppHandle, event: KiteFeedState) {
    let mut notice = None;
    let mut connected = false;
    {
        let mut runtime = state.kite.lock().unwrap();
        match event {
            KiteFeedState::Connected => {
                runtime.connected = true;
                runtime.last_error = None;
                connected = true;
                tracing::info!(subscribed = runtime.subscribed, "Kite feed connected");
            }
            KiteFeedState::Rejected { message } => {
                runtime.connected = false;
                runtime.ready = false;
                runtime.session_state = SessionState::Rejected;
                runtime.last_error = Some(message.clone());
                notice = Some(message);
            }
            KiteFeedState::Error { message } => {
                runtime.connected = false;
                runtime.last_error = Some(message.clone());
                notice = Some(message);
            }
            KiteFeedState::Reconnecting { attempt } => {
                runtime.connected = false;
                tracing::info!(attempt, "Kite feed reconnecting");
            }
        }
    }
    if connected {
        // With Shoonya holding zero keys (all routed to Kite), this is the only
        // signal that the market-data side is actually live.
        state.market.lock().unwrap().set_connected(true);
    }
    if let Some(message) = notice {
        let _ = app.emit("kite:error", message);
    }
    let _ = app.emit("kite:status", status_of(state));
}

/// Translate one Kite tick into the app's existing quote frame, keyed by the
/// Shoonya identity the rest of the terminal already understands.
fn tick_frame(tick: &KiteTick, key: &SymbolKey, symbol: &str) -> Frame {
    let depth = tick.depth.as_ref();
    let touchline = fv_feed::Touchline {
        kind: "tk".to_string(),
        exchange: Some(key.exchange().to_string()),
        token: Some(key.token().to_string()),
        trading_symbol: Some(symbol.to_string()),
        ltp: tick.last_price,
        pct_change: tick
            .last_price
            .zip(tick.close)
            .and_then(|(last, close)| fv_feed::kite::percent_change(last, close)),
        open: tick.open,
        high: tick.high,
        low: tick.low,
        close: tick.close,
        avg_price: tick.average_traded_price,
        volume: tick.volume_traded,
        oi: tick.oi,
        best_bid: depth
            .and_then(|depth| depth.buy.first())
            .map(|level| level.price),
        best_bid_qty: depth
            .and_then(|depth| depth.buy.first())
            .map(|level| level.quantity),
        best_ask: depth
            .and_then(|depth| depth.sell.first())
            .map(|level| level.price),
        best_ask_qty: depth
            .and_then(|depth| depth.sell.first())
            .map(|level| level.quantity),
        feed_time: tick.exchange_timestamp,
        ..fv_feed::Touchline::default()
    };

    match tick.mode {
        KiteTickMode::Full => Frame::Snapshot(touchline),
        KiteTickMode::Quote | KiteTickMode::Ltp => Frame::Diff(touchline),
    }
}

pub fn stop(state: &Arc<crate::AppState>) {
    if let Some(handle) = state.kite_producer.lock().unwrap().take() {
        handle.abort();
    }
    if let Some(command) = state.kite_cmd.lock().unwrap().take() {
        let _ = command.send(KiteFeedCommand::Shutdown);
    }
    let mut runtime = state.kite.lock().unwrap();
    runtime.connected = false;
    runtime.subscribed = 0;
    runtime.tokens.clear();
}

/// Keep the status count in step with dynamic watch changes.
pub fn note_tokens(state: &Arc<crate::AppState>, subscribe: &[u64], unsubscribe: &[u64]) {
    let mut runtime = state.kite.lock().unwrap();
    for token in subscribe {
        runtime.tokens.insert(*token);
    }
    for token in unsubscribe {
        runtime.tokens.remove(token);
    }
    runtime.subscribed = runtime.tokens.len();
}

#[cfg(test)]
mod tests {
    use super::*;
    use bson::doc;
    use fv_master::StrikeType;
    use std::time::Duration;

    #[allow(clippy::too_many_arguments)]
    fn instrument(
        exchange: &str,
        token: &str,
        trading_symbol: &str,
        instrument_type: &str,
        underlying: Option<&str>,
        expiry: Option<&str>,
        strike: &str,
        strike_type: StrikeType,
    ) -> Instrument {
        Instrument {
            key: SymbolKey::new(exchange, token).unwrap(),
            trading_symbol: trading_symbol.to_string(),
            name: underlying.map(str::to_string),
            underlying: underlying.map(str::to_string),
            expiry: expiry.map(str::to_string),
            strike: Price::parse(strike).unwrap(),
            strike_type,
            lot_size: 1,
            instrument_type: instrument_type.to_string(),
            segment: Some(format!("{exchange}-EQ")),
            tick_size: None,
        }
    }

    fn map() -> KiteInstrumentMap {
        KiteInstrumentMap::from_documents(&[
            doc! {
                "exchange": "NSE",
                "instrument_token": 256265i64,
                "tradingsymbol": "NIFTY 50",
                "name": "NIFTY 50",
                "instrument_type": "EQ",
                "segment": "INDICES",
            },
            doc! {
                "exchange": "NSE",
                "instrument_token": 738561i64,
                "tradingsymbol": "RELIANCE",
                "name": "RELIANCE INDUSTRIES",
                "instrument_type": "EQ",
                "segment": "NSE-EQ",
            },
            doc! {
                "exchange": "NFO",
                "instrument_token": 15072002i64,
                "tradingsymbol": "NIFTY26DECFUT",
                "name": "NIFTY",
                "instrument_type": "FUT",
                "expiry": bson::DateTime::from_millis(1_798_502_400_000i64),
                "segment": "NFO-FUT",
            },
            doc! {
                "exchange": "NFO",
                "instrument_token": 16416002i64,
                "tradingsymbol": "NIFTY26DEC26150CE",
                "name": "NIFTY",
                "instrument_type": "CE",
                "expiry": bson::DateTime::from_millis(1_798_502_400_000i64),
                "strike": 26150i64,
                "segment": "NFO-OPT",
            },
            doc! {
                "exchange": "NFO",
                "instrument_token": 16416258i64,
                "tradingsymbol": "NIFTY26DEC26150PE",
                "name": "NIFTY",
                "instrument_type": "PE",
                "expiry": bson::DateTime::from_millis(1_798_502_400_000i64),
                "strike": 26150i64,
                "segment": "NFO-OPT",
            },
        ])
    }

    #[test]
    fn token_normalization_decodes_url_escapes() {
        assert_eq!(normalize_token("  abc%2Bdef%20ghi  "), "abc+def+ghi");
        assert_eq!(normalize_token("abc+def"), "abc+def");
    }

    #[test]
    fn cash_base_only_strips_known_series() {
        assert_eq!(cash_base("RELIANCE-EQ"), "RELIANCE");
        assert_eq!(cash_base("aartech"), "AARTECH");
        assert_eq!(cash_base("BAJAJ-AUTO"), "BAJAJ-AUTO");
    }

    #[test]
    fn index_alias_handles_finvasia_spelling() {
        assert_eq!(
            index_alias("NIFTY FIN SERVICES").as_deref(),
            Some("NIFTY FIN SERVICE")
        );
        assert_eq!(index_alias("NIFTY 50"), None);
    }

    #[test]
    fn resolves_index_cash_future_and_options() {
        let map = map();

        let index = instrument(
            "NSE",
            "26000",
            "Nifty 50",
            "EQ",
            None,
            None,
            "0",
            StrikeType::Other,
        );
        assert_eq!(map.resolve(&index), Some(256265));

        let cash = instrument(
            "NSE",
            "2885",
            "RELIANCE-EQ",
            "EQ",
            Some("RELIANCE"),
            None,
            "0",
            StrikeType::Other,
        );
        assert_eq!(map.resolve(&cash), Some(738561));

        let future = instrument(
            "NFO",
            "71505",
            "NIFTY29DEC26FUT",
            "FUT",
            Some("NIFTY"),
            Some("2026-12-29"),
            "0",
            StrikeType::Other,
        );
        assert_eq!(map.resolve(&future), Some(15072002));

        let option = instrument(
            "NFO",
            "71506",
            "NIFTY29DEC26C26150",
            "CE",
            Some("NIFTY"),
            Some("2026-12-29"),
            "26150",
            StrikeType::Call,
        );
        assert_eq!(map.resolve(&option), Some(16416002));

        let put = instrument(
            "NFO",
            "71507",
            "NIFTY29DEC26P26150",
            "PE",
            Some("NIFTY"),
            Some("2026-12-29"),
            "26150",
            StrikeType::Put,
        );
        assert_eq!(map.resolve(&put), Some(16416258));
    }

    #[test]
    fn resolves_the_finvasia_fin_services_index_alias() {
        let map = KiteInstrumentMap::from_documents(&[doc! {
            "exchange": "NSE",
            "instrument_token": 257801i64,
            "tradingsymbol": "NIFTY FIN SERVICE",
            "instrument_type": "EQ",
            "segment": "INDICES",
        }]);
        let index = instrument(
            "NSE",
            "26037",
            "Nifty Fin Services",
            "EQ",
            None,
            None,
            "0",
            StrikeType::Other,
        );
        assert_eq!(map.resolve(&index), Some(257801));
    }

    #[test]
    fn unmatched_instruments_return_none() {
        let map = map();
        let unknown = instrument(
            "NSE",
            "9999",
            "UNKNOWN-EQ",
            "EQ",
            Some("UNKNOWN"),
            None,
            "0",
            StrikeType::Other,
        );
        assert_eq!(map.resolve(&unknown), None);
    }

    #[test]
    fn exact_symbol_matches_bse_derivatives_with_internal_underlying_codes() {
        let map = KiteInstrumentMap::from_documents(&[doc! {
            "exchange": "BFO",
            "instrument_token": 4242i64,
            "tradingsymbol": "RELIANCE26DEC1090CE",
            "name": "RELIANCE INDUSTRIES",
            "instrument_type": "CE",
            "expiry": bson::DateTime::from_millis(1_798_502_400_000i64),
            "strike": 1090i64,
            "segment": "BFO-OPT",
        }]);
        // Finvasia reports the internal code `RELIOPT`, not `RELIANCE`.
        let instrument = instrument(
            "BFO",
            "123",
            "RELIANCE26DEC1090CE",
            "CE",
            Some("RELIOPT"),
            Some("2026-12-31"),
            "1090",
            StrikeType::Call,
        );
        assert_eq!(map.resolve(&instrument), Some(4242));
    }

    #[test]
    fn malformed_documents_are_skipped() {
        let mut map = KiteInstrumentMap::default();
        assert!(!map.insert_document(&doc! { "exchange": "NSE" }));
        assert!(!map.insert_document(&doc! { "instrument_token": 1i64 }));
        assert!(map.insert_document(&doc! {
            "exchange": "NSE",
            "instrument_token": 1i64,
            "tradingsymbol": "ABC",
            "instrument_type": "EQ",
            "segment": "NSE-EQ",
        }));
        assert_eq!(map.len(), 1);
        assert_eq!(map.skipped(), 2);
    }

    /// Manual session probe used while validating the venue handshake.
    ///
    /// `cargo test -p h-finvasia-desktop probe_real_session -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "requires the persisted Kite session"]
    async fn probe_real_session() {
        let session = load_session().await.expect("Kite session");
        let config = KiteTickerConfig::new(&session.user_id, &session.enc_token);
        let result = fv_feed::kite::probe(&config).await;
        println!("user={} probe={result:?}", session.user_id);
        assert!(result.is_ok());
    }

    #[test]
    fn kite_tick_becomes_a_frame_keyed_by_the_app_symbol() {
        use fv_feed::kite::{KiteDepth, KiteDepthLevel};

        let tick = KiteTick {
            instrument_token: 12_263_938,
            mode: KiteTickMode::Full,
            tradable: true,
            last_price: Some(Price::parse("150.25").unwrap()),
            last_traded_quantity: Some(10),
            average_traded_price: Some(Price::parse("150.00").unwrap()),
            volume_traded: Some(1_000),
            total_buy_quantity: Some(700),
            total_sell_quantity: Some(800),
            open: Some(Price::parse("140.00").unwrap()),
            high: Some(Price::parse("155.00").unwrap()),
            low: Some(Price::parse("139.00").unwrap()),
            close: Some(Price::parse("100.00").unwrap()),
            last_trade_time: Some(1_700_000_000),
            exchange_timestamp: Some(1_700_000_001),
            oi: Some(12_345),
            oi_day_high: Some(12_500),
            oi_day_low: Some(12_000),
            depth: Some(KiteDepth {
                buy: vec![KiteDepthLevel {
                    quantity: 100,
                    price: Price::parse("150.20").unwrap(),
                    orders: 2,
                }],
                sell: vec![KiteDepthLevel {
                    quantity: 90,
                    price: Price::parse("150.30").unwrap(),
                    orders: 3,
                }],
            }),
        };
        let key = SymbolKey::new("NFO", "47906").unwrap();
        let Frame::Snapshot(touchline) = tick_frame(&tick, &key, "NIFTY01DEC26C26150") else {
            panic!("full ticks must replace the quote");
        };
        assert_eq!(touchline.symbol().unwrap().as_wire(), "NFO|47906");
        assert_eq!(
            touchline.trading_symbol.as_deref(),
            Some("NIFTY01DEC26C26150")
        );
        assert_eq!(touchline.ltp.unwrap().format(2), "150.25");
        assert_eq!(touchline.close.unwrap().format(2), "100.00");
        assert_eq!(touchline.pct_change.unwrap().format(2), "50.25");
        assert_eq!(touchline.volume, Some(1_000));
        assert_eq!(touchline.oi, Some(12_345));
        assert_eq!(touchline.best_bid.unwrap().format(2), "150.20");
        assert_eq!(touchline.best_ask.unwrap().format(2), "150.30");
        assert_eq!(touchline.feed_time, Some(1_700_000_001));
    }

    #[test]
    fn partial_kite_ticks_merge_instead_of_resetting() {
        let tick = KiteTick {
            instrument_token: 256_265,
            mode: KiteTickMode::Ltp,
            tradable: false,
            last_price: Some(Price::parse("23406.85").unwrap()),
            last_traded_quantity: None,
            average_traded_price: None,
            volume_traded: None,
            total_buy_quantity: None,
            total_sell_quantity: None,
            open: None,
            high: None,
            low: None,
            close: None,
            last_trade_time: None,
            exchange_timestamp: None,
            oi: None,
            oi_day_high: None,
            oi_day_low: None,
            depth: None,
        };
        let key = SymbolKey::new("NSE", "26000").unwrap();
        let frame = tick_frame(&tick, &key, "Nifty 50");
        assert!(matches!(frame, Frame::Diff(_)));
    }

    /// Manual venue check: prove the persisted session opens and subscribes a
    /// real ticker. Safe outside market hours (no orders, no REST calls).
    ///
    /// `cargo test -p h-finvasia-desktop live_provider_connects -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "opens a real Kite websocket"]
    async fn live_provider_connects_to_the_venue() {
        let session = load_session().await.expect("Kite session");
        let config = KiteTickerConfig::new(&session.user_id, &session.enc_token);
        let (state_tx, mut state_rx) = tokio::sync::mpsc::unbounded_channel();
        let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
        let client = tokio::spawn(fv_feed::kite::run_forever(
            config,
            vec![256_265],
            |_tick| {},
            move |state| {
                let _ = state_tx.send(state);
            },
            command_rx,
        ));

        let connected = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                match state_rx.recv().await {
                    Some(KiteFeedState::Connected) => return true,
                    Some(KiteFeedState::Rejected { message }) => {
                        println!("rejected: {message}");
                        return false;
                    }
                    Some(_) => continue,
                    None => return false,
                }
            }
        })
        .await
        .expect("connection state");
        let _ = command_tx.send(KiteFeedCommand::Shutdown);
        let _ = tokio::time::timeout(Duration::from_secs(5), client).await;
        assert!(connected, "the persisted Kite session should connect");
    }

    /// Manual integration check against the operator's local `STOCK` database.
    ///
    /// `cargo test -p h-finvasia-desktop real_mongo_map -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "requires the local MongoDB STOCK collections"]
    async fn real_mongo_map_resolves_known_instruments() {
        use fv_master::mongo::{load_master, MasterConfig};

        let map = load_instrument_map().await.expect("instrument map");
        let master = load_master(&MasterConfig::from_env())
            .await
            .expect("instrument master");

        let required = ["NSE|26000", "NSE|2885", "NFO|47906"];
        for wire in required {
            let key = SymbolKey::parse(wire).unwrap();
            let instrument = master.get(&key).expect("master instrument");
            let token = map.resolve(instrument);
            println!("{wire} {} -> {token:?}", instrument.trading_symbol);
            assert!(token.is_some(), "{wire} should resolve to a Kite token");
        }

        // The fallback sample from the routing work: BSE cash equity.
        if let Some(instrument) = master.get(&SymbolKey::parse("BSE|542580").unwrap()) {
            println!(
                "BSE|542580 {} -> {:?}",
                instrument.trading_symbol,
                map.resolve(instrument)
            );
        }
    }
}
