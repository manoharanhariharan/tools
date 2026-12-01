//! Kite Connect web-ticker protocol.
//!
//! The web ticker used by `kite.zerodha.com` authenticates in the URL (the
//! `enctoken` cookie value) and speaks a small JSON control protocol plus a
//! binary tick protocol. This module owns both halves:
//!
//! ```text
//! wss://ws.zerodha.com/?api_key=kitefront&user_id=<KITE_USERID>
//!   &enctoken=<percent-encoded enctoken>&uid=<millis>
//!   &user-agent=kite3-web&version=3.0.0
//! ```
//!
//! Tick packets are big-endian and concatenated inside one websocket frame:
//!
//! ```text
//! [u16 packet_count] ([u16 packet_len] [packet])*
//! packet = [u32 instrument_token] [payload]
//! ```
//!
//! Packet sizes handled here are the ones the Kite web client emits:
//! `8` (LTP), `28`/`32` (index quote), `44` (full) and `184` (full + depth).

use crate::FeedError;
use fv_core::Price;

/// Web ticker root used by Kite web sessions.
pub const KITE_WS_ROOT: &str = "wss://ws.zerodha.com/";
/// Fixed app key used by the Kite web ticker.
pub const KITE_API_KEY: &str = "kitefront";
/// Web client identity sent in the URL and as a header.
pub const KITE_USER_AGENT: &str = "kite3-web";
/// Web client protocol version.
pub const KITE_VERSION: &str = "3.0.0";

/// The venue accepts large token lists, but smaller frames are kinder to the
/// socket and make partial failures easier to reason about.
pub const KITE_TOKENS_PER_FRAME: usize = 500;

/// Configuration needed to open a Kite web ticker. The `enc_token` is the
/// `LATEST_KITE_ENC_KEY` value, never the public session token.
#[derive(Clone, PartialEq, Eq)]
pub struct KiteTickerConfig {
    pub user_id: String,
    pub enc_token: String,
    pub root: String,
    pub api_key: String,
    pub user_agent: String,
    pub version: String,
}

impl std::fmt::Debug for KiteTickerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiteTickerConfig")
            .field("user_id", &self.user_id)
            .field("enc_token", &"<redacted>")
            .field("root", &self.root)
            .field("api_key", &self.api_key)
            .field("user_agent", &self.user_agent)
            .field("version", &self.version)
            .finish()
    }
}

impl KiteTickerConfig {
    pub fn new(user_id: impl Into<String>, enc_token: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            enc_token: enc_token.into(),
            root: KITE_WS_ROOT.to_string(),
            api_key: KITE_API_KEY.to_string(),
            user_agent: KITE_USER_AGENT.to_string(),
            version: KITE_VERSION.to_string(),
        }
    }

    pub fn websocket_url(&self) -> String {
        self.websocket_url_at(now_millis())
    }

    /// Deterministic URL builder used by tests.
    pub fn websocket_url_at(&self, uid_millis: u128) -> String {
        format!(
            "{root}?api_key={api}&user_id={user}&enctoken={token}&uid={uid}&user-agent={ua}&version={version}",
            root = self.root,
            api = encode_component(&self.api_key),
            user = encode_component(&self.user_id),
            token = encode_component(&self.enc_token),
            uid = uid_millis,
            ua = encode_component(&self.user_agent),
            version = encode_component(&self.version),
        )
    }

    /// Headers required by the web ticker. The caller adds these when opening
    /// the socket; this function never performs I/O.
    pub fn headers(&self) -> [(&'static str, String); 2] {
        [
            ("X-Kite-Version", "3".to_string()),
            ("User-Agent", self.user_agent.clone()),
        ]
    }
}

/// `{"a":"subscribe","v":[token,...]}` for the Kite binary ticker.
pub fn subscribe_frame(tokens: &[u64]) -> String {
    json_frame(
        "subscribe",
        tokens
            .iter()
            .map(|token| serde_json::json!(token))
            .collect(),
    )
}

/// `{"a":"unsubscribe","v":[token,...]}`.
pub fn unsubscribe_frame(tokens: &[u64]) -> String {
    json_frame(
        "unsubscribe",
        tokens
            .iter()
            .map(|token| serde_json::json!(token))
            .collect(),
    )
}

/// `{"a":"mode","v":["full",[token,...]]}`. Full mode carries depth and OI.
///
/// The value after the mode name is a nested array, matching the official web
/// and Python clients.
pub fn mode_full_frame(tokens: &[u64]) -> String {
    let values = serde_json::json!([
        "full",
        tokens
            .iter()
            .map(|token| serde_json::json!(token))
            .collect::<Vec<_>>()
    ]);
    json_frame("mode", values)
}

fn json_frame(action: &str, values: serde_json::Value) -> String {
    serde_json::json!({ "a": action, "v": values }).to_string()
}

fn chunked_frames(tokens: &[u64], build: fn(&[u64]) -> String) -> Vec<String> {
    tokens
        .chunks(KITE_TOKENS_PER_FRAME)
        .filter(|chunk| !chunk.is_empty())
        .map(build)
        .collect()
}

pub fn subscribe_frames(tokens: &[u64]) -> Vec<String> {
    chunked_frames(tokens, subscribe_frame)
}

pub fn unsubscribe_frames(tokens: &[u64]) -> Vec<String> {
    chunked_frames(tokens, unsubscribe_frame)
}

pub fn mode_full_frames(tokens: &[u64]) -> Vec<String> {
    chunked_frames(tokens, mode_full_frame)
}

/// Split an instrument list between the primary feed and a secondary feed.
/// The primary keeps at most `primary_limit` keys; the remainder is returned in
/// order for the secondary provider. Used when Shoonya's 100-instrument budget
/// is full and a Kite feed can carry the overflow.
pub fn split_for_providers(primary_limit: usize, keys: Vec<String>) -> (Vec<String>, Vec<String>) {
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    for key in keys {
        if primary.len() < primary_limit {
            primary.push(key);
        } else {
            secondary.push(key);
        }
    }
    (primary, secondary)
}

// ---------------------------------------------------------------------------
// Binary ticks
// ---------------------------------------------------------------------------

/// Which payload shape a packet carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KiteTickMode {
    Ltp,
    Quote,
    Full,
}

/// One side of the market-depth ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KiteDepthLevel {
    pub quantity: i64,
    pub price: Price,
    pub orders: i64,
}

/// Five buy and five sell levels (Kite full mode).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KiteDepth {
    pub buy: Vec<KiteDepthLevel>,
    pub sell: Vec<KiteDepthLevel>,
}

/// One decoded Kite tick. Fields are optional because a packet only carries the
/// ones that apply to its mode.
#[derive(Debug, Clone, PartialEq)]
pub struct KiteTick {
    pub instrument_token: u32,
    pub mode: KiteTickMode,
    /// Indices (segment `9`) are quoted but not tradable.
    pub tradable: bool,
    pub last_price: Option<Price>,
    pub last_traded_quantity: Option<i64>,
    pub average_traded_price: Option<Price>,
    pub volume_traded: Option<i64>,
    pub total_buy_quantity: Option<i64>,
    pub total_sell_quantity: Option<i64>,
    pub open: Option<Price>,
    pub high: Option<Price>,
    pub low: Option<Price>,
    pub close: Option<Price>,
    /// Epoch seconds supplied by the venue.
    pub last_trade_time: Option<i64>,
    /// Epoch seconds supplied by the venue.
    pub exchange_timestamp: Option<i64>,
    pub oi: Option<i64>,
    pub oi_day_high: Option<i64>,
    pub oi_day_low: Option<i64>,
    pub depth: Option<KiteDepth>,
}

/// Price divisor implied by the segment byte stored in every Kite token.
///
/// Equities and F&O carry paise (`/100`); the two high-precision segments
/// (NSE/BSE currency) carry smaller units.
fn segment_divisor(segment: u8) -> i64 {
    match segment {
        // High-precision currency segments.
        3 => 10_000_000,
        6 => 10_000,
        // Equities, F&O and indices.
        _ => 100,
    }
}

fn price_from_raw(raw: u32, divisor: i64) -> Price {
    let scaled = (raw as i128) * (fv_core::SCALE as i128) + (divisor as i128 / 2);
    Price::from_scaled((scaled / divisor as i128) as i64)
}

fn u32_at(packet: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        packet[offset],
        packet[offset + 1],
        packet[offset + 2],
        packet[offset + 3],
    ])
}

fn i64_at(packet: &[u8], offset: usize) -> i64 {
    i64::from(u32_at(packet, offset))
}

fn seconds_at(packet: &[u8], offset: usize) -> Option<i64> {
    let value = u32_at(packet, offset) as i64;
    (value > 0).then_some(value)
}

/// Split one websocket binary message into individual tick packets.
///
/// A message shorter than two bytes is a heartbeat, not an error.
pub fn split_packets(message: &[u8]) -> Result<Vec<&[u8]>, FeedError> {
    if message.len() < 2 {
        return Ok(Vec::new());
    }
    let count = u16::from_be_bytes([message[0], message[1]]) as usize;
    let mut packets = Vec::with_capacity(count.min(64));
    let mut offset = 2usize;
    for _ in 0..count {
        if offset + 2 > message.len() {
            return Err(FeedError::InvalidFrame(
                "kite: truncated packet header".into(),
            ));
        }
        let size = u16::from_be_bytes([message[offset], message[offset + 1]]) as usize;
        let start = offset + 2;
        let end = start
            .checked_add(size)
            .ok_or_else(|| FeedError::InvalidFrame("kite: packet length overflow".into()))?;
        if end > message.len() {
            return Err(FeedError::InvalidFrame(format!(
                "kite: packet of {size} bytes exceeds message ({} bytes left)",
                message.len() - start
            )));
        }
        packets.push(&message[start..end]);
        offset = end;
    }
    Ok(packets)
}

/// Decode every tick contained in one websocket binary message.
pub fn parse_ticks(message: &[u8]) -> Result<Vec<KiteTick>, FeedError> {
    let mut ticks = Vec::new();
    for packet in split_packets(message)? {
        if let Some(tick) = parse_packet(packet) {
            ticks.push(tick);
        }
    }
    Ok(ticks)
}

fn parse_packet(packet: &[u8]) -> Option<KiteTick> {
    if packet.len() < 8 {
        return None;
    }
    let instrument_token = u32_at(packet, 0);
    let segment = (instrument_token & 0xff) as u8;
    let divisor = segment_divisor(segment);
    let tradable = segment != 9;

    let mut tick = KiteTick {
        instrument_token,
        mode: KiteTickMode::Ltp,
        tradable,
        last_price: Some(price_from_raw(u32_at(packet, 4), divisor)),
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

    match packet.len() {
        8 => {}
        28 | 32 => {
            tick.mode = KiteTickMode::Quote;
            tick.high = Some(price_from_raw(u32_at(packet, 8), divisor));
            tick.low = Some(price_from_raw(u32_at(packet, 12), divisor));
            tick.open = Some(price_from_raw(u32_at(packet, 16), divisor));
            tick.close = Some(price_from_raw(u32_at(packet, 20), divisor));
            if packet.len() == 32 {
                tick.exchange_timestamp = seconds_at(packet, 28);
            }
        }
        44 | 184 => {
            tick.mode = KiteTickMode::Full;
            tick.last_traded_quantity = Some(i64_at(packet, 8));
            tick.average_traded_price = Some(price_from_raw(u32_at(packet, 12), divisor));
            tick.volume_traded = Some(i64_at(packet, 16));
            tick.total_buy_quantity = Some(i64_at(packet, 20));
            tick.total_sell_quantity = Some(i64_at(packet, 24));
            tick.open = Some(price_from_raw(u32_at(packet, 28), divisor));
            tick.high = Some(price_from_raw(u32_at(packet, 32), divisor));
            tick.low = Some(price_from_raw(u32_at(packet, 36), divisor));
            tick.close = Some(price_from_raw(u32_at(packet, 40), divisor));

            if packet.len() == 184 {
                tick.last_trade_time = seconds_at(packet, 44);
                tick.oi = Some(i64_at(packet, 48));
                tick.oi_day_high = Some(i64_at(packet, 52));
                tick.oi_day_low = Some(i64_at(packet, 56));
                tick.exchange_timestamp = seconds_at(packet, 60);
                tick.depth = Some(parse_depth(&packet[64..184], divisor));
            }
        }
        // Unknown sizes are ignored rather than treated as protocol failure, so
        // a future field append cannot break the whole socket.
        _ => return None,
    }

    Some(tick)
}

fn parse_depth(bytes: &[u8], divisor: i64) -> KiteDepth {
    let mut depth = KiteDepth::default();
    for index in 0..10 {
        let start = index * 12;
        if start + 12 > bytes.len() {
            break;
        }
        let level = KiteDepthLevel {
            quantity: i64_at(bytes, start),
            price: price_from_raw(u32_at(bytes, start + 4), divisor),
            orders: u16::from_be_bytes([bytes[start + 8], bytes[start + 9]]) as i64,
        };
        if index < 5 {
            depth.buy.push(level);
        } else {
            depth.sell.push(level);
        }
    }
    depth
}

/// Percent change against the previous close, with six-decimal precision.
pub fn percent_change(last: Price, close: Price) -> Option<Price> {
    if close.scaled() == 0 {
        return None;
    }
    let diff = last.scaled() as i128 - close.scaled() as i128;
    let scaled = diff * 100 * fv_core::SCALE as i128 / close.scaled() as i128;
    Some(Price::from_scaled(
        scaled.clamp(i64::MIN as i128, i64::MAX as i128) as i64,
    ))
}

// ---------------------------------------------------------------------------
// Live transport
// ---------------------------------------------------------------------------

/// A change to the live Kite subscription set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KiteFeedCommand {
    Subscribe(Vec<u64>),
    Unsubscribe(Vec<u64>),
    Shutdown,
}

/// Lifecycle notifications, so the UI can show the real socket state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KiteFeedState {
    Connected,
    Reconnecting {
        attempt: u32,
    },
    /// The venue rejected the session (usually an expired `enctoken`).
    Rejected {
        message: String,
    },
    Error {
        message: String,
    },
}

/// Backoff schedule: 1 s, 2 s, 4 s … capped at 30 s.
pub fn reconnect_delay(attempt: u32) -> std::time::Duration {
    let seconds = 1u64 << attempt.min(5);
    std::time::Duration::from_secs(seconds.min(30))
}

#[cfg(feature = "ws")]
mod transport {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;
    use tokio::time::Instant;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
    use tokio_tungstenite::tungstenite::Message;

    /// A silent socket is treated as dead. Kite sends a heartbeat well inside
    /// this window while the session is alive.
    const READ_TIMEOUT: Duration = Duration::from_secs(45);
    /// How long a one-shot session probe waits for the websocket upgrade.
    const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

    fn ws_error(error: tokio_tungstenite::tungstenite::Error) -> FeedError {
        use tokio_tungstenite::tungstenite::Error;
        match error {
            Error::Http(response) => {
                let status = response.status();
                if matches!(status.as_u16(), 400 | 401 | 403) {
                    FeedError::HandshakeRejected(format!(
                        "Kite rejected the session (HTTP {status}); refresh LATEST_KITE_ENC_KEY"
                    ))
                } else {
                    FeedError::Transport(format!("Kite websocket HTTP {status}"))
                }
            }
            other => FeedError::Transport(other.to_string()),
        }
    }

    async fn connect(
        config: &KiteTickerConfig,
    ) -> Result<
        (
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
            tokio_tungstenite::tungstenite::handshake::client::Response,
        ),
        FeedError,
    > {
        let url = config.websocket_url();
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|error| FeedError::Transport(format!("Kite websocket request: {error}")))?;
        for (name, value) in config.headers() {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|error| FeedError::Transport(format!("header name: {error}")))?;
            let value = HeaderValue::from_str(&value)
                .map_err(|error| FeedError::Transport(format!("header value: {error}")))?;
            request.headers_mut().insert(name, value);
        }
        tokio_tungstenite::connect_async(request)
            .await
            .map_err(ws_error)
    }

    /// Open, then immediately close, a ticker socket. Used to prove the stored
    /// `enctoken` is still accepted before routing instruments to Kite.
    ///
    /// Some gateways answer `101 Switching Protocols` and then close the socket
    /// for an expired session, so an upgrade alone is not proof: wait for the
    /// venue's first frame (or an immediate close) before deciding.
    pub async fn probe(config: &KiteTickerConfig) -> Result<(), FeedError> {
        match tokio::time::timeout(PROBE_TIMEOUT, connect(config)).await {
            Err(_) => Err(FeedError::Transport(
                "Kite websocket handshake timed out".into(),
            )),
            Ok(Err(error)) => Err(error),
            Ok(Ok((mut socket, response))) => {
                if response.status().as_u16() != 101 {
                    let _ = socket.close(None).await;
                    return Err(FeedError::HandshakeRejected(format!(
                        "Kite websocket HTTP {}",
                        response.status()
                    )));
                }
                match tokio::time::timeout(Duration::from_secs(3), socket.next()).await {
                    // A quiet but open socket is still a valid session; the
                    // market may simply be closed.
                    Err(_) => {
                        let _ = socket.close(None).await;
                        Ok(())
                    }
                    Ok(Some(Ok(message))) => {
                        let _ = socket.close(None).await;
                        match message {
                            Message::Close(_) => Err(FeedError::HandshakeRejected(
                                "Kite closed the socket; enctoken rejected".into(),
                            )),
                            _ => Ok(()),
                        }
                    }
                    Ok(Some(Err(error))) => Err(FeedError::Transport(error.to_string())),
                    Ok(None) => Err(FeedError::HandshakeRejected(
                        "Kite closed the socket; enctoken rejected".into(),
                    )),
                }
            }
        }
    }

    async fn send_frames<S>(socket: &mut S, frames: Vec<String>) -> Result<(), FeedError>
    where
        S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
    {
        for frame in frames {
            socket
                .send(Message::Text(frame.into()))
                .await
                .map_err(|error| FeedError::Transport(error.to_string()))?;
        }
        Ok(())
    }

    async fn send_subscription<S>(socket: &mut S, tokens: &[u64]) -> Result<(), FeedError>
    where
        S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
    {
        send_frames(socket, subscribe_frames(tokens)).await?;
        send_frames(socket, mode_full_frames(tokens)).await
    }

    enum Applied {
        Subscribe(Vec<u64>),
        Unsubscribe(Vec<u64>),
        Stop,
    }

    fn apply(desired: &Arc<Mutex<BTreeSet<u64>>>, command: KiteFeedCommand) -> Applied {
        let mut set = desired.lock().unwrap();
        match command {
            KiteFeedCommand::Subscribe(tokens) => {
                let fresh: Vec<u64> = tokens
                    .into_iter()
                    .filter(|token| set.insert(*token))
                    .collect();
                Applied::Subscribe(fresh)
            }
            KiteFeedCommand::Unsubscribe(tokens) => {
                let gone: Vec<u64> = tokens
                    .into_iter()
                    .filter(|token| set.remove(token))
                    .collect();
                Applied::Unsubscribe(gone)
            }
            KiteFeedCommand::Shutdown => Applied::Stop,
        }
    }

    /// Run forever, reconnecting with backoff and re-sending the full
    /// subscription set after every successful handshake.
    pub async fn run_forever<F, S>(
        config: KiteTickerConfig,
        tokens: Vec<u64>,
        mut on_tick: F,
        mut on_state: S,
        mut commands: mpsc::UnboundedReceiver<KiteFeedCommand>,
    ) -> Result<(), FeedError>
    where
        F: FnMut(KiteTick) + Send,
        S: FnMut(KiteFeedState) + Send,
    {
        let desired: Arc<Mutex<BTreeSet<u64>>> = Arc::new(Mutex::new(tokens.into_iter().collect()));
        let mut attempt: u32 = 0;

        loop {
            // Drain commands queued while disconnected.
            loop {
                match commands.try_recv() {
                    Ok(KiteFeedCommand::Shutdown)
                    | Err(mpsc::error::TryRecvError::Disconnected) => return Ok(()),
                    Ok(command) => {
                        if let Applied::Stop = apply(&desired, command) {
                            return Ok(());
                        }
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                }
            }

            let snapshot: Vec<u64> = desired.lock().unwrap().iter().copied().collect();
            tracing::info!(
                user = %config.user_id,
                keys = snapshot.len(),
                "connecting Kite feed"
            );

            match connect(&config).await {
                Ok((mut socket, _)) => {
                    attempt = 0;
                    if let Err(error) = send_subscription(&mut socket, &snapshot).await {
                        on_state(KiteFeedState::Error {
                            message: error.to_string(),
                        });
                    } else {
                        on_state(KiteFeedState::Connected);
                        let outcome =
                            stream(&mut socket, &desired, &mut on_tick, &mut commands).await;
                        match outcome {
                            Ok(true) => {
                                let _ = socket.close(None).await;
                                return Ok(());
                            }
                            Ok(false) => tracing::warn!("Kite feed closed by peer"),
                            Err(error) => {
                                tracing::warn!(error = %error, "Kite feed error");
                                on_state(KiteFeedState::Error {
                                    message: error.to_string(),
                                });
                            }
                        }
                    }
                }
                Err(error)
                    if matches!(&error, FeedError::HandshakeRejected(_))
                        || error.is_auth_rejected() =>
                {
                    let message = error.to_string();
                    tracing::warn!(%message, "Kite session rejected");
                    on_state(KiteFeedState::Rejected { message });
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Kite feed connect failed");
                    on_state(KiteFeedState::Error {
                        message: error.to_string(),
                    });
                }
            }

            on_state(KiteFeedState::Reconnecting { attempt });
            let delay = reconnect_delay(attempt);
            tracing::info!(?delay, "reconnecting Kite feed");
            let wake = Instant::now() + delay;
            loop {
                tokio::select! {
                    _ = tokio::time::sleep_until(wake) => break,
                    command = commands.recv() => match command {
                        None | Some(KiteFeedCommand::Shutdown) => return Ok(()),
                        Some(other) => {
                            let _ = apply(&desired, other);
                        }
                    }
                }
            }
            attempt = attempt.saturating_add(1);
        }
    }

    /// Returns `Ok(true)` when shutdown was requested, `Ok(false)` on a clean
    /// peer close, and `Err` on a transport/protocol failure.
    async fn stream<S, F>(
        socket: &mut S,
        desired: &Arc<Mutex<BTreeSet<u64>>>,
        on_tick: &mut F,
        commands: &mut mpsc::UnboundedReceiver<KiteFeedCommand>,
    ) -> Result<bool, FeedError>
    where
        S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
            + futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
            + Unpin,
        F: FnMut(KiteTick),
    {
        let mut idle = Box::pin(tokio::time::sleep(READ_TIMEOUT));
        loop {
            tokio::select! {
                _ = &mut idle => {
                    return Err(FeedError::Transport("Kite feed idle timeout".into()));
                }
                command = commands.recv() => {
                    match command {
                        None => return Ok(true),
                        Some(KiteFeedCommand::Shutdown) => return Ok(true),
                        Some(other) => match apply(desired, other) {
                            Applied::Subscribe(tokens) => {
                                send_frames(socket, subscribe_frames(&tokens)).await?;
                                send_frames(socket, mode_full_frames(&tokens)).await?;
                            }
                            Applied::Unsubscribe(tokens) => {
                                send_frames(socket, unsubscribe_frames(&tokens)).await?;
                            }
                            Applied::Stop => return Ok(true),
                        },
                    }
                }
                message = socket.next() => {
                    idle.as_mut().reset(Instant::now() + READ_TIMEOUT);
                    let message = match message {
                        Some(Ok(message)) => message,
                        Some(Err(error)) => {
                            return Err(FeedError::Transport(error.to_string()));
                        }
                        None => return Ok(false),
                    };
                    match message {
                        Message::Binary(bytes) => {
                            match parse_ticks(&bytes) {
                                Ok(ticks) => {
                                    for tick in ticks {
                                        on_tick(tick);
                                    }
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "dropping undecodable Kite tick frame");
                                }
                            }
                        }
                        Message::Text(text) => {
                            tracing::debug!(payload = %text.as_str(), "Kite text frame");
                        }
                        Message::Ping(payload) => {
                            socket
                                .send(Message::Pong(payload))
                                .await
                                .map_err(|error| FeedError::Transport(error.to_string()))?;
                        }
                        Message::Close(_) => return Ok(false),
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(feature = "ws")]
pub use transport::{probe, run_forever};

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

/// Percent-encode a URL component the same way `encodeURIComponent` does for
/// the token/user fields (unreserved characters stay literal).
fn encode_component(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn message(packet: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(packet.len() + 4);
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&(packet.len() as u16).to_be_bytes());
        out.extend_from_slice(packet);
        out
    }

    fn ltp_packet(token: u32, price: u32) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&token.to_be_bytes());
        packet.extend_from_slice(&price.to_be_bytes());
        packet
    }

    fn full_packet(token: u32) -> Vec<u8> {
        let mut packet = Vec::with_capacity(184);
        packet.extend_from_slice(&token.to_be_bytes()); // token
        packet.extend_from_slice(&15_025u32.to_be_bytes()); // ltp = 150.25
        packet.extend_from_slice(&10u32.to_be_bytes()); // last qty
        packet.extend_from_slice(&15_000u32.to_be_bytes()); // avg = 150.00
        packet.extend_from_slice(&1_000u32.to_be_bytes()); // volume
        packet.extend_from_slice(&700u32.to_be_bytes()); // total buy
        packet.extend_from_slice(&800u32.to_be_bytes()); // total sell
        packet.extend_from_slice(&14_000u32.to_be_bytes()); // open
        packet.extend_from_slice(&15_500u32.to_be_bytes()); // high
        packet.extend_from_slice(&13_900u32.to_be_bytes()); // low
        packet.extend_from_slice(&14_500u32.to_be_bytes()); // close
        packet.extend_from_slice(&1_700_000_000u32.to_be_bytes()); // last trade
        packet.extend_from_slice(&12_345u32.to_be_bytes()); // oi
        packet.extend_from_slice(&12_500u32.to_be_bytes()); // oi high
        packet.extend_from_slice(&12_000u32.to_be_bytes()); // oi low
        packet.extend_from_slice(&1_700_000_001u32.to_be_bytes()); // exchange ts
        for index in 0..10u32 {
            packet.extend_from_slice(&(100 + index).to_be_bytes()); // qty
            packet.extend_from_slice(&(15_000 + index).to_be_bytes()); // price
            packet.extend_from_slice(&(index as u16).to_be_bytes()); // orders
            packet.extend_from_slice(&[0, 0]); // padding
        }
        packet
    }

    #[test]
    fn websocket_url_matches_the_web_ticker_shape() {
        let cfg = KiteTickerConfig::new("AB1234", "enc+token/value==");
        let url = cfg.websocket_url_at(1_700_000_000_000);
        assert!(url.starts_with("wss://ws.zerodha.com/?api_key=kitefront"));
        assert!(url.contains("user_id=AB1234"));
        assert!(url.contains("enctoken=enc%2Btoken%2Fvalue%3D%3D"));
        assert!(url.contains("uid=1700000000000"));
        assert!(url.contains("user-agent=kite3-web"));
        assert!(url.contains("version=3.0.0"));
    }

    #[test]
    fn debug_redacts_the_enctoken() {
        let config = KiteTickerConfig::new("AB1234", "super-secret-token");
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("super-secret-token"));
        assert!(rendered.contains("<redacted>"));
    }

    #[test]
    fn frames_are_valid_json() {
        let subscribe: serde_json::Value =
            serde_json::from_str(&subscribe_frame(&[256265, 738561])).unwrap();
        assert_eq!(subscribe["a"], "subscribe");
        assert_eq!(subscribe["v"][0], 256265);

        let mode: serde_json::Value = serde_json::from_str(&mode_full_frame(&[256265])).unwrap();
        assert_eq!(mode["a"], "mode");
        assert_eq!(mode["v"][0], "full");
        assert_eq!(mode["v"][1][0], 256265);

        let unsub: serde_json::Value = serde_json::from_str(&unsubscribe_frame(&[256265])).unwrap();
        assert_eq!(unsub["a"], "unsubscribe");
        assert_eq!(unsub["v"][0], 256265);
    }

    #[test]
    fn large_subscriptions_are_chunked() {
        let tokens: Vec<u64> = (0..1_201).collect();
        assert_eq!(subscribe_frames(&tokens).len(), 3);
        assert_eq!(mode_full_frames(&tokens).len(), 3);
        assert_eq!(unsubscribe_frames(&tokens).len(), 3);
    }

    #[test]
    fn split_keeps_primary_full_and_spills_the_rest() {
        let keys: Vec<String> = (0..5).map(|index| format!("NSE|{index}")).collect();
        let (primary, secondary) = split_for_providers(2, keys.clone());
        assert_eq!(primary, keys[..2]);
        assert_eq!(secondary, keys[2..]);

        let (all, none) = split_for_providers(10, keys);
        assert_eq!(all.len(), 5);
        assert!(none.is_empty());
    }

    #[test]
    fn ltp_packet_decodes_with_the_paise_divisor() {
        let token = 18_305_282u32; // NFO option, segment byte 2
        let ticks = parse_ticks(&message(&ltp_packet(token, 15_025))).unwrap();
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0].instrument_token, token);
        assert_eq!(ticks[0].mode, KiteTickMode::Ltp);
        assert_eq!(ticks[0].last_price.unwrap().format(2), "150.25");
        assert!(ticks[0].tradable);
    }

    #[test]
    fn cash_and_currency_segments_use_the_right_divisors() {
        // NSE equity (segment byte 1) and BSE equity (4) are both paise.
        let nse = parse_ticks(&message(&ltp_packet(0x0000_0001, 128_730)))
            .unwrap()
            .remove(0);
        assert_eq!(nse.last_price.unwrap().format(2), "1287.30");

        let bse = parse_ticks(&message(&ltp_packet(0x0000_0004, 128_730)))
            .unwrap()
            .remove(0);
        assert_eq!(bse.last_price.unwrap().format(2), "1287.30");

        // Currency segments carry more fractional precision.
        let nse_currency = parse_ticks(&message(&ltp_packet(0x0000_0003, 12_873_000)))
            .unwrap()
            .remove(0);
        assert_eq!(nse_currency.last_price.unwrap().format(4), "1.2873");

        let bse_currency = parse_ticks(&message(&ltp_packet(0x0000_0006, 1_287_300)))
            .unwrap()
            .remove(0);
        assert_eq!(bse_currency.last_price.unwrap().format(2), "128.73");
    }

    #[test]
    fn index_packet_is_quoted_but_not_tradable() {
        let token = 256_265u32; // NIFTY 50, segment byte 9
        let mut packet = Vec::new();
        packet.extend_from_slice(&token.to_be_bytes());
        packet.extend_from_slice(&2_340_685u32.to_be_bytes()); // ltp 23406.85
        packet.extend_from_slice(&2_344_195u32.to_be_bytes()); // high
        packet.extend_from_slice(&2_329_595u32.to_be_bytes()); // low
        packet.extend_from_slice(&2_334_445u32.to_be_bytes()); // open
        packet.extend_from_slice(&2_326_485u32.to_be_bytes()); // close
        packet.extend_from_slice(&0u32.to_be_bytes()); // change
        packet.extend_from_slice(&1_700_000_000u32.to_be_bytes()); // timestamp
        let tick = parse_ticks(&message(&packet)).unwrap().remove(0);
        assert_eq!(tick.mode, KiteTickMode::Quote);
        assert!(!tick.tradable);
        assert_eq!(tick.last_price.unwrap().format(2), "23406.85");
        assert_eq!(tick.close.unwrap().format(2), "23264.85");
        assert_eq!(tick.exchange_timestamp, Some(1_700_000_000));
    }

    #[test]
    fn full_packet_decodes_ohlc_oi_and_depth() {
        let ticks = parse_ticks(&message(&full_packet(18_305_282))).unwrap();
        let tick = &ticks[0];
        assert_eq!(tick.mode, KiteTickMode::Full);
        assert_eq!(tick.last_price.unwrap().format(2), "150.25");
        assert_eq!(tick.open.unwrap().format(2), "140.00");
        assert_eq!(tick.high.unwrap().format(2), "155.00");
        assert_eq!(tick.low.unwrap().format(2), "139.00");
        assert_eq!(tick.close.unwrap().format(2), "145.00");
        assert_eq!(tick.volume_traded, Some(1_000));
        assert_eq!(tick.oi, Some(12_345));
        assert_eq!(tick.last_trade_time, Some(1_700_000_000));
        assert_eq!(tick.exchange_timestamp, Some(1_700_000_001));
        let depth = tick.depth.as_ref().unwrap();
        assert_eq!(depth.buy.len(), 5);
        assert_eq!(depth.sell.len(), 5);
        assert_eq!(depth.buy[0].quantity, 100);
        assert_eq!(depth.buy[0].price.format(2), "150.00");
        assert_eq!(depth.buy[0].orders, 0);
        assert_eq!(depth.sell[4].quantity, 109);
        assert_eq!(depth.sell[4].price.format(2), "150.09");
    }

    #[test]
    fn multiple_packets_are_split() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&2u16.to_be_bytes());
        let first = ltp_packet(0x0000_0002, 15_025);
        let second = ltp_packet(0x0000_0002, 15_050);
        payload.extend_from_slice(&(first.len() as u16).to_be_bytes());
        payload.extend_from_slice(&first);
        payload.extend_from_slice(&(second.len() as u16).to_be_bytes());
        payload.extend_from_slice(&second);
        let ticks = parse_ticks(&payload).unwrap();
        assert_eq!(ticks.len(), 2);
        assert_eq!(ticks[1].last_price.unwrap().format(2), "150.50");
    }

    #[test]
    fn heartbeat_and_truncation_are_safe() {
        assert!(parse_ticks(&[]).unwrap().is_empty());
        assert!(parse_ticks(&[0]).unwrap().is_empty());
        assert!(parse_ticks(&[0, 0]).unwrap().is_empty());

        let mut bad = vec![0, 1, 0, 20];
        bad.extend_from_slice(&[0; 4]);
        assert!(parse_ticks(&bad).is_err());
    }

    #[test]
    fn unknown_packet_size_is_ignored_not_fatal() {
        let mut packet = ltp_packet(0x0000_0002, 15_025);
        packet.push(0);
        packet.push(0);
        packet.push(0);
        packet.push(0);
        assert!(parse_ticks(&message(&packet)).unwrap().is_empty());
    }

    #[test]
    fn percent_change_matches_the_close() {
        let last = Price::parse("101.50").unwrap();
        let close = Price::parse("100.00").unwrap();
        assert_eq!(percent_change(last, close).unwrap().format(2), "1.50");
        assert!(percent_change(last, Price::ZERO).is_none());
    }

    #[test]
    fn reconnect_backoff_grows_and_caps() {
        assert!(reconnect_delay(0) < reconnect_delay(1));
        assert!(reconnect_delay(1) < reconnect_delay(2));
        assert_eq!(reconnect_delay(20), Duration::from_secs(30));
    }
}
