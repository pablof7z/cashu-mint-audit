//! # cashu-mint-audit
//!
//! A tiny async client for the **Cashu mint auditor** ([audit.8333.space]) — the
//! round-robin auditor by calle that perpetually sends Lightning payments in a
//! circle between Cashu mints and records which mints pay and which fail.
//!
//! This crate wraps its public JSON API (`https://api.audit.8333.space`) and
//! derives a per-mint **health** summary (success rate, last-seen-good, recent
//! failures) from the raw swap history, so a wallet can show honest reliability
//! signal next to a mint before a user trusts it.
//!
//! It is deliberately standalone — no wallet, Nostr, or protocol dependencies —
//! so it can be released and consumed independently.
//!
//! ```no_run
//! # async fn run() -> Result<(), cashu_mint_audit::AuditError> {
//! let client = cashu_mint_audit::AuditorClient::new();
//! let mints = client.list_mints().await?;
//! for m in &mints {
//!     let health = client.health_for(m.id, 100).await?;
//!     println!("{} — {:?} ({:.0}% of {} swaps ok)",
//!         m.url, health.rating(), health.success_rate * 100.0, health.sampled_swaps);
//! }
//! # Ok(()) }
//! ```
//!
//! [audit.8333.space]: https://audit.8333.space

use serde::{Deserialize, Serialize};

/// Default base URL of the public auditor API.
pub const DEFAULT_BASE_URL: &str = "https://api.audit.8333.space";

/// Errors from the auditor client.
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the auditor does not know mint url {0}")]
    UnknownMint(String),
    #[error("could not parse auditor response: {0}")]
    Decode(String),
}

// ─────────────────────────────── models ───────────────────────────────

/// A mint as tracked by the auditor. `info` is the mint's own NUT-06
/// `/v1/info` document, captured verbatim by the auditor (as a JSON string on
/// the wire); use [`AuditedMint::parsed_info`] to decode it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditedMint {
    pub id: u64,
    pub url: String,
    /// Raw NUT-06 info as recorded by the auditor. On the wire this is usually a
    /// JSON *string*; occasionally an object — both are handled by
    /// [`AuditedMint::parsed_info`].
    #[serde(default)]
    pub info: Option<serde_json::Value>,
}

impl AuditedMint {
    /// Decode the captured NUT-06 info document, whether it arrived as a string
    /// or an object. Returns `None` if absent or unparseable.
    pub fn parsed_info(&self) -> Option<MintInfo> {
        match &self.info {
            Some(serde_json::Value::String(s)) => serde_json::from_str(s).ok(),
            Some(v @ serde_json::Value::Object(_)) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }

    /// The mint's advertised display name, if any (from NUT-06 info).
    pub fn name(&self) -> Option<String> {
        self.parsed_info().and_then(|i| i.name)
    }

    /// The mint's advertised icon URL, if any (from NUT-06 info). Per the Cashu
    /// convention, a client should derive a mint's visual identity from this.
    pub fn icon_url(&self) -> Option<String> {
        self.parsed_info().and_then(|i| i.icon_url)
    }
}

/// A subset of a mint's NUT-06 `/v1/info` document. Unknown fields are ignored;
/// `nuts` is kept as a raw value since its shape varies by NUT.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MintInfo {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub pubkey: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub description_long: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub motd: Option<String>,
    #[serde(default)]
    pub tos_url: Option<String>,
    #[serde(default)]
    pub time: Option<i64>,
    /// Supported NUTs, verbatim (shape varies per NUT number).
    #[serde(default)]
    pub nuts: Option<serde_json::Value>,
}

/// One round-robin swap the auditor performed involving a mint. `state == "OK"`
/// means the swap settled; anything else (with an `error`) is a failure — the
/// core reliability signal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Swap {
    pub id: u64,
    pub from_id: u64,
    pub to_id: u64,
    pub from_url: String,
    pub to_url: String,
    pub amount: i64,
    pub fee: i64,
    /// ISO-8601 timestamp, e.g. `2026-07-04T15:46:07`. Lexicographically
    /// sortable, so no date lib is needed to find the most recent.
    pub created_at: String,
    /// Milliseconds the swap took.
    pub time_taken: f64,
    pub state: String,
    #[serde(default)]
    pub error: Option<String>,
}

impl Swap {
    /// Whether this swap settled successfully.
    pub fn is_ok(&self) -> bool {
        self.state.eq_ignore_ascii_case("ok")
    }
}

/// Aggregate auditor statistics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditorStats {
    pub total_balance: i64,
    pub total_swaps: i64,
    pub total_swaps_24h: i64,
    pub total_amount_swapped: i64,
    pub total_amount_swapped_24h: i64,
    pub average_swap_time: f64,
    pub average_swap_time_24h: f64,
}

/// Query filters for [`AuditorClient::swaps`].
#[derive(Debug, Clone, Default)]
pub struct SwapQuery {
    /// `Some(true)` → only swaps the mint *received*; `Some(false)` → only sent;
    /// `None` → both.
    pub received: Option<bool>,
    pub skip: Option<u32>,
    pub limit: Option<u32>,
}

// ─────────────────────────────── health ───────────────────────────────

/// A coarse reliability verdict derived from a mint's recent swap history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthRating {
    /// No audit swaps in the sample — the auditor has no signal on this mint.
    Unknown,
    /// Nearly all recent swaps settled.
    Healthy,
    /// A meaningful minority of recent swaps failed.
    Degraded,
    /// Recent swaps failed often — treat with caution.
    Unreliable,
}

/// A per-mint reliability summary computed from recent audit swaps. This is the
/// "audit information" a wallet surfaces next to a mint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MintHealth {
    pub mint_id: u64,
    /// How many swaps were examined.
    pub sampled_swaps: usize,
    pub ok: usize,
    pub failed: usize,
    /// `ok / sampled` in `0.0..=1.0`; `0.0` when the sample is empty.
    pub success_rate: f64,
    /// `created_at` of the most recent successful swap, if any.
    pub last_ok_at: Option<String>,
    /// `created_at` of the most recent failed swap, if any.
    pub last_failure_at: Option<String>,
    /// Average settle time (ms) over successful swaps, if any.
    pub avg_settle_ms: Option<f64>,
    /// Distinct recent error messages (most-recent-first, deduped, capped).
    pub recent_errors: Vec<String>,
}

impl MintHealth {
    /// Compute a health summary from a slice of swaps (already filtered to one
    /// mint). Pure — unit-testable without network.
    pub fn from_swaps(mint_id: u64, swaps: &[Swap]) -> Self {
        let sampled_swaps = swaps.len();
        let mut ok = 0usize;
        let mut failed = 0usize;
        let mut last_ok_at: Option<String> = None;
        let mut last_failure_at: Option<String> = None;
        let mut settle_sum = 0.0f64;
        let mut recent_errors: Vec<String> = Vec::new();

        for s in swaps {
            if s.is_ok() {
                ok += 1;
                settle_sum += s.time_taken;
                if last_ok_at.as_deref().map_or(true, |cur| s.created_at.as_str() > cur) {
                    last_ok_at = Some(s.created_at.clone());
                }
            } else {
                failed += 1;
                if last_failure_at.as_deref().map_or(true, |cur| s.created_at.as_str() > cur) {
                    last_failure_at = Some(s.created_at.clone());
                }
                if let Some(e) = &s.error {
                    if !recent_errors.iter().any(|x| x == e) {
                        recent_errors.push(e.clone());
                    }
                }
            }
        }
        recent_errors.truncate(5);
        let success_rate = if sampled_swaps == 0 {
            0.0
        } else {
            ok as f64 / sampled_swaps as f64
        };
        let avg_settle_ms = (ok > 0).then(|| settle_sum / ok as f64);

        MintHealth {
            mint_id,
            sampled_swaps,
            ok,
            failed,
            success_rate,
            last_ok_at,
            last_failure_at,
            avg_settle_ms,
            recent_errors,
        }
    }

    /// A coarse verdict. Thresholds are intentionally conservative: with fewer
    /// than 3 sampled swaps we stay `Unknown` rather than over-claiming.
    pub fn rating(&self) -> HealthRating {
        if self.sampled_swaps < 3 {
            return HealthRating::Unknown;
        }
        match self.success_rate {
            r if r >= 0.98 => HealthRating::Healthy,
            r if r >= 0.85 => HealthRating::Degraded,
            _ => HealthRating::Unreliable,
        }
    }
}

// ─────────────────────────────── client ───────────────────────────────

/// Async client for the Cashu mint auditor API.
#[derive(Debug, Clone)]
pub struct AuditorClient {
    base_url: String,
    http: reqwest::Client,
}

impl Default for AuditorClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditorClient {
    /// A client pointed at the public auditor ([`DEFAULT_BASE_URL`]).
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    /// A client pointed at a custom auditor deployment.
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("cashu-mint-audit/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            http,
        }
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, AuditError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self.http.get(&url).send().await?.error_for_status()?;
        resp.json::<T>().await.map_err(AuditError::from)
    }

    /// Every mint the auditor tracks, with its captured NUT-06 info.
    pub async fn list_mints(&self) -> Result<Vec<AuditedMint>, AuditError> {
        self.get_json("/mints/").await
    }

    /// Look a mint up by its URL. Errors [`AuditError::UnknownMint`] if the
    /// auditor has never seen it.
    pub async fn mint_by_url(&self, mint_url: &str) -> Result<AuditedMint, AuditError> {
        let url = format!(
            "{}/mints/url?url={}",
            self.base_url,
            urlencode(mint_url)
        );
        let resp = self.http.get(&url).send().await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND
            || resp.status() == reqwest::StatusCode::UNPROCESSABLE_ENTITY
        {
            return Err(AuditError::UnknownMint(mint_url.to_string()));
        }
        let resp = resp.error_for_status()?;
        // The endpoint may return a single object or a one-element list.
        let value: serde_json::Value = resp.json().await?;
        match value {
            serde_json::Value::Array(mut arr) => arr
                .drain(..)
                .next()
                .and_then(|v| serde_json::from_value(v).ok())
                .ok_or_else(|| AuditError::UnknownMint(mint_url.to_string())),
            other => serde_json::from_value(other)
                .map_err(|e| AuditError::Decode(e.to_string())),
        }
    }

    /// A single mint by its auditor id.
    pub async fn mint(&self, mint_id: u64) -> Result<AuditedMint, AuditError> {
        self.get_json(&format!("/mints/{mint_id}")).await
    }

    /// Swaps involving a mint (most recent first). Use [`SwapQuery`] to filter
    /// direction / paginate.
    pub async fn swaps(&self, mint_id: u64, q: &SwapQuery) -> Result<Vec<Swap>, AuditError> {
        let mut path = format!("/swaps/mint/{mint_id}");
        let mut sep = '?';
        if let Some(r) = q.received {
            path.push(sep);
            path.push_str(&format!("received={r}"));
            sep = '&';
        }
        if let Some(s) = q.skip {
            path.push(sep);
            path.push_str(&format!("skip={s}"));
            sep = '&';
        }
        if let Some(l) = q.limit {
            path.push(sep);
            path.push_str(&format!("limit={l}"));
        }
        self.get_json(&path).await
    }

    /// Aggregate auditor statistics.
    pub async fn stats(&self) -> Result<AuditorStats, AuditError> {
        self.get_json("/stats/").await
    }

    /// Fetch up to `sample` recent swaps for a mint and derive its [`MintHealth`].
    pub async fn health_for(&self, mint_id: u64, sample: u32) -> Result<MintHealth, AuditError> {
        let swaps = self
            .swaps(
                mint_id,
                &SwapQuery {
                    received: None,
                    skip: None,
                    limit: Some(sample),
                },
            )
            .await?;
        Ok(MintHealth::from_swaps(mint_id, &swaps))
    }

    /// Convenience: resolve a mint by URL and compute its health in one call.
    pub async fn health_for_url(&self, mint_url: &str, sample: u32) -> Result<MintHealth, AuditError> {
        let mint = self.mint_by_url(mint_url).await?;
        self.health_for(mint.id, sample).await
    }
}

/// Minimal percent-encoding for a query value (enough for mint URLs).
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swap(id: u64, state: &str, ts: &str, err: Option<&str>, ms: f64) -> Swap {
        Swap {
            id,
            from_id: 1,
            to_id: 2,
            from_url: "https://a".into(),
            to_url: "https://b".into(),
            amount: 10,
            fee: 1,
            created_at: ts.into(),
            time_taken: ms,
            state: state.into(),
            error: err.map(|e| e.into()),
        }
    }

    #[test]
    fn health_all_ok_is_healthy() {
        let swaps = vec![
            swap(1, "OK", "2026-07-01T10:00:00", None, 2000.0),
            swap(2, "OK", "2026-07-02T10:00:00", None, 4000.0),
            swap(3, "OK", "2026-07-03T10:00:00", None, 3000.0),
        ];
        let h = MintHealth::from_swaps(1, &swaps);
        assert_eq!(h.ok, 3);
        assert_eq!(h.failed, 0);
        assert_eq!(h.success_rate, 1.0);
        assert_eq!(h.rating(), HealthRating::Healthy);
        assert_eq!(h.last_ok_at.as_deref(), Some("2026-07-03T10:00:00"));
        assert_eq!(h.avg_settle_ms, Some(3000.0));
    }

    #[test]
    fn health_mixed_failures_and_last_seen() {
        let swaps = vec![
            swap(1, "OK", "2026-07-01T10:00:00", None, 2000.0),
            swap(2, "FAILED", "2026-07-04T10:00:00", Some("no route"), 0.0),
            swap(3, "FAILED", "2026-07-02T10:00:00", Some("no route"), 0.0),
            swap(4, "OK", "2026-07-03T10:00:00", None, 4000.0),
        ];
        let h = MintHealth::from_swaps(1, &swaps);
        assert_eq!(h.ok, 2);
        assert_eq!(h.failed, 2);
        assert_eq!(h.success_rate, 0.5);
        assert_eq!(h.rating(), HealthRating::Unreliable);
        assert_eq!(h.last_failure_at.as_deref(), Some("2026-07-04T10:00:00"));
        assert_eq!(h.last_ok_at.as_deref(), Some("2026-07-03T10:00:00"));
        assert_eq!(h.recent_errors, vec!["no route".to_string()]); // deduped
    }

    #[test]
    fn health_small_sample_is_unknown() {
        let swaps = vec![swap(1, "OK", "2026-07-01T10:00:00", None, 2000.0)];
        assert_eq!(MintHealth::from_swaps(1, &swaps).rating(), HealthRating::Unknown);
        assert_eq!(MintHealth::from_swaps(1, &[]).rating(), HealthRating::Unknown);
    }

    #[test]
    fn parses_info_string() {
        let m = AuditedMint {
            id: 1,
            url: "https://8333.space:3338".into(),
            info: Some(serde_json::Value::String(
                r#"{"name":"Cashu test mint","icon_url":"https://x/i.png","version":"Nutshell/0.20.2"}"#
                    .into(),
            )),
        };
        assert_eq!(m.name().as_deref(), Some("Cashu test mint"));
        assert_eq!(m.icon_url().as_deref(), Some("https://x/i.png"));
    }
}
