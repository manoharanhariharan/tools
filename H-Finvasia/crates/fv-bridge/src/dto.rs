//! Data-transfer objects handed to the UI.
//!
//! Money is never sent as `f64`: every price travels as
//! * a formatted display string (`"1287.30"`), and
//! * an exact `i64` in 1e-6 units for client-side sorting.
//!
//! That keeps the "no float money" rule intact even across the IPC boundary.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Trend {
    Up,
    Down,
    Flat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriceDto {
    /// Display text with the instrument's precision.
    pub text: String,
    /// Exact value in 1e-6 units, for sorting only.
    pub e6: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuoteDto {
    pub key: String,
    pub trading_symbol: Option<String>,

    pub ltp: Option<PriceDto>,
    pub change: Option<PriceDto>,
    pub pct: Option<String>,
    pub open: Option<PriceDto>,
    pub high: Option<PriceDto>,
    pub low: Option<PriceDto>,
    pub prev_close: Option<PriceDto>,

    pub volume: Option<i64>,
    /// Open interest, when the venue sends it (options and futures).
    pub oi: Option<i64>,
    /// Previous-session open interest, when the venue sends `poi`.
    pub prev_oi: Option<i64>,
    pub bid: Option<PriceDto>,
    pub ask: Option<PriceDto>,
    pub bid_qty: Option<i64>,
    pub ask_qty: Option<i64>,

    pub trend: Trend,
    pub seq: u64,
    pub updated_at_ms: i64,
    /// True when this key is an index (drives the spot-rate strip).
    pub is_index: bool,
    /// Underlying symbol, when known (used to open its option chain).
    pub underlying: Option<String>,
    /// True when the underlying has option/futures contracts.
    pub has_fno: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstrumentDto {
    pub key: String,
    pub trading_symbol: String,
    pub name: Option<String>,
    pub underlying: Option<String>,
    pub expiry: Option<String>,
    pub strike: String,
    pub strike_type: String,
    pub lot_size: i64,
    pub instrument_type: String,
    pub has_fno: bool,
    /// True for an index; indices are not tradeable.
    pub is_index: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeltaDto {
    /// Monotonic batch counter; the UI uses it to detect gaps.
    pub seq: u64,
    pub timestamp_ms: i64,
    pub quotes: Vec<QuoteDto>,
    /// Instruments still queued after this batch.
    pub pending: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanDto {
    pub subscribe: Vec<String>,
    pub unsubscribe: Vec<String>,
    pub rejected: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChainRowDto {
    pub key: String,
    pub exchange: String,
    pub symbol: String,
    pub expiry: Option<String>,
    pub strike: String,
    pub strike_type: String,
    pub lot_size: i64,
    /// Live/merged quote; `None` until the first tick for this leg.
    pub quote: Option<QuoteDto>,
    /// Whether this leg is currently subscribed (and therefore live).
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexRowDto {
    pub key: String,
    pub symbol: String,
    pub name: Option<String>,
    pub exchange: String,
    /// Subscribed (and therefore streaming) right now.
    pub live: bool,
    pub underlying: Option<String>,
    pub has_fno: bool,
    pub quote: Option<QuoteDto>,
}

/// One instrument inside a Stocks-tab group card. Unlike [`StockRowDto`] this
/// keeps options, futures and indices, so a group can mix every instrument kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContainerRowDto {
    pub key: String,
    /// Display symbol (`ACC-EQ` becomes `ACC`; options keep their full symbol).
    pub symbol: String,
    pub name: Option<String>,
    pub exchange: String,
    pub instrument_type: String,
    pub underlying: Option<String>,
    pub expiry: Option<String>,
    pub strike: String,
    pub strike_type: String,
    pub lot_size: i64,
    pub is_index: bool,
    /// Subscribed through the active watch list right now.
    pub live: bool,
    pub quote: Option<QuoteDto>,
}

/// A named group rendered as a card. `count` is the stored member count and can
/// exceed `rows.len()` when the local master has not loaded a key yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContainerCardDto {
    pub name: String,
    pub color: Option<String>,
    pub count: usize,
    pub rows: Vec<ContainerRowDto>,
    /// Manual instrument order for the "Custom" sort; may be empty.
    pub custom_order: Vec<String>,
}

/// One cash-equity row for the Stocks tab. The full universe comes from the
/// local master; only watched rows carry a live quote, so browsing is free.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StockRowDto {
    pub key: String,
    /// Display symbol without the exchange series suffix (`ACC-EQ` -> `ACC`).
    pub symbol: String,
    pub name: Option<String>,
    pub exchange: String,
    /// Subscribed through the watch list right now.
    pub live: bool,
    pub underlying: Option<String>,
    pub has_fno: bool,
    pub quote: Option<QuoteDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Idle,
    Replay,
    Live,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusDto {
    pub source: SourceKind,
    pub connected: bool,
    /// `"mongo"` or `"in-memory"`.
    pub backend: String,
    pub master_loaded: bool,
    pub instruments: usize,
    pub watched: usize,
    pub watch_limit: usize,
    /// Unique instruments subscribed across every group (watch + chain).
    pub subscribed: usize,
    /// Hard ceiling on [`subscribed`] (sum of the per-broker limits).
    pub subscription_limit: usize,
    pub subscribed_shoonya: usize,
    pub subscribed_kite: usize,
    pub limit_shoonya: usize,
    pub limit_kite: usize,
    pub frames_total: u64,
    pub frames_error: u64,
    pub frames_per_sec: u64,
    pub last_error: Option<String>,
    pub build: String,
}
