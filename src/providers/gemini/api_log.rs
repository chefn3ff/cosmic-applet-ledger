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
//! `total` is the response's `usageMetadata.totalTokenCount`. The log covers
//! every call made on this machine, whichever key made it. Ledger only reads
//! this file; it never creates, writes or truncates it.

use crate::error::GeminiError;
use crate::model::{
    DayTokenUsage, ModelTokenUsage, ProviderId, ProviderIdentity, UsageHeadline, UsageSnapshot,
};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const API_LOG_FILE: &str = "gemini-api-usage.jsonl";

/// Ledger reads at most the last 256 MiB; a bigger log is flagged partial.
pub const MAX_LOG_BYTES: u64 = 256 * 1024 * 1024;

/// A real line is under 200 bytes; anything past this is skipped unparsed.
const MAX_LINE_BYTES: usize = 4096;

pub const SOURCE: &str = "API key, this machine";
pub const SOURCE_PARTIAL: &str = "API key, this machine (partial log)";

#[must_use]
pub fn api_log_path() -> PathBuf {
    crate::config::paths().state_dir.join(API_LOG_FILE)
}

/// Seven days of API tokens (oldest first) and the top four models.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApiUsage {
    /// The log exists as a regular file and was read.
    pub present: bool,
    /// The log was bigger than the read cap, so older lines were not read.
    pub partial: bool,
    pub days: Vec<DayTokenUsage>,
    pub models: Vec<ModelTokenUsage>,
}

impl ApiUsage {
    #[must_use]
    pub fn has_calls(&self) -> bool {
        self.days.iter().any(|day| day.token_count > 0)
    }
}

/// The last seven local days of the log at `path`. Call it on a blocking
/// thread: it reads a file.
#[must_use]
pub fn read_api_usage_from(path: &Path) -> ApiUsage {
    let today = chrono::Local::now().date_naive();
    read_usage(path, MAX_LOG_BYTES, today, &chrono::Local)
}

fn read_usage<Tz: TimeZone>(path: &Path, cap: u64, today: NaiveDate, tz: &Tz) -> ApiUsage {
    let Some((reader, partial)) = open_log(path, cap) else {
        return ApiUsage::default();
    };
    if partial {
        tracing::warn!(
            cap_bytes = cap,
            "gemini API log is larger than Ledger reads; charts are partial (rotate the log)"
        );
    }
    let (days, models) = usage_from_reader(reader, today, tz);
    ApiUsage {
        present: true,
        partial,
        days,
        models,
    }
}

/// Opens the log only as a regular file: non-blocking (a FIFO with no writer
/// cannot hang the refresh) and without following a symlink. Returns a reader
/// positioned at the first whole line of the last `cap` bytes.
fn open_log(path: &Path, cap: u64) -> Option<(BufReader<std::io::Take<std::fs::File>>, bool)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let mut file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let len = metadata.len();
    let partial = len > cap;
    if partial {
        file.seek(SeekFrom::Start(len - cap)).ok()?;
    }
    let mut reader = BufReader::new(file.take(cap));
    if partial {
        // The seek most likely landed mid-line; drop that fragment.
        reader.skip_until(b'\n').ok()?;
    }
    Some((reader, partial))
}

#[derive(Deserialize)]
struct Record<'a> {
    #[serde(borrow)]
    ts: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    model: std::borrow::Cow<'a, str>,
    total: u64,
}

/// Sums the lines dated `today` (in `tz`) and the six days before it.
fn usage_from_reader<R: BufRead, Tz: TimeZone>(
    mut reader: R,
    today: NaiveDate,
    tz: &Tz,
) -> (Vec<DayTokenUsage>, Vec<ModelTokenUsage>) {
    let first_day = today - chrono::Duration::days(6);
    let mut day_totals: HashMap<NaiveDate, u64> = HashMap::new();
    let mut model_totals: HashMap<String, u64> = HashMap::new();
    let mut line = Vec::with_capacity(256);
    loop {
        line.clear();
        let Ok(read) = reader
            .by_ref()
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)
        else {
            break;
        };
        if read == 0 {
            break;
        }
        if line.last() != Some(&b'\n') && line.len() > MAX_LINE_BYTES {
            // Oversized: drop the rest of it without buffering.
            if reader.skip_until(b'\n').is_err() {
                break;
            }
            continue;
        }
        let Some((date, model, tokens)) = parse_line(&line, tz) else {
            continue;
        };
        if date < first_day || date > today {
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
        .filter(|(_, tokens)| *tokens > 0)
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

    (days, models)
}

/// One log line as (local date, normalized model id, tokens), or `None`.
fn parse_line<Tz: TimeZone>(line: &[u8], tz: &Tz) -> Option<(NaiveDate, String, u64)> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    // A typed record: unknown fields are skipped without building a JSON
    // tree, and `u64` refuses negative or fractional counts.
    let record: Record<'_> = serde_json::from_slice(line).ok()?;
    let date = DateTime::parse_from_rfc3339(&record.ts)
        .ok()?
        .with_timezone(tz)
        .date_naive();
    let model = normalize_model(&record.model)?;
    Some((date, model, record.total))
}

/// "models/gemini-2.5-flash" -> "gemini-2.5-flash". Refuses control
/// characters, over-long ids and ids with no name left.
fn normalize_model(raw: &str) -> Option<String> {
    if raw.len() > 200 || raw.chars().any(char::is_control) {
        return None;
    }
    let id = raw.trim();
    let id = id.strip_prefix("models/").unwrap_or(id).trim();
    if friendly_model_name(id).is_empty() {
        return None;
    }
    Some(id.to_string())
}

/// "gemini-4-neon" -> "Gemini 4 Neon", "gemini-2.5-flash" -> "Gemini 2.5 Flash".
fn friendly_model_name(model_id: &str) -> String {
    model_id
        .split(['-', '/'])
        .filter(|part| !part.trim().is_empty())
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

/// The errors that mean "this account has no Code Assist quota", the only
/// ones the API charts stand in for. Everything else (account storage,
/// 5xx, network, sign-in, rate limit) stays an error so the runtime shows it
/// and backs off.
fn no_code_assist_quota(error: &GeminiError) -> bool {
    matches!(
        error,
        GeminiError::NoCloudaicompanionProject
            | GeminiError::NoUsageData
            | GeminiError::QuotaHttp { status: 403 | 404 }
            | GeminiError::LoadCodeAssistHttp { status: 403 | 404 }
    )
}

/// Adds the API charts to a quota snapshot, or stands in for an account that
/// has no Code Assist quota.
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
        Err(error) if no_code_assist_quota(&error) && usage.present => {
            tracing::info!(error = %error, "gemini has no Code Assist quota; showing API-key usage from the local log");
            Ok(UsageSnapshot {
                provider: ProviderId::Gemini,
                source: if usage.partial {
                    SOURCE_PARTIAL
                } else {
                    SOURCE
                }
                .to_string(),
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
                // Both charts come from this read, empty or not, so nothing
                // from an older read survives.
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
    use crate::model::UsageWindow;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    const TODAY: (i32, u32, u32) = (2026, 12, 5);

    fn today() -> NaiveDate {
        day(TODAY.0, TODAY.1, TODAY.2)
    }

    fn line(date: &str, model: &str, total: &str) -> String {
        format!(r#"{{"ts":"{date}T12:00:00Z","model":"{model}","total":{total}}}"#)
    }

    /// Buckets in UTC, so results never depend on the machine's timezone.
    fn usage(log: &str) -> (Vec<DayTokenUsage>, Vec<ModelTokenUsage>) {
        usage_from_reader(log.as_bytes(), today(), &Utc)
    }

    fn present(log: &str) -> ApiUsage {
        let (days, models) = usage(log);
        ApiUsage {
            present: true,
            partial: false,
            days,
            models,
        }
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
        let (days, models) = usage(&log);
        assert_eq!(days.len(), 7);
        assert_eq!(days[0].date, "2026-11-29");
        assert_eq!(days[0].token_count, 7);
        assert_eq!(days[5].token_count, 30);
        assert!(days[6].is_today);
        assert_eq!(days[6].day_label, "Today");
        assert_eq!(days[6].token_count, 150);
        assert_eq!(models[0].model_name, "Gemini 4 Neon");
        assert_eq!(models[0].token_count, 150);
        assert_eq!(models[1].model_name, "Gemini 4 Argon");
        assert_eq!(models[2].model_name, "Gemini 2.5 Flash");
    }

    #[test]
    fn keeps_top_four_models() {
        let log = (1..=6)
            .map(|n| line("2026-12-05", &format!("gemini-m{n}"), &n.to_string()))
            .collect::<Vec<_>>()
            .join("\n");
        let (days, models) = usage(&log);
        assert_eq!(models.len(), 4);
        assert_eq!(models[0].token_count, 6);
        assert_eq!(days[6].token_count, 21);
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
        let (days, models) = usage(&log);
        let total: u64 = days.iter().map(|d| d.token_count).sum();
        assert_eq!(total, 4);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].model_name, "Gemini Ok");
    }

    #[test]
    fn huge_counts_saturate() {
        let log = [
            line("2026-12-05", "gemini-x", &u64::MAX.to_string()),
            line("2026-12-05", "gemini-x", "10"),
        ]
        .join("\n");
        let (days, models) = usage(&log);
        assert_eq!(days[6].token_count, u64::MAX);
        assert_eq!(models[0].token_count, u64::MAX);
    }

    #[test]
    fn oversized_line_is_skipped_and_the_next_line_counts() {
        let huge = format!(
            r#"{{"ts":"2026-12-05T12:00:00Z","model":"gemini-x","total":5,"pad":"{}"}}"#,
            "x".repeat(1024 * 1024)
        );
        let log = format!("{huge}\n{}\n", line("2026-12-05", "gemini-ok", "3"));
        let (days, models) = usage(&log);
        assert_eq!(days[6].token_count, 3);
        assert_eq!(models.len(), 1);
    }

    #[test]
    fn prefixed_model_ids_merge_into_one_row() {
        let log = [
            line("2026-12-05", "gemini-2.5-flash", "50"),
            line("2026-12-05", "models/gemini-2.5-flash", "60"),
        ]
        .join("\n");
        let (_, models) = usage(&log);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].model_name, "Gemini 2.5 Flash");
        assert_eq!(models[0].token_count, 110);
    }

    #[test]
    fn control_characters_and_empty_names_drop_the_line() {
        let log = [
            r#"{"ts":"2026-12-05T12:00:00Z","model":"gemini-pro\nInjected","total":9}"#.to_string(),
            r#"{"ts":"2026-12-05T12:00:00Z","model":"gemini\u001b[31m","total":9}"#.to_string(),
            line("2026-12-05", "models/", "9"),
            line("2026-12-05", "---", "9"),
            line("2026-12-05", "gemini-ok", "1"),
        ]
        .join("\n");
        let (days, models) = usage(&log);
        assert_eq!(days[6].token_count, 1);
        assert_eq!(models.len(), 1);
    }

    #[test]
    fn day_bucketing_follows_the_timezone_given() {
        let log = r#"{"ts":"2026-12-05T23:30:00Z","model":"gemini-x","total":5}"#;
        let utc = usage_from_reader(log.as_bytes(), today(), &Utc).0;
        assert_eq!(utc[6].token_count, 5);
        let plus_13 = chrono::FixedOffset::east_opt(13 * 3600).unwrap();
        let shifted = usage_from_reader(log.as_bytes(), day(2026, 12, 6), &plus_13).0;
        assert_eq!(shifted[6].token_count, 5);
        assert_eq!(shifted[6].date, "2026-12-06");
    }

    #[test]
    fn empty_log_has_no_calls() {
        assert!(!present("").has_calls());
    }

    fn some_usage() -> ApiUsage {
        present(&line("2026-12-05", "gemini-4-neon", "42"))
    }

    #[test]
    fn no_quota_errors_fall_back_to_api_charts() {
        for error in [
            GeminiError::QuotaHttp { status: 403 },
            GeminiError::QuotaHttp { status: 404 },
            GeminiError::LoadCodeAssistHttp { status: 403 },
            GeminiError::LoadCodeAssistHttp { status: 404 },
            GeminiError::NoCloudaicompanionProject,
            GeminiError::NoUsageData,
        ] {
            let snapshot = merge(
                Err(error),
                some_usage(),
                Some("me@example.com".to_string()),
                Utc::now(),
            )
            .expect("fallback snapshot");
            assert!(snapshot.windows.is_empty());
            assert_eq!(snapshot.source, SOURCE);
            assert!(snapshot.source.contains("this machine"));
            assert_eq!(snapshot.tokens_by_day[6].token_count, 42);
            assert_eq!(snapshot.tokens_by_model[0].model_name, "Gemini 4 Neon");
            assert_eq!(snapshot.identity.email.as_deref(), Some("me@example.com"));
        }
    }

    #[test]
    fn other_errors_surface_even_with_calls() {
        let usage = some_usage();
        assert!(usage.has_calls(), "fixture must contain calls");
        for error in [
            GeminiError::Unauthorized,
            GeminiError::TokenRefreshHttp { status: 400 },
            GeminiError::RateLimited {
                retry_after_secs: Some(30),
            },
            GeminiError::AccountStorage("tokens.json missing".to_string()),
            GeminiError::QuotaHttp { status: 503 },
            GeminiError::LoadCodeAssistHttp { status: 500 },
        ] {
            assert!(merge(Err(error), usage.clone(), None, Utc::now()).is_err());
        }
    }

    #[test]
    fn no_log_file_keeps_the_error() {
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
    fn present_log_with_no_calls_in_window_replaces_both_charts() {
        let usage = present(&line("2026-11-01", "gemini-old", "99"));
        assert!(!usage.has_calls());
        let snapshot = merge(
            Err(GeminiError::QuotaHttp { status: 403 }),
            usage,
            None,
            Utc::now(),
        )
        .unwrap();
        assert_eq!(snapshot.tokens_by_day.len(), 7);
        assert!(snapshot.tokens_by_day.iter().all(|d| d.token_count == 0));
        assert!(snapshot.tokens_by_model.is_empty());
    }

    #[test]
    fn zero_token_calls_still_count_as_a_present_log() {
        let usage = present(&line("2026-12-05", "gemini-x", "0"));
        assert!(
            merge(
                Err(GeminiError::QuotaHttp { status: 403 }),
                usage,
                None,
                Utc::now()
            )
            .is_ok()
        );
    }

    #[test]
    fn quota_snapshot_keeps_its_window_and_gains_both_charts() {
        let window = UsageWindow {
            label: "Flash".to_string(),
            used_percent: 40.0,
            reset_at: None,
            window_seconds: None,
            reset_description: None,
            group: None,
        };
        let base = UsageSnapshot {
            provider: ProviderId::Gemini,
            source: "OAuth".to_string(),
            updated_at: Utc::now(),
            headline: UsageHeadline::first_available(&[]),
            windows: vec![window.clone()],
            provider_cost: None,
            extra_usage: None,
            identity: ProviderIdentity::default(),
            tokens_by_day: Vec::new(),
            tokens_by_model: Vec::new(),
            credits_by_key: Vec::new(),
        };
        let merged = merge(Ok(base), some_usage(), None, Utc::now()).unwrap();
        assert_eq!(merged.windows, vec![window]);
        assert_eq!(merged.source, "OAuth");
        assert_eq!(merged.tokens_by_day[6].token_count, 42);
        assert_eq!(merged.tokens_by_model[0].token_count, 42);
    }

    #[test]
    fn oversized_log_reads_the_tail_and_is_flagged_partial() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(API_LOG_FILE);
        let old = line("2026-12-04", "gemini-old", "1000");
        let new = line("2026-12-05", "gemini-new", "7");
        std::fs::write(&path, format!("{old}\n{old}\n{old}\n{new}\n")).unwrap();
        let usage = read_usage(&path, new.len() as u64 + 20, today(), &Utc);
        assert!(usage.present);
        assert!(usage.partial);
        assert_eq!(usage.days[6].token_count, 7);
        assert_eq!(usage.days[5].token_count, 0);
        let snapshot = merge(
            Err(GeminiError::QuotaHttp { status: 403 }),
            usage,
            None,
            Utc::now(),
        )
        .unwrap();
        assert_eq!(snapshot.source, SOURCE_PARTIAL);
    }

    #[test]
    fn missing_file_reads_as_no_log() {
        let dir = tempfile::tempdir().unwrap();
        let usage = read_usage(
            &dir.path().join("absent.jsonl"),
            MAX_LOG_BYTES,
            today(),
            &Utc,
        );
        assert!(!usage.present);
    }

    #[cfg(unix)]
    #[test]
    fn fifo_at_the_log_path_reads_as_no_log_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(API_LOG_FILE);
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read_usage(&path, MAX_LOG_BYTES, today(), &Utc));
        });
        let usage = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("reading a FIFO must not block");
        assert!(!usage.present);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_at_the_log_path_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.jsonl");
        std::fs::write(&target, line("2026-12-05", "gemini-x", "5")).unwrap();
        let path = dir.path().join(API_LOG_FILE);
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(!read_usage(&path, MAX_LOG_BYTES, today(), &Utc).present);
    }
}
