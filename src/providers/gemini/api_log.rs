// SPDX-License-Identifier: MPL-2.0

//! Gemini API-key usage, read from a local log.
//!
//! Google has no usage endpoint for an AI Studio API key, so Ledger cannot ask
//! for it. Tools that call the Gemini API append one JSON line per call to
//! `$XDG_STATE_HOME/cosmic-applet-ledger/gemini-api-usage.jsonl`:
//!
//! ```json
//! {"ts":"2026-12-05T14:02:11Z","model":"gemini-4-neon","total":107651}
//! ```
//!
//! `total` is the response's `usageMetadata.totalTokenCount`. Ledger only reads
//! this file; it never creates, writes or truncates it.

use crate::error::GeminiError;
use crate::model::{
    DayTokenUsage, ModelTokenUsage, ProviderId, ProviderIdentity, UsageHeadline, UsageSnapshot,
};
use chrono::{DateTime, Local, NaiveDate, Utc};
use std::collections::HashMap;
use std::path::PathBuf;

pub const API_LOG_FILE: &str = "gemini-api-usage.jsonl";

/// Read at most this much of the log, so a runaway writer can't stall a refresh.
const MAX_LOG_BYTES: u64 = 32 * 1024 * 1024;

#[must_use]
pub fn api_log_path() -> PathBuf {
    crate::config::paths().state_dir.join(API_LOG_FILE)
}

/// Seven days of API tokens (oldest first) and the top four models.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApiUsage {
    pub days: Vec<DayTokenUsage>,
    pub models: Vec<ModelTokenUsage>,
}

impl ApiUsage {
    #[must_use]
    pub fn has_calls(&self) -> bool {
        self.days.iter().any(|day| day.token_count > 0)
    }
}

/// The log's last seven local days, or nothing when the file is missing,
/// unreadable or larger than `MAX_LOG_BYTES` (only its tail is read then).
#[must_use]
pub fn read_api_usage() -> ApiUsage {
    read_api_usage_from(&api_log_path())
}

#[must_use]
pub fn read_api_usage_from(path: &std::path::Path) -> ApiUsage {
    let Some(content) = read_tail(path) else {
        return ApiUsage::default();
    };
    usage_from_log(&content, Local::now().date_naive())
}

fn read_tail(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX_LOG_BYTES {
        file.seek(SeekFrom::Start(len - MAX_LOG_BYTES)).ok()?;
    }
    let mut bytes = Vec::new();
    file.take(MAX_LOG_BYTES).read_to_end(&mut bytes).ok()?;
    // A cut at the start, or a torn line from a concurrent append, only loses
    // that line: invalid UTF-8 is replaced and the line fails to parse.
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Pure: sums the log's lines dated `today` and the six days before it.
#[must_use]
pub fn usage_from_log(content: &str, today: NaiveDate) -> ApiUsage {
    let first_day = today - chrono::Duration::days(6);
    let mut day_totals: HashMap<NaiveDate, u64> = HashMap::new();
    let mut model_totals: HashMap<String, u64> = HashMap::new();
    for line in content.lines() {
        let Some((date, model, tokens)) = parse_line(line) else {
            continue;
        };
        if date < first_day || date > today || tokens == 0 {
            continue;
        }
        let day = day_totals.entry(date).or_default();
        *day = day.saturating_add(tokens);
        let per_model = model_totals.entry(model).or_default();
        *per_model = per_model.saturating_add(tokens);
    }

    let days = (0..7)
        .rev()
        .map(|offset| {
            let date = today - chrono::Duration::days(offset);
            let is_today = offset == 0;
            DayTokenUsage {
                date: date.format("%Y-%m-%d").to_string(),
                day_label: if is_today {
                    "Today".to_string()
                } else {
                    date.format("%a").to_string()
                },
                token_count: day_totals.get(&date).copied().unwrap_or(0),
                is_today,
            }
        })
        .collect();

    let mut models: Vec<_> = model_totals
        .into_iter()
        .map(|(model_id, token_count)| ModelTokenUsage {
            model_name: friendly_model_name(&model_id),
            token_count,
        })
        .collect();
    models.sort_by(|a, b| {
        b.token_count
            .cmp(&a.token_count)
            .then_with(|| a.model_name.cmp(&b.model_name))
    });
    models.truncate(4);

    ApiUsage { days, models }
}

fn parse_line(line: &str) -> Option<(NaiveDate, String, u64)> {
    let value = serde_json::from_str::<serde_json::Value>(line).ok()?;
    let ts = value.get("ts")?.as_str()?;
    let date = DateTime::parse_from_rfc3339(ts)
        .ok()?
        .with_timezone(&Local)
        .date_naive();
    let model = value.get("model")?.as_str()?.trim();
    if model.is_empty() || model.len() > 200 {
        return None;
    }
    // as_u64 refuses negatives and fractions, so a bad count drops the line.
    let tokens = value.get("total")?.as_u64()?;
    Some((date, model.to_string(), tokens))
}

/// "gemini-4-neon" -> "Gemini 4 Neon", "models/gemini-2.5-flash" -> "Gemini 2.5 Flash".
fn friendly_model_name(model_id: &str) -> String {
    let id = model_id.rsplit('/').next().unwrap_or(model_id);
    id.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Errors that need the user to act on the account; these still surface even
/// when the log has calls, so a dead sign-in or a rate-limit backoff is not hidden.
fn needs_account_attention(error: &GeminiError) -> bool {
    matches!(
        error,
        GeminiError::Unauthorized
            | GeminiError::TokenRefreshHttp { .. }
            | GeminiError::RateLimited { .. }
    )
}

/// Adds the API charts to a quota snapshot, or stands in for a failed quota call.
pub fn merge(
    quota: Result<UsageSnapshot, GeminiError>,
    usage: ApiUsage,
    email: Option<String>,
    now: DateTime<Utc>,
) -> Result<UsageSnapshot, GeminiError> {
    match quota {
        Ok(mut snapshot) => {
            if usage.has_calls() {
                snapshot.tokens_by_day = usage.days;
                snapshot.tokens_by_model = usage.models;
            }
            Ok(snapshot)
        }
        Err(error) if !needs_account_attention(&error) && usage.has_calls() => {
            tracing::info!(error = %error, "gemini quota unavailable; showing API-key usage from the local log");
            Ok(UsageSnapshot {
                provider: ProviderId::Gemini,
                source: "API key (local log)".to_string(),
                updated_at: now,
                headline: UsageHeadline::first_available(&[]),
                windows: Vec::new(),
                provider_cost: None,
                extra_usage: None,
                identity: ProviderIdentity {
                    email,
                    plan: Some("API key".to_string()),
                    ..Default::default()
                },
                tokens_by_day: usage.days,
                tokens_by_model: usage.models,
                credits_by_key: Vec::new(),
            })
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    // Noon UTC stays on the same calendar day in every timezone within ±11h.
    fn line(date: &str, model: &str, total: &str) -> String {
        format!(r#"{{"ts":"{date}T12:00:00Z","model":"{model}","total":{total}}}"#)
    }

    #[test]
    fn sums_last_seven_days_by_day_and_model() {
        let log = [
            line("2026-12-05", "gemini-4-neon", "100"),
            line("2026-12-05", "gemini-4-neon", "50"),
            line("2026-12-04", "gemini-4-argon", "30"),
            line("2026-11-29", "gemini-2.5-flash", "7"),
        ]
        .join("\n");
        let usage = usage_from_log(&log, day(2026, 12, 5));
        assert_eq!(usage.days.len(), 7);
        assert_eq!(usage.days[0].date, "2026-11-29");
        assert_eq!(usage.days[0].token_count, 7);
        assert_eq!(usage.days[5].token_count, 30);
        assert!(usage.days[6].is_today);
        assert_eq!(usage.days[6].day_label, "Today");
        assert_eq!(usage.days[6].token_count, 150);
        assert_eq!(usage.models[0].model_name, "Gemini 4 Neon");
        assert_eq!(usage.models[0].token_count, 150);
        assert_eq!(usage.models[1].model_name, "Gemini 4 Argon");
        assert_eq!(usage.models[2].model_name, "Gemini 2.5 Flash");
    }

    #[test]
    fn keeps_top_four_models() {
        let log = (1..=6)
            .map(|n| line("2026-12-05", &format!("gemini-m{n}"), &n.to_string()))
            .collect::<Vec<_>>()
            .join("\n");
        let usage = usage_from_log(&log, day(2026, 12, 5));
        assert_eq!(usage.models.len(), 4);
        assert_eq!(usage.models[0].token_count, 6);
        assert_eq!(usage.days[6].token_count, 21);
    }

    #[test]
    fn bad_and_out_of_window_lines_are_skipped() {
        let log = [
            "not json".to_string(),
            r#"{"ts":"2026-12-05T12:00:00Z","model":"gemini-x"}"#.to_string(),
            line("2026-12-05", "gemini-x", "-5"),
            line("2026-12-05", "gemini-x", "1.5"),
            line("2026-12-05", "", "9"),
            r#"{"ts":"yesterday","model":"gemini-x","total":9}"#.to_string(),
            line("2026-11-28", "gemini-x", "9"),
            line("2026-12-06", "gemini-x", "9"),
            r#"{"ts":"2026-12-05T12:00"#.to_string(),
            line("2026-12-05", "gemini-ok", "4"),
        ]
        .join("\n");
        let usage = usage_from_log(&log, day(2026, 12, 5));
        let total: u64 = usage.days.iter().map(|d| d.token_count).sum();
        assert_eq!(total, 4);
        assert_eq!(usage.models.len(), 1);
        assert_eq!(usage.models[0].model_name, "Gemini Ok");
    }

    #[test]
    fn huge_counts_saturate() {
        let log = [
            line("2026-12-05", "gemini-x", &u64::MAX.to_string()),
            line("2026-12-05", "gemini-x", "10"),
        ]
        .join("\n");
        let usage = usage_from_log(&log, day(2026, 12, 5));
        assert_eq!(usage.days[6].token_count, u64::MAX);
        assert_eq!(usage.models[0].token_count, u64::MAX);
    }

    #[test]
    fn empty_log_has_no_calls() {
        assert!(!usage_from_log("", day(2026, 12, 5)).has_calls());
    }

    fn some_usage() -> ApiUsage {
        usage_from_log(&line("2026-12-05", "gemini-4-neon", "42"), day(2026, 12, 5))
    }

    #[test]
    fn quota_403_falls_back_to_api_charts() {
        let result = merge(
            Err(GeminiError::QuotaHttp { status: 403 }),
            some_usage(),
            Some("me@example.com".to_string()),
            Utc::now(),
        )
        .expect("fallback snapshot");
        assert!(result.windows.is_empty());
        assert_eq!(result.source, "API key (local log)");
        assert_eq!(result.tokens_by_day[6].token_count, 42);
        assert_eq!(result.tokens_by_model[0].model_name, "Gemini 4 Neon");
        assert_eq!(result.identity.email.as_deref(), Some("me@example.com"));
    }

    #[test]
    fn no_project_and_no_windows_also_fall_back() {
        for error in [
            GeminiError::NoCloudaicompanionProject,
            GeminiError::NoUsageData,
            GeminiError::LoadCodeAssistHttp { status: 403 },
        ] {
            assert!(merge(Err(error), some_usage(), None, Utc::now()).is_ok());
        }
    }

    #[test]
    fn sign_in_and_rate_limit_errors_still_surface() {
        for error in [
            GeminiError::Unauthorized,
            GeminiError::TokenRefreshHttp { status: 400 },
            GeminiError::RateLimited {
                retry_after_secs: Some(30),
            },
        ] {
            assert!(merge(Err(error), some_usage(), None, Utc::now()).is_err());
        }
    }

    #[test]
    fn quota_error_without_calls_stays_an_error() {
        let result = merge(
            Err(GeminiError::QuotaHttp { status: 403 }),
            ApiUsage::default(),
            None,
            Utc::now(),
        );
        assert!(matches!(
            result,
            Err(GeminiError::QuotaHttp { status: 403 })
        ));
    }

    #[test]
    fn quota_snapshot_gains_api_charts() {
        let quota = merge(
            Err(GeminiError::QuotaHttp { status: 403 }),
            some_usage(),
            None,
            Utc::now(),
        )
        .unwrap();
        let mut base = quota.clone();
        base.tokens_by_day.clear();
        base.tokens_by_model.clear();
        let merged = merge(Ok(base), some_usage(), None, Utc::now()).unwrap();
        assert_eq!(merged.tokens_by_day[6].token_count, 42);
    }

    #[test]
    fn missing_file_reads_as_no_calls() {
        let dir = std::env::temp_dir().join(format!("ledger-api-log-{}", std::process::id()));
        assert!(read_tail(&dir.join("absent.jsonl")).is_none());
    }
}
