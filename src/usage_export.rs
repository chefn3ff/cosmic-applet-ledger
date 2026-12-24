// SPDX-License-Identifier: MPL-2.0

//! Opt-in usage history export (ISA F9).
//!
//! While `usage_export_enabled` is on and `usage_export_path` is set, the
//! refresh-owner process appends one JSON line per account per clock hour to
//! that file, so a notes app (Obsidian with Dataview, for example) can chart
//! usage over time. A line carries usage numbers only: never an email, a
//! display name, a token, an API key or an API key's name.

use crate::config::Config;
use crate::model::{ProviderId, UsageSnapshot};
use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How much of the file's end is read to find this hour's lines.
const TAIL_BYTES: u64 = 256 * 1024;

/// Serializes the check-then-append within one process, so two accounts'
/// refreshes finishing together never race on the hourly check.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// The last write error in this process, shown on the settings row.
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// What the configured path resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportPath {
    Unset,
    Relative,
    Absolute(PathBuf),
}

/// Resolves `raw`: empty is unset, `~/` expands to `home`, anything else
/// must already be absolute.
#[must_use]
pub fn resolve_path(raw: &str, home: Option<&Path>) -> ExportPath {
    let raw = raw.trim();
    if raw.is_empty() {
        return ExportPath::Unset;
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return match home {
            Some(home) => ExportPath::Absolute(home.join(rest)),
            None => ExportPath::Relative,
        };
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        ExportPath::Absolute(path)
    } else {
        ExportPath::Relative
    }
}

fn configured_path(config: &Config) -> ExportPath {
    resolve_path(&config.usage_export_path, dirs::home_dir().as_deref())
}

/// Shown on the settings row whenever the export is on but can't write.
/// The guidance itself lives in the `usage_export_path` file (C50.6) and the
/// README, so the popup stays to one short line.
pub const NOT_WRITING: &str = "Not writing: check usage_export_path";

/// The one-line description under the settings toggle. `shared_error` is
/// the refresh owner's last export error from the shared runtime state, so a
/// panel that doesn't write still shows when the export is failing.
#[must_use]
pub fn status_text(config: &Config, shared_error: Option<&str>) -> String {
    if !config.usage_export_enabled {
        return "Hourly usage log for other apps".to_string();
    }
    match configured_path(config) {
        ExportPath::Absolute(path)
            if shared_error.is_none()
                && last_error().is_none()
                && !path.is_dir()
                && path.parent().is_some_and(Path::is_dir) =>
        {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            format!("Hourly usage log to {name}")
        }
        _ => NOT_WRITING.to_string(),
    }
}

/// What the `usage_export_path` key file gets when the export is turned on
/// with no path set (C50.6). RON allows `//` comments, so the file still
/// reads as the empty value until a path goes between the quotes.
pub const PATH_TEMPLATE: &str = "\
// Ledger Usage Export: the file Ledger appends hourly usage lines to.
// Put the full path to a FILE (not a folder) between the quotes below.
// Start it with / or ~/ and make sure the folder it goes in already exists.
// Example: \"~/Notes/ai-usage.jsonl\"
// More: https://github.com/chefn3ff/cosmic-applet-ledger#usage-history-and-obsidian
\"\"
";

/// Writes `PATH_TEMPLATE` to `key_file` when it is missing or holds only an
/// empty value. A file holding a path or any other text, or a symlink, is
/// left alone. Returns whether the template was written.
///
/// # Errors
///
/// Returns the I/O error when the template can't be written.
pub fn ensure_path_template(key_file: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(key_file) {
        Ok(metadata) if !metadata.is_file() => return Ok(false),
        Ok(_) => {
            let text = std::fs::read_to_string(key_file)?;
            if !matches!(text.trim(), "" | "\"\"") {
                return Ok(false);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let Some(dir) = key_file.parent() else {
        return Ok(false);
    };
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(PATH_TEMPLATE.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    }
    temp.persist(key_file).map_err(|error| error.error)?;
    Ok(true)
}

#[must_use]
pub fn last_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|guard| guard.clone())
}

fn set_last_error(error: Option<String>) {
    if let Ok(mut guard) = LAST_ERROR.lock() {
        *guard = error;
    }
}

/// One line of the usage log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportLine {
    pub ts: DateTime<Utc>,
    pub provider: ProviderId,
    /// Opaque: the first 12 hex digits of SHA-256 over a per-install salt,
    /// the provider and the account id.
    pub account: String,
    pub windows: Vec<ExportWindow>,
    pub cost: Option<ExportCost>,
    pub tokens_today: Option<u64>,
    pub credits: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportWindow {
    pub label: String,
    pub used_percent: f32,
    pub reset_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportCost {
    pub used: f64,
    pub limit: Option<f64>,
    pub units: String,
}

/// Some account ids are derived from an email, so the hash is salted per
/// install: without the salt, a guessed email can't be confirmed against a
/// shared log. The provider goes in by its serialized name, which is stable.
#[must_use]
pub fn opaque_account(salt: &str, provider: ProviderId, account_id: &str) -> String {
    let provider = serde_json::to_value(provider)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(format!("{salt}:{provider}:{account_id}").as_bytes());
    hasher
        .finalize()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Reads the install's salt, creating it (16 random bytes as hex, mode 0600)
/// the first time. Two processes racing to create it both end up reading the
/// one that won.
///
/// # Errors
///
/// Returns the I/O error when the salt can't be read or created.
pub fn load_or_create_salt(path: &Path) -> std::io::Result<String> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let text = text.trim();
        if text.len() >= 32 {
            return Ok(text.to_string());
        }
    }
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let salt: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(salt.as_bytes())?;
            Ok(salt)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let text = std::fs::read_to_string(path)?;
            Ok(text.trim().to_string())
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(test))]
fn install_salt() -> Result<String, String> {
    static SALT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(salt) = SALT.get() {
        return Ok(salt.clone());
    }
    let path = crate::config::paths().state_dir.join("usage-export-salt");
    let salt = load_or_create_salt(&path)
        .map_err(|error| format!("can't create the account salt: {error}"))?;
    Ok(SALT.get_or_init(|| salt).clone())
}

#[cfg(test)]
#[allow(clippy::unnecessary_wraps)]
fn install_salt() -> Result<String, String> {
    Ok("test-salt".to_string())
}

/// Builds the line from a snapshot, copying only usage numbers.
#[must_use]
pub fn line_from_snapshot(
    salt: &str,
    provider: ProviderId,
    account_id: &str,
    snapshot: &UsageSnapshot,
    now: DateTime<Utc>,
) -> ExportLine {
    let credits = if snapshot.credits_by_key.is_empty() {
        None
    } else {
        Some(
            snapshot
                .credits_by_key
                .iter()
                .fold(0u64, |sum, key| sum.saturating_add(key.credits)),
        )
    };
    ExportLine {
        ts: now,
        provider,
        account: opaque_account(salt, provider, account_id),
        windows: snapshot
            .windows
            .iter()
            .map(|window| ExportWindow {
                label: window.label.clone(),
                used_percent: window.used_percent,
                reset_at: window.reset_at,
            })
            .collect(),
        cost: snapshot.provider_cost.as_ref().map(|cost| ExportCost {
            used: cost.used,
            limit: cost.limit,
            units: cost.units.clone(),
        }),
        tokens_today: snapshot
            .tokens_by_day
            .iter()
            .find(|day| day.is_today)
            .map(|day| day.token_count),
        credits,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Disabled,
    NoPath,
    AlreadyThisHour,
    Written,
}

/// Appends `snapshot`'s line when the export is on and this account has no
/// line yet in `now`'s clock hour. Called only by the refresh owner after a
/// successful refresh.
///
/// # Errors
///
/// Returns a readable reason when the path is relative or the file can't be
/// read or appended to. The same text is kept for the settings row.
pub fn record(
    config: &Config,
    provider: ProviderId,
    account_id: &str,
    snapshot: &UsageSnapshot,
    now: DateTime<Utc>,
) -> Result<Outcome, String> {
    if !config.usage_export_enabled {
        return Ok(Outcome::Disabled);
    }
    let path = match configured_path(config) {
        ExportPath::Unset => return Ok(Outcome::NoPath),
        ExportPath::Relative => {
            let error = "path must start with / or ~/".to_string();
            set_last_error(Some(error.clone()));
            return Err(error);
        }
        ExportPath::Absolute(path) if path.is_dir() => {
            let error = "path is a folder, not a file".to_string();
            set_last_error(Some(error.clone()));
            return Err(error);
        }
        ExportPath::Absolute(path) => path,
    };
    let salt = match install_salt() {
        Ok(salt) => salt,
        Err(error) => {
            set_last_error(Some(error.clone()));
            return Err(error);
        }
    };
    let line = line_from_snapshot(&salt, provider, account_id, snapshot, now);
    let result = append_once_per_hour(&path, &line);
    match &result {
        Ok(_) => set_last_error(None),
        Err(error) => set_last_error(Some(error.clone())),
    }
    result
}

fn append_once_per_hour(path: &Path, line: &ExportLine) -> Result<Outcome, String> {
    let _guard = WRITE_LOCK.lock().map_err(|_| "export lock poisoned")?;
    let file = open_for_append(path)?;
    if has_line_this_hour(&file, line)? {
        return Ok(Outcome::AlreadyThisHour);
    }
    let mut bytes = serde_json::to_vec(line).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    // One write on an O_APPEND file: the line lands whole at the end.
    let mut file = file;
    file.write_all(&bytes).map_err(|error| error.to_string())?;
    Ok(Outcome::Written)
}

/// Opens (creating if missing) without following a symlink, and refuses
/// anything but a regular file. Never truncates.
fn open_for_append(path: &Path) -> Result<std::fs::File, String> {
    // Check first so a device or FIFO at the path is never opened at all;
    // the check after the open covers a swap in between.
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err("not a regular file".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644);
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("not a regular file".to_string());
    }
    Ok(file)
}

#[derive(Deserialize)]
struct LineKey {
    ts: DateTime<Utc>,
    provider: ProviderId,
    account: String,
}

fn hour_of(ts: DateTime<Utc>) -> Option<DateTime<Utc>> {
    ts.with_minute(0)?.with_second(0)?.with_nanosecond(0)
}

fn has_line_this_hour(file: &std::fs::File, line: &ExportLine) -> Result<bool, String> {
    let mut file = file;
    let len = file.metadata().map_err(|error| error.to_string())?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))
        .map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file.take(TAIL_BYTES));
    if start > 0 {
        reader
            .skip_until(b'\n')
            .map_err(|error| error.to_string())?;
    }
    let hour = hour_of(line.ts);
    for text in reader.lines() {
        let Ok(text) = text else { continue };
        let Ok(key) = serde_json::from_str::<LineKey>(&text) else {
            continue;
        };
        if key.provider == line.provider && key.account == line.account && hour_of(key.ts) == hour {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        DayTokenUsage, KeyCreditUsage, ProviderCost, ProviderIdentity, UsageHeadline, UsageWindow,
    };
    use chrono::TimeZone;

    fn snapshot() -> UsageSnapshot {
        UsageSnapshot {
            provider: ProviderId::Claude,
            source: "test".to_string(),
            updated_at: Utc::now(),
            headline: UsageHeadline::default(),
            windows: vec![UsageWindow {
                label: "Session".to_string(),
                used_percent: 42.0,
                reset_at: None,
                window_seconds: Some(18_000),
                reset_description: Some("secret-description".to_string()),
                group: None,
            }],
            provider_cost: Some(ProviderCost {
                used: 1.5,
                limit: Some(10.0),
                units: "USD".to_string(),
            }),
            extra_usage: None,
            identity: ProviderIdentity {
                email: Some("person@example.com".to_string()),
                account_id: Some("acct-identity-123".to_string()),
                plan: Some("max".to_string()),
                display_name: Some("Example Person".to_string()),
            },
            tokens_by_day: vec![
                DayTokenUsage {
                    date: "2026-12-23".to_string(),
                    day_label: "Wed".to_string(),
                    token_count: 5,
                    is_today: false,
                },
                DayTokenUsage {
                    date: "2026-12-24".to_string(),
                    day_label: "Thu".to_string(),
                    token_count: 1234,
                    is_today: true,
                },
            ],
            tokens_by_model: Vec::new(),
            credits_by_key: vec![
                KeyCreditUsage {
                    key_name: Some("my-secret-key-name".to_string()),
                    credits: 300,
                },
                KeyCreditUsage {
                    key_name: None,
                    credits: 200,
                },
            ],
        }
    }

    fn export_config(dir: &Path, enabled: bool) -> Config {
        Config {
            usage_export_enabled: enabled,
            usage_export_path: dir.join("usage.jsonl").display().to_string(),
            ..Config::default()
        }
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 24, hour, minute, 0).unwrap()
    }

    fn lines(dir: &Path) -> Vec<ExportLine> {
        std::fs::read_to_string(dir.join("usage.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("line parses"))
            .collect()
    }

    // The export state (lock, last error) is process-wide, so tests that
    // write serialize on this.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// C50.1
    #[test]
    fn usage_export_is_off_by_default_with_no_path() {
        let config = Config::default();
        assert!(!config.usage_export_enabled);
        assert!(config.usage_export_path.is_empty());
    }

    /// C50.3
    #[test]
    fn usage_export_with_no_path_writes_nothing_and_says_so() {
        let _guard = TEST_LOCK.lock().unwrap();
        let config = Config {
            usage_export_enabled: true,
            ..Config::default()
        };
        let outcome = record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0));
        assert_eq!(outcome, Ok(Outcome::NoPath));
        assert_eq!(status_text(&config, None), NOT_WRITING);
    }

    /// C50.4
    #[test]
    fn usage_export_expands_home_and_refuses_relative_paths() {
        let home = Path::new("/home/example");
        assert_eq!(
            resolve_path("~/vault/ai.jsonl", Some(home)),
            ExportPath::Absolute(home.join("vault/ai.jsonl"))
        );
        assert_eq!(
            resolve_path("/var/tmp/ai.jsonl", Some(home)),
            ExportPath::Absolute(PathBuf::from("/var/tmp/ai.jsonl"))
        );
        assert_eq!(resolve_path("ai.jsonl", Some(home)), ExportPath::Relative);
        assert_eq!(resolve_path("", Some(home)), ExportPath::Unset);
        let config = Config {
            usage_export_enabled: true,
            usage_export_path: "vault/ai.jsonl".to_string(),
            ..Config::default()
        };
        assert_eq!(status_text(&config, None), NOT_WRITING);
        assert!(NOT_WRITING.contains("usage_export_path"));
    }

    /// C51.1: one line per account per clock hour, even after a restart
    /// (the check reads the file, not memory).
    #[test]
    fn usage_export_writes_once_per_account_per_hour() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = export_config(dir.path(), true);
        let snap = snapshot();
        assert_eq!(
            record(&config, ProviderId::Claude, "a", &snap, at(10, 5)),
            Ok(Outcome::Written)
        );
        assert_eq!(
            record(&config, ProviderId::Claude, "a", &snap, at(10, 55)),
            Ok(Outcome::AlreadyThisHour)
        );
        // A different account in the same hour gets its own line.
        assert_eq!(
            record(&config, ProviderId::Claude, "b", &snap, at(10, 56)),
            Ok(Outcome::Written)
        );
        assert_eq!(
            record(&config, ProviderId::Claude, "a", &snap, at(11, 0)),
            Ok(Outcome::Written)
        );
        assert_eq!(lines(dir.path()).len(), 3);
    }

    /// C51.4
    #[test]
    fn usage_export_line_has_the_listed_fields() {
        let line = line_from_snapshot("test-salt", ProviderId::Claude, "a", &snapshot(), at(9, 30));
        assert_eq!(line.provider, ProviderId::Claude);
        assert_eq!(line.account.len(), 12);
        assert_eq!(line.windows.len(), 1);
        assert_eq!(line.windows[0].label, "Session");
        assert!((line.windows[0].used_percent - 42.0).abs() < f32::EPSILON);
        assert_eq!(line.cost.as_ref().map(|cost| cost.used), Some(1.5));
        assert_eq!(line.tokens_today, Some(1234));
        assert_eq!(line.credits, Some(500));
        let json = serde_json::to_value(&line).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                "ts",
                "provider",
                "account",
                "windows",
                "cost",
                "tokens_today",
                "credits"
            ]
        );
    }

    /// A8: nothing identifying or secret reaches the bytes.
    #[test]
    fn usage_export_line_carries_no_identity_or_key_names() {
        let line = line_from_snapshot(
            "test-salt",
            ProviderId::Claude,
            "account-id-raw",
            &snapshot(),
            at(9, 30),
        );
        let text = serde_json::to_string(&line).unwrap();
        for secret in [
            "person@example.com",
            "Example Person",
            "acct-identity-123",
            "my-secret-key-name",
            "account-id-raw",
            "secret-description",
        ] {
            assert!(!text.contains(secret), "line leaked {secret}: {text}");
        }
    }

    /// A9
    #[test]
    fn usage_export_writes_nothing_while_off() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = export_config(dir.path(), false);
        assert_eq!(
            record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0)),
            Ok(Outcome::Disabled)
        );
        assert!(!dir.path().join("usage.jsonl").exists());
    }

    /// C51.5: concurrent appends never interleave.
    #[test]
    fn usage_export_parallel_appends_stay_whole_lines() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = export_config(dir.path(), true);
        let snap = snapshot();
        std::thread::scope(|scope| {
            for index in 0..16 {
                let config = &config;
                let snap = &snap;
                scope.spawn(move || {
                    record(
                        config,
                        ProviderId::Claude,
                        &format!("acct-{index}"),
                        snap,
                        at(12, 0),
                    )
                    .unwrap();
                });
            }
        });
        assert_eq!(lines(dir.path()).len(), 16);
    }

    /// C51.6: a symlink is refused, and earlier lines are kept byte for byte.
    #[test]
    fn usage_export_refuses_symlinks_and_never_rewrites() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.jsonl");
        std::fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("usage.jsonl")).unwrap();
        let config = export_config(dir.path(), true);
        assert!(record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0)).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"");

        let dir = tempfile::tempdir().unwrap();
        let prior = b"{\"not\":\"ours\"}\nnot json at all\n";
        std::fs::write(dir.path().join("usage.jsonl"), prior).unwrap();
        let config = export_config(dir.path(), true);
        record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0)).unwrap();
        let after = std::fs::read(dir.path().join("usage.jsonl")).unwrap();
        assert!(after.starts_with(prior));
        assert!(after.len() > prior.len());
    }

    /// C51.7: an unwritable folder returns an error and the row says so.
    #[test]
    fn usage_export_unwritable_path_reports_on_the_row() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            usage_export_enabled: true,
            usage_export_path: dir
                .path()
                .join("missing-folder/usage.jsonl")
                .display()
                .to_string(),
            ..Config::default()
        };
        assert!(record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0)).is_err());
        assert_eq!(status_text(&config, None), NOT_WRITING);
        // A good write clears the error again.
        let good = export_config(dir.path(), true);
        record(&good, ProviderId::Claude, "a", &snapshot(), at(10, 0)).unwrap();
        assert!(last_error().is_none());
    }

    /// C50.3, C50.4: a folder is refused, writes nothing, and the row points
    /// at the key file.
    #[test]
    fn usage_export_refuses_a_folder_path() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            usage_export_enabled: true,
            usage_export_path: dir.path().display().to_string(),
            ..Config::default()
        };
        assert!(record(&config, ProviderId::Claude, "a", &snapshot(), at(10, 0)).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(status_text(&config, None), NOT_WRITING);
        let good = export_config(dir.path(), true);
        record(&good, ProviderId::Claude, "a", &snapshot(), at(10, 0)).unwrap();
        assert_eq!(status_text(&good, None), "Hourly usage log to usage.jsonl");
    }

    /// C50.6: the template goes into a missing or empty key file, and a file
    /// holding a path or other text is never rewritten.
    #[test]
    fn usage_export_path_template_only_fills_an_empty_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert!(ensure_path_template(&missing).unwrap());
        assert_eq!(std::fs::read_to_string(&missing).unwrap(), PATH_TEMPLATE);

        let empty = dir.path().join("empty");
        std::fs::write(&empty, "\"\"").unwrap();
        assert!(ensure_path_template(&empty).unwrap());
        assert_eq!(std::fs::read_to_string(&empty).unwrap(), PATH_TEMPLATE);

        // Once written, it is not written again (it now holds comments).
        assert!(!ensure_path_template(&empty).unwrap());

        let set = dir.path().join("set");
        std::fs::write(&set, "\"~/notes/ai.jsonl\"").unwrap();
        assert!(!ensure_path_template(&set).unwrap());
        assert_eq!(
            std::fs::read_to_string(&set).unwrap(),
            "\"~/notes/ai.jsonl\""
        );

        let target = dir.path().join("target");
        std::fs::write(&target, "").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(!ensure_path_template(&link).unwrap());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "");
    }

    /// C50.6, C50.7: through COSMIC's own config reader, the template reads
    /// as the empty value, and the same file with a path filled in reads as
    /// that path, comments and all.
    #[test]
    fn usage_export_path_template_reads_through_cosmic_config() {
        use cosmic::cosmic_config::CosmicConfigEntry;
        let ctx =
            crate::config::cosmic_config_context(crate::config::APP_ID, Config::VERSION).unwrap();
        Config::default().write_entry(&ctx).unwrap();
        let key_file = crate::config::config_key_path("usage_export_path").unwrap();
        std::fs::remove_file(&key_file).ok();
        assert!(ensure_path_template(&key_file).unwrap());
        let config = Config::get_entry(&ctx).expect("template reads");
        assert!(config.usage_export_path.is_empty());

        let filled = PATH_TEMPLATE.replace("\n\"\"\n", "\n\"~/notes/ai.jsonl\"\n");
        std::fs::write(&key_file, filled).unwrap();
        let config = Config::get_entry(&ctx).expect("filled template reads");
        assert_eq!(config.usage_export_path, "~/notes/ai.jsonl");
    }

    /// A8: the install salt is made once (32 hex, owner-only) and reused, and
    /// the account hash changes with it, so a guessed id can't be confirmed
    /// against a shared log without the salt.
    #[test]
    fn usage_export_account_hash_is_salted_per_install() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("usage-export-salt");
        let first = load_or_create_salt(&path).unwrap();
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(load_or_create_salt(&path).unwrap(), first);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let a = opaque_account(&first, ProviderId::Cursor, "derived-from-email");
        assert_eq!(
            a,
            opaque_account(&first, ProviderId::Cursor, "derived-from-email")
        );
        assert_ne!(
            a,
            opaque_account("other-salt", ProviderId::Cursor, "derived-from-email")
        );
        assert_eq!(a.len(), 12);
    }

    /// C50.3: a panel that doesn't write shows the owner's shared error.
    #[test]
    fn usage_export_status_shows_the_owners_shared_error() {
        let dir = tempfile::tempdir().unwrap();
        let config = export_config(dir.path(), true);
        assert_eq!(status_text(&config, Some("Permission denied")), NOT_WRITING);
    }

    /// C51.6: a FIFO at the path is refused before it is ever opened.
    #[test]
    fn usage_export_refuses_a_fifo_without_opening_it() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("usage.jsonl");
        let c_path = std::ffi::CString::new(fifo.display().to_string()).unwrap();
        // SAFETY: c_path is a valid NUL-terminated path for the call.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) }, 0);
        let config = export_config(dir.path(), true);
        let error = record(&config, ProviderId::Claude, "a", &snapshot(), at(11, 0)).unwrap_err();
        assert_eq!(error, "not a regular file");
    }
}
