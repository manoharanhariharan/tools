//! Fragment routing: underlying → fragment → optional broker.
//!
//! The local Mongo collections are:
//! - `SCRIP`: one document per underlying with `symbol` and `fragmentGroup`;
//! - `FRAGMENT_MAP`: one document per fragment with `fragmentGroup` and broker.
//!
//! This module loads that mapping once at startup and resolves the broker a
//! requested instrument should use. It does not open any broker socket.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_BROKER: &str = "shoonya";
pub const BROKER_SETTINGS_FILE: &str = "broker-settings.json";

/// Normalize the broker aliases used by the legacy tooling.
pub fn normalize_broker(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "fv" | "finvasia" | "shoonya" => "shoonya".to_string(),
        "kite" | "zerodha" => "kite".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrokerSettings {
    #[serde(default = "default_broker")]
    pub default_broker: String,
}

fn default_broker() -> String {
    DEFAULT_BROKER.to_string()
}

impl Default for BrokerSettings {
    fn default() -> Self {
        Self {
            default_broker: default_broker(),
        }
    }
}

impl BrokerSettings {
    pub fn validate(&self) -> Result<(), String> {
        let broker = normalize_broker(&self.default_broker);
        if !matches!(broker.as_str(), "shoonya" | "kite") {
            return Err("default broker must be shoonya or kite".into());
        }
        Ok(())
    }
}

pub fn settings_path(config_dir: &Path) -> PathBuf {
    config_dir.join(BROKER_SETTINGS_FILE)
}

pub fn read_settings(path: &Path) -> BrokerSettings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<BrokerSettings>(&text).ok())
        .map(|settings| BrokerSettings {
            default_broker: normalize_broker(&settings.default_broker),
        })
        .filter(|settings| settings.validate().is_ok())
        .unwrap_or_default()
}

pub fn write_settings(path: &Path, settings: &BrokerSettings) -> Result<BrokerSettings, String> {
    settings.validate()?;
    let settings = BrokerSettings {
        default_broker: normalize_broker(&settings.default_broker),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| format!("encode: {e}"))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text).map_err(|e| format!("write {}: {e}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| format!("rename into {}: {e}", path.display()))?;
    Ok(settings)
}

#[derive(Debug, Clone, Default)]
pub struct FragmentMap {
    by_underlying: HashMap<String, i64>,
    by_fragment: HashMap<i64, String>,
    loaded_at_ms: Option<u64>,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FragmentStatusDto {
    pub loaded: bool,
    pub underlyings: usize,
    pub fragments: usize,
    pub brokers: Vec<String>,
    pub loaded_at_ms: Option<u64>,
    pub error: Option<String>,
    pub default_broker: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteResolution {
    pub underlying: String,
    pub fragment_group: Option<i64>,
    pub mapped_broker: Option<String>,
    pub effective_broker: String,
    pub fallback: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct BrokerAvailability {
    pub shoonya: bool,
    pub kite: bool,
}

impl BrokerAvailability {
    fn has(&self, broker: &str) -> bool {
        match broker {
            "shoonya" => self.shoonya,
            "kite" => self.kite,
            _ => false,
        }
    }
}

impl FragmentMap {
    pub fn is_loaded(&self) -> bool {
        self.loaded_at_ms.is_some()
    }

    pub fn status(&self, default_broker: &str) -> FragmentStatusDto {
        FragmentStatusDto {
            loaded: self.is_loaded(),
            underlyings: self.by_underlying.len(),
            fragments: self.by_fragment.len(),
            brokers: self
                .by_fragment
                .values()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            loaded_at_ms: self.loaded_at_ms,
            error: self.error.clone(),
            default_broker: normalize_broker(default_broker),
        }
    }

    pub fn resolve(
        &self,
        underlying: &str,
        default_broker: &str,
        availability: BrokerAvailability,
    ) -> RouteResolution {
        let underlying = underlying.trim().to_ascii_uppercase();
        let fragment_group = self.by_underlying.get(&underlying).copied();
        let mapped_broker = fragment_group
            .and_then(|fragment| self.by_fragment.get(&fragment))
            .map(|broker| normalize_broker(broker))
            .filter(|broker| !broker.is_empty());
        let default_broker = normalize_broker(default_broker);

        let effective_broker = if let Some(mapped) = mapped_broker.as_deref() {
            if availability.has(mapped) {
                mapped.to_string()
            } else if availability.has(&default_broker) {
                default_broker.clone()
            } else if availability.has("shoonya") {
                "shoonya".to_string()
            } else {
                default_broker.clone()
            }
        } else if availability.has(&default_broker) {
            default_broker.clone()
        } else if availability.has("shoonya") {
            "shoonya".to_string()
        } else {
            default_broker.clone()
        };

        let fallback = mapped_broker
            .as_deref()
            .map(|mapped| mapped != effective_broker)
            .unwrap_or_else(|| default_broker != effective_broker);
        let message = if !fallback {
            None
        } else if let Some(mapped) = mapped_broker.as_deref() {
            Some(format!(
                "{underlying} is mapped to {mapped}, but that broker is not available; using {effective_broker}."
            ))
        } else {
            Some(format!(
                "Default broker {default_broker} is not available; using {effective_broker}."
            ))
        };

        RouteResolution {
            underlying,
            fragment_group,
            mapped_broker,
            effective_broker,
            fallback,
            message,
        }
    }
}

/// Load the fragment map from Mongo. A failure is stored on the map so the UI
/// can show it instead of silently routing everything to the default broker.
pub async fn load() -> FragmentMap {
    let uri =
        std::env::var("FV_MONGO_URI").unwrap_or_else(|_| "mongodb://127.0.0.1:27017".to_string());
    let database = std::env::var("FV_MONGO_DB").unwrap_or_else(|_| "STOCK".to_string());
    match load_inner(&uri, &database).await {
        Ok((by_underlying, by_fragment)) => FragmentMap {
            by_underlying,
            by_fragment,
            loaded_at_ms: Some(now_ms()),
            error: None,
        },
        Err(error) => {
            tracing::warn!(%error, "fragment map unavailable");
            FragmentMap {
                error: Some(error),
                ..FragmentMap::default()
            }
        }
    }
}

async fn load_inner(
    uri: &str,
    database: &str,
) -> Result<(HashMap<String, i64>, HashMap<i64, String>), String> {
    use bson::doc;
    use mongodb::Client;

    let client = Client::with_uri_str(uri)
        .await
        .map_err(|e| format!("mongo: {e}"))?;
    let db = client.database(database);

    let scrips = db.collection::<bson::Document>("SCRIP");
    let mut cursor = scrips
        .find(doc! { "fragmentGroup": { "$exists": true }, "symbol": { "$exists": true } })
        .projection(doc! { "_id": 0, "symbol": 1, "fragmentGroup": 1 })
        .await
        .map_err(|e| format!("SCRIP: {e}"))?;

    let mut by_underlying = HashMap::new();
    while let Some(item) = cursor.next().await {
        let document = item.map_err(|e| format!("SCRIP cursor: {e}"))?;
        let Some(symbol) = document.get_str("symbol").ok() else {
            continue;
        };
        let Some(fragment) = document.get("fragmentGroup").and_then(as_i64) else {
            continue;
        };
        let symbol = symbol.trim().to_ascii_uppercase();
        if !symbol.is_empty() {
            by_underlying.insert(symbol, fragment);
        }
    }

    let fragments = db.collection::<bson::Document>("FRAGMENT_MAP");
    let mut cursor = fragments
        .find(doc! { "fragmentGroup": { "$exists": true } })
        .projection(doc! { "_id": 0, "fragmentGroup": 1, "broker": 1 })
        .await
        .map_err(|e| format!("FRAGMENT_MAP: {e}"))?;

    let mut by_fragment = HashMap::new();
    while let Some(item) = cursor.next().await {
        let document = item.map_err(|e| format!("FRAGMENT_MAP cursor: {e}"))?;
        let Some(fragment) = document.get("fragmentGroup").and_then(as_i64) else {
            continue;
        };
        let Some(broker) = document.get_str("broker").ok() else {
            continue;
        };
        let broker = normalize_broker(broker);
        if !broker.is_empty() {
            by_fragment.insert(fragment, broker);
        }
    }

    Ok((by_underlying, by_fragment))
}

fn as_i64(value: &bson::Bson) -> Option<i64> {
    match value {
        bson::Bson::Int32(value) => Some(i64::from(*value)),
        bson::Bson::Int64(value) => Some(*value),
        bson::Bson::Double(value) if value.fract() == 0.0 => Some(*value as i64),
        _ => None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> FragmentMap {
        let mut by_underlying = HashMap::new();
        by_underlying.insert("NIFTY".to_string(), 2);
        by_underlying.insert("RELIANCE".to_string(), 3);
        let mut by_fragment = HashMap::new();
        by_fragment.insert(2, "kite".to_string());
        by_fragment.insert(3, "fv".to_string());
        FragmentMap {
            by_underlying,
            by_fragment,
            loaded_at_ms: Some(1),
            error: None,
        }
    }

    #[test]
    fn broker_aliases_are_normalized() {
        assert_eq!(normalize_broker("FV"), "shoonya");
        assert_eq!(normalize_broker("finvasia"), "shoonya");
        assert_eq!(normalize_broker("zerodha"), "kite");
        assert_eq!(normalize_broker("KITE"), "kite");
    }

    #[test]
    fn mapped_broker_wins_when_available() {
        let route = map().resolve(
            "nifty",
            "shoonya",
            BrokerAvailability {
                shoonya: true,
                kite: true,
            },
        );
        assert_eq!(route.fragment_group, Some(2));
        assert_eq!(route.mapped_broker.as_deref(), Some("kite"));
        assert_eq!(route.effective_broker, "kite");
        assert!(!route.fallback);
        assert!(route.message.is_none());
    }

    #[test]
    fn unavailable_mapped_broker_falls_back_and_reports() {
        let route = map().resolve(
            "NIFTY",
            "shoonya",
            BrokerAvailability {
                shoonya: true,
                kite: false,
            },
        );
        assert_eq!(route.effective_broker, "shoonya");
        assert!(route.fallback);
        assert!(route.message.unwrap().contains("mapped to kite"));
    }

    #[test]
    fn unmapped_underlying_uses_the_default() {
        let route = map().resolve(
            "TCS",
            "shoonya",
            BrokerAvailability {
                shoonya: true,
                kite: false,
            },
        );
        assert_eq!(route.fragment_group, None);
        assert_eq!(route.effective_broker, "shoonya");
        assert!(!route.fallback);
    }

    #[test]
    fn fv_alias_is_treated_as_shoonya() {
        let route = map().resolve(
            "RELIANCE",
            "kite",
            BrokerAvailability {
                shoonya: true,
                kite: false,
            },
        );
        assert_eq!(route.effective_broker, "shoonya");
        assert!(!route.fallback);
    }

    #[test]
    fn settings_round_trip_and_reject_unknown_brokers() {
        let path = std::env::temp_dir().join(format!(
            "fv-broker-settings-{}-{}.json",
            std::process::id(),
            now_ms()
        ));
        let written = write_settings(
            &path,
            &BrokerSettings {
                default_broker: "KITE".into(),
            },
        )
        .unwrap();
        assert_eq!(written.default_broker, "kite");
        assert_eq!(read_settings(&path).default_broker, "kite");
        assert!(write_settings(
            &path,
            &BrokerSettings {
                default_broker: "upstox".into()
            }
        )
        .is_err());
        let _ = std::fs::remove_file(path);
    }
}
