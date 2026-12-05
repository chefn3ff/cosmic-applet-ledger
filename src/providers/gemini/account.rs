// SPDX-License-Identifier: MPL-2.0

use crate::account_selection::select_account_after_login;
use crate::config::{Config, ManagedGeminiAccountConfig, managed_gemini_account_dir};
use crate::model::ProviderId;
use chrono::Utc;

pub fn normalized_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

pub fn new_account_id() -> String {
    let millis = Utc::now().timestamp_millis();
    format!("gemini-{millis}-{}", std::process::id())
}

pub(crate) fn find_matching_account<'a>(
    config: &'a Config,
    email: &str,
) -> Option<&'a ManagedGeminiAccountConfig> {
    let needle = normalized_email(email);
    config
        .gemini_managed_accounts
        .iter()
        .find(|account| normalized_email(&account.email) == needle)
}

pub fn apply_login_account(config: &mut Config, account: ManagedGeminiAccountConfig) {
    let account_id = account.id.clone();
    config
        .gemini_managed_accounts
        .retain(|existing| existing.id != account_id);
    let incoming_email = account.email.clone();
    config.gemini_managed_accounts.push(account);
    dedupe_managed_accounts(config);
    // Dedupe may have folded the new account into an older one for the same
    // identity; select whichever survived, never an id that's gone.
    let selected_id = if config
        .gemini_managed_accounts
        .iter()
        .any(|a| a.id == account_id)
    {
        account_id
    } else {
        config
            .gemini_managed_accounts
            .iter()
            .find(|existing| normalized_email(&existing.email) == normalized_email(&incoming_email))
            .map_or(account_id, |survivor| survivor.id.clone())
    };
    select_account_after_login(config, ProviderId::Gemini, selected_id);
}

pub fn sync_managed_accounts(config: &mut Config) -> bool {
    let changed = dedupe_managed_accounts(config);
    let dirs_changed = resync_managed_dirs(config);
    changed || dirs_changed
}

fn resync_managed_dirs(config: &mut Config) -> bool {
    let mut changed = false;
    for account in &mut config.gemini_managed_accounts {
        let canonical = managed_gemini_account_dir(&account.id);
        if account.account_root != canonical {
            account.account_root = canonical;
            changed = true;
        }
    }
    changed
}

fn dedupe_managed_accounts(config: &mut Config) -> bool {
    let original_selected = config.selected_gemini_account_ids.clone();
    let mut selected_ids = original_selected.clone();
    let original_len = config.gemini_managed_accounts.len();
    let mut deduped: Vec<ManagedGeminiAccountConfig> = Vec::new();

    for account in config.gemini_managed_accounts.drain(..) {
        let email_key = normalized_email(&account.email);

        if let Some(index) = deduped
            .iter()
            .position(|existing| normalized_email(&existing.email) == email_key)
        {
            let existing = deduped.remove(index);
            let keep_existing = prefer_managed_account(&existing, &account, &original_selected);
            let (mut winner, loser) = if keep_existing {
                (existing, account)
            } else {
                (account, existing)
            };
            let loser_id = loser.id.clone();
            let winner_id = winner.id.clone();
            merge_account_metadata(&mut winner, &loser);
            for id in &mut selected_ids {
                if id == loser_id.as_str() {
                    id.clone_from(&winner_id);
                }
            }
            deduped.push(winner);
            continue;
        }

        deduped.push(account);
    }

    crate::account_selection::dedupe_selected_ids(&mut selected_ids);
    let changed = deduped.len() != original_len || selected_ids != original_selected;
    config.gemini_managed_accounts = deduped;
    config.selected_gemini_account_ids = selected_ids;
    changed
}

fn prefer_managed_account(
    existing: &ManagedGeminiAccountConfig,
    candidate: &ManagedGeminiAccountConfig,
    selected_ids: &[String],
) -> bool {
    if selected_ids.iter().any(|id| id == existing.id.as_str()) {
        return true;
    }
    if selected_ids.iter().any(|id| id == candidate.id.as_str()) {
        return false;
    }
    let existing_auth = existing.last_authenticated_at.or(Some(existing.updated_at));
    let candidate_auth = candidate
        .last_authenticated_at
        .or(Some(candidate.updated_at));
    existing_auth >= candidate_auth
}

fn merge_account_metadata(
    target: &mut ManagedGeminiAccountConfig,
    source: &ManagedGeminiAccountConfig,
) {
    if target.hd.is_none() {
        target.hd.clone_from(&source.hd);
    }
    if target.last_tier_id.is_none() {
        target.last_tier_id.clone_from(&source.last_tier_id);
    }
    if target.last_cloudaicompanion_project.is_none() {
        target
            .last_cloudaicompanion_project
            .clone_from(&source.last_cloudaicompanion_project);
    }
    if source.created_at < target.created_at {
        target.created_at = source.created_at;
    }
    if source.updated_at > target.updated_at {
        target.updated_at = source.updated_at;
    }
    if source.last_authenticated_at > target.last_authenticated_at {
        target.last_authenticated_at = source.last_authenticated_at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// C44: a sign-in whose new account loses dedupe to an older one for the
    /// same email selects the survivor, never an id that no longer exists.
    #[test]
    fn login_merged_into_an_existing_account_selects_the_survivor() {
        let mut config = Config {
            gemini_managed_accounts: vec![sample("gemini-A", "user@example.com")],
            selected_gemini_account_ids: vec!["gemini-A".to_string()],
            ..Config::default()
        };

        apply_login_account(&mut config, sample("gemini-B", "User@Example.com"));

        let ids: Vec<_> = config
            .gemini_managed_accounts
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids.len(), 1);
        assert_eq!(config.selected_gemini_account_ids, vec![ids[0].to_string()]);
    }

    /// C44: when both duplicates were selected, the merged list names the
    /// survivor once.
    #[test]
    fn dedupe_never_leaves_a_duplicate_selection() {
        let mut config = Config {
            gemini_managed_accounts: vec![
                sample("gemini-A", "user@example.com"),
                sample("gemini-B", "user@example.com"),
            ],
            selected_gemini_account_ids: vec!["gemini-A".to_string(), "gemini-B".to_string()],
            ..Config::default()
        };

        sync_managed_accounts(&mut config);

        assert_eq!(config.selected_gemini_account_ids.len(), 1);
    }

    fn sample(id: &str, email: &str) -> ManagedGeminiAccountConfig {
        let now = Utc::now();
        ManagedGeminiAccountConfig {
            id: id.to_string(),
            label: email.to_string(),
            account_root: PathBuf::from(format!("/tmp/{id}")),
            email: email.to_string(),
            sub: "sub".to_string(),
            hd: None,
            last_tier_id: None,
            last_cloudaicompanion_project: None,
            created_at: now,
            updated_at: now,
            last_authenticated_at: Some(now),
        }
    }

    #[test]
    fn normalizes_email_to_trimmed_lowercase() {
        assert_eq!(normalized_email("  Foo@Example.COM "), "foo@example.com");
    }

    #[test]
    fn finds_existing_account_by_normalized_email() {
        let config = Config {
            gemini_managed_accounts: vec![sample("gemini-1", "User@Example.com")],
            ..Config::default()
        };
        let matched = find_matching_account(&config, "  user@example.com  ");
        assert_eq!(matched.map(|a| a.id.as_str()), Some("gemini-1"));
    }

    #[test]
    fn dedupes_by_normalized_email() {
        let mut config = Config {
            selected_gemini_account_ids: vec!["gemini-b".to_string()],
            gemini_managed_accounts: vec![
                sample("gemini-a", "user@example.com"),
                sample("gemini-b", "USER@example.com"),
            ],
            ..Config::default()
        };
        let changed = dedupe_managed_accounts(&mut config);
        assert!(changed);
        assert_eq!(config.gemini_managed_accounts.len(), 1);
        assert_eq!(config.gemini_managed_accounts[0].id, "gemini-b");
        assert_eq!(config.selected_gemini_account_ids, vec!["gemini-b"]);
    }

    #[test]
    fn apply_login_inserts_and_selects() {
        let mut config = Config::default();
        let account = sample("gemini-1", "user@example.com");
        apply_login_account(&mut config, account);
        assert_eq!(config.gemini_managed_accounts.len(), 1);
        assert_eq!(config.selected_gemini_account_ids, vec!["gemini-1"]);
    }
}
