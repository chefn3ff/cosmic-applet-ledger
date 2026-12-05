// SPDX-License-Identifier: MPL-2.0

mod account;
pub mod api_log;
pub mod buckets;
pub mod code_assist;
mod host_session;
pub mod id_token;
mod login;
pub mod oauth;
pub mod plan_label;

pub(crate) use host_session::system_active_account_id;

use crate::account_storage::{ProviderAccountStorage, ProviderAccountTokens};
use crate::error::{GeminiError, Result};
use crate::model::{ProviderId, ProviderIdentity, UsageHeadline, UsageSnapshot};
use chrono::Utc;
use std::path::PathBuf;
use tracing::warn;

pub use account::{apply_login_account, sync_managed_accounts};
#[cfg(test)]
pub use login::GeminiLoginSuccess;
pub use login::{
    GeminiLoginEvent, GeminiLoginState, GeminiLoginStatus, prepare, prepare_for_reauth,
};

struct FetchEndpoints<'a> {
    load_code_assist: &'a str,
    retrieve_user_quota: &'a str,
    token: &'a str,
    cloud_resource_manager: &'a str,
}

pub async fn fetch(
    client: &reqwest::Client,
    account_id: &str,
    account_dir: PathBuf,
    hd: Option<String>,
) -> Result<UsageSnapshot, GeminiError> {
    fetch_with_usage(
        client,
        account_id,
        account_dir,
        hd,
        FetchEndpoints {
            load_code_assist: code_assist::LOAD_CODE_ASSIST_URL,
            retrieve_user_quota: code_assist::RETRIEVE_USER_QUOTA_URL,
            token: oauth::TOKEN_ENDPOINT,
            cloud_resource_manager: code_assist::CLOUD_RESOURCE_MANAGER_PROJECTS_URL,
        },
        api_log::api_log_path(),
    )
    .await
}

/// The quota fetch plus the API-key charts from the local log. Google has no
/// usage endpoint for API keys; tools that call the Gemini API log each call.
async fn fetch_with_usage(
    client: &reqwest::Client,
    account_id: &str,
    account_dir: PathBuf,
    hd: Option<String>,
    endpoints: FetchEndpoints<'_>,
    log_path: PathBuf,
) -> Result<UsageSnapshot, GeminiError> {
    let email = account_dir.parent().and_then(|root| {
        ProviderAccountStorage::new(root)
            .load_metadata(account_id)
            .ok()
            .map(|metadata| metadata.email)
            .filter(|email| !email.is_empty())
    });
    let storage_root = account_dir.parent().map(PathBuf::from);
    let quota = fetch_at(client, account_id, account_dir, hd, endpoints).await;
    // A file read, so it runs on a blocking thread, never the async worker.
    let usage = tokio::task::spawn_blocking(move || api_log::read_api_usage_from(&log_path))
        .await
        .unwrap_or_default();
    let merged = api_log::merge(quota, usage, email, Utc::now());
    if let (Ok(snapshot), Some(root)) = (&merged, storage_root) {
        let _ = ProviderAccountStorage::new(&root).save_snapshot(account_id, snapshot);
    }
    merged
}

async fn fetch_at(
    client: &reqwest::Client,
    account_id: &str,
    account_dir: PathBuf,
    hd: Option<String>,
    endpoints: FetchEndpoints<'_>,
) -> Result<UsageSnapshot, GeminiError> {
    let FetchEndpoints {
        load_code_assist: load_code_assist_endpoint,
        retrieve_user_quota: retrieve_user_quota_endpoint,
        token: token_endpoint,
        cloud_resource_manager: cloud_resource_manager_endpoint,
    } = endpoints;
    let root = account_dir
        .parent()
        .ok_or_else(|| GeminiError::AccountStorage("invalid account dir path".to_string()))?;
    let storage = ProviderAccountStorage::new(root);

    let now = Utc::now();
    let mut tokens = storage
        .load_tokens(account_id)
        .map_err(|e| GeminiError::AccountStorage(e.to_string()))?;

    if oauth::needs_refresh(tokens.expires_at, now) {
        let refreshed =
            oauth::refresh_access_token_at(client, token_endpoint, &tokens.refresh_token, now)
                .await?;
        tokens = refreshed_tokens(&refreshed);
        // A failed save is logged and the tokens are held by the storage until a
        // later save works, so a rotated refresh token is never lost.
        let _ = storage.save_tokens(account_id, &tokens);
    }

    let mut refreshed_once = false;
    let load = match code_assist::load_code_assist_typed(
        client,
        load_code_assist_endpoint,
        code_assist::IDE_TYPE_UNSPECIFIED,
        &tokens.access_token,
        None,
    )
    .await
    {
        Ok(load) => load,
        Err(GeminiError::Unauthorized) => {
            tokens =
                reactive_refresh(client, token_endpoint, &storage, account_id, &tokens).await?;
            refreshed_once = true;
            code_assist::load_code_assist_typed(
                client,
                load_code_assist_endpoint,
                code_assist::IDE_TYPE_UNSPECIFIED,
                &tokens.access_token,
                None,
            )
            .await
            .map_err(|e| match e {
                GeminiError::Unauthorized => GeminiError::Unauthorized,
                other => other,
            })?
        }
        Err(other) => return Err(other),
    };

    let project_id = match load.cloudaicompanion_project.clone() {
        Some(value) => value,
        None => {
            match code_assist::fetch_gen_lang_client_project(
                client,
                cloud_resource_manager_endpoint,
                &tokens.access_token,
            )
            .await?
            {
                Some(found) => found,
                None => return Err(GeminiError::NoCloudaicompanionProject),
            }
        }
    };
    let tier_id = load.tier_id.clone().unwrap_or_default();

    let quota = match code_assist::retrieve_user_quota_typed(
        client,
        retrieve_user_quota_endpoint,
        &tokens.access_token,
        &project_id,
    )
    .await
    {
        Ok(quota) => quota,
        Err(GeminiError::Unauthorized) if !refreshed_once => {
            tokens =
                reactive_refresh(client, token_endpoint, &storage, account_id, &tokens).await?;
            code_assist::retrieve_user_quota_typed(
                client,
                retrieve_user_quota_endpoint,
                &tokens.access_token,
                &project_id,
            )
            .await?
        }
        Err(other) => return Err(other),
    };

    let now = Utc::now();
    let family_windows = buckets::classify_buckets(&quota, &tier_id, now);
    if family_windows.is_empty() {
        return Err(GeminiError::NoUsageData);
    }
    let windows: Vec<_> = family_windows
        .iter()
        .map(buckets::FamilyUsageWindow::to_usage_window)
        .collect();

    let metadata = storage
        .load_metadata(account_id)
        .map_err(|e| GeminiError::AccountStorage(e.to_string()))?;
    let email = Some(metadata.email.clone()).filter(|email| !email.is_empty());
    let plan =
        plan_label::plan_label(&tier_id, hd.as_deref().is_some_and(|s| !s.is_empty())).to_string();

    let mut updated_metadata = metadata.clone();
    updated_metadata.gemini_last_tier_id = load.tier_id.clone();
    updated_metadata.gemini_last_cloudaicompanion_project = Some(project_id.clone());
    updated_metadata.updated_at = now;
    if let Err(error) = storage.save_metadata(account_id, &updated_metadata) {
        warn!(account_id, error = %error, "gemini metadata save failed");
    }

    let snapshot = UsageSnapshot {
        provider: ProviderId::Gemini,
        source: "OAuth".to_string(),
        updated_at: now,
        headline: UsageHeadline::first_available(&windows),
        windows,
        provider_cost: None,
        extra_usage: None,
        identity: ProviderIdentity {
            email,
            plan: Some(plan),
            ..Default::default()
        },
        tokens_by_day: Vec::new(),
        tokens_by_model: Vec::new(),
        credits_by_key: Vec::new(),
    };
    let _ = storage.save_snapshot(account_id, &snapshot);
    Ok(snapshot)
}

async fn reactive_refresh(
    client: &reqwest::Client,
    token_endpoint: &str,
    storage: &ProviderAccountStorage,
    account_id: &str,
    previous: &ProviderAccountTokens,
) -> Result<ProviderAccountTokens, GeminiError> {
    let refreshed =
        oauth::refresh_access_token_at(client, token_endpoint, &previous.refresh_token, Utc::now())
            .await?;
    let new_tokens = refreshed_tokens(&refreshed);
    // A failed save is logged and the tokens are held by the storage until a
    // later save works, so a rotated refresh token is never lost.
    let _ = storage.save_tokens(account_id, &new_tokens);
    Ok(new_tokens)
}

fn refreshed_tokens(response: &oauth::GeminiRefreshedTokens) -> ProviderAccountTokens {
    ProviderAccountTokens {
        access_token: response.access_token.clone(),
        refresh_token: response.refresh_token.clone(),
        expires_at: response.expires_at,
        scope: response.scope.clone(),
        token_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_storage::{
        NewProviderAccount, ProviderAccountStorage, ProviderAccountTokens,
    };
    use crate::config::ManagedGeminiAccountConfig;
    use crate::providers::interface::ProviderAccountHandle;
    use chrono::{Duration, Utc};
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct MockResponse {
        method: &'static str,
        path: &'static str,
        status: u16,
        body: String,
    }

    async fn server(
        responses: Vec<MockResponse>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for response in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 8192];
                let bytes = stream.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..bytes]).to_string();
                assert!(request.starts_with(&format!(
                    "{} {} HTTP/1.1\r\n",
                    response.method, response.path
                )));
                let status_text = if response.status == 200 { "OK" } else { "ERR" };
                let raw = format!(
                    "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    response.status,
                    status_text,
                    response.body.len(),
                    response.body
                );
                stream.write_all(raw.as_bytes()).await.unwrap();
                requests.push(request);
            }
            requests
        });
        (format!("http://{addr}"), handle)
    }

    fn quota_body() -> String {
        let future = Utc::now() + Duration::hours(6);
        format!(
            r#"{{"buckets":[
                {{"modelId":"gemini-2.5-flash","remainingFraction":0.6,"resetTime":"{}","tokenType":"REQUESTS"}},
                {{"modelId":"gemini-2.5-flash-lite","remainingFraction":0.9,"resetTime":"{}","tokenType":"REQUESTS"}}
            ]}}"#,
            future.to_rfc3339(),
            future.to_rfc3339()
        )
    }

    fn load_body(tier: &str, project: &str) -> String {
        format!(r#"{{"currentTier":{{"id":"{tier}"}},"cloudaicompanionProject":"{project}"}}"#)
    }

    fn create_account(
        storage: &ProviderAccountStorage,
        expires_at: chrono::DateTime<Utc>,
    ) -> (String, PathBuf) {
        let stored = storage
            .create_account(NewProviderAccount {
                provider: ProviderId::Gemini,
                email: "user@example.com".to_string(),
                provider_account_id: Some("sub-1".to_string()),
                organization_id: None,
                organization_name: None,
                tokens: ProviderAccountTokens {
                    access_token: "old-access".to_string(),
                    refresh_token: "old-refresh".to_string(),
                    expires_at,
                    scope: vec!["openid".to_string()],
                    token_id: None,
                },
                snapshot: None,
            })
            .unwrap();
        (stored.account_ref.account_id, stored.account_dir)
    }

    #[tokio::test]
    async fn fetch_chains_load_and_quota_and_classifies_free_tier() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: load_body("free-tier", "proj-1"),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 200,
                body: quota_body(),
            },
        ])
        .await;

        let snapshot = fetch_at(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            FetchEndpoints {
                load_code_assist: &format!("{base_url}/load"),
                retrieve_user_quota: &format!("{base_url}/quota"),
                token: &format!("{base_url}/token"),
                cloud_resource_manager: &format!("{base_url}/projects"),
            },
        )
        .await
        .unwrap();

        assert_eq!(snapshot.provider, ProviderId::Gemini);
        let labels: Vec<_> = snapshot.windows.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, vec!["Flash", "Lite"]);
        assert_eq!(snapshot.identity.email.as_deref(), Some("user@example.com"));
        assert_eq!(snapshot.identity.plan.as_deref(), Some("Free"));
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].contains("\"project\":\"proj-1\""));
        let meta = storage.load_metadata(&account_id).unwrap();
        assert_eq!(meta.gemini_last_tier_id.as_deref(), Some("free-tier"));
        assert_eq!(
            meta.gemini_last_cloudaicompanion_project.as_deref(),
            Some("proj-1")
        );
    }

    #[tokio::test]
    async fn fetch_reactively_refreshes_on_401_then_retries() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 401,
                body: "{}".to_string(),
            },
            MockResponse {
                method: "POST",
                path: "/token",
                status: 200,
                body: r#"{"access_token":"fresh","expires_in":3600,"scope":"openid"}"#.to_string(),
            },
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: load_body("standard-tier", "proj-paid"),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 200,
                body: quota_body(),
            },
        ])
        .await;

        let snapshot = fetch_at(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            Some("example.com".to_string()),
            FetchEndpoints {
                load_code_assist: &format!("{base_url}/load"),
                retrieve_user_quota: &format!("{base_url}/quota"),
                token: &format!("{base_url}/token"),
                cloud_resource_manager: &format!("{base_url}/projects"),
            },
        )
        .await
        .unwrap();
        assert_eq!(snapshot.identity.plan.as_deref(), Some("Workspace"));
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 4);
        let tokens = storage.load_tokens(&account_id).unwrap();
        assert_eq!(tokens.access_token, "fresh");
    }

    #[tokio::test]
    async fn fetch_falls_back_to_cloudresourcemanager_when_project_missing() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: r#"{"currentTier":{"id":"free-tier"}}"#.to_string(),
            },
            MockResponse {
                method: "GET",
                path: "/projects",
                status: 200,
                body: r#"{"projects":[
                    {"projectId":"unrelated","lifecycleState":"ACTIVE"},
                    {"projectId":"gen-lang-client-0001234567","lifecycleState":"ACTIVE"}
                ]}"#
                .to_string(),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 200,
                body: quota_body(),
            },
        ])
        .await;

        let snapshot = fetch_at(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            FetchEndpoints {
                load_code_assist: &format!("{base_url}/load"),
                retrieve_user_quota: &format!("{base_url}/quota"),
                token: &format!("{base_url}/token"),
                cloud_resource_manager: &format!("{base_url}/projects"),
            },
        )
        .await
        .unwrap();
        assert_eq!(snapshot.provider, ProviderId::Gemini);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests[2].contains("\"project\":\"gen-lang-client-0001234567\""));
        let meta = storage.load_metadata(&account_id).unwrap();
        assert_eq!(
            meta.gemini_last_cloudaicompanion_project.as_deref(),
            Some("gen-lang-client-0001234567")
        );
    }

    #[tokio::test]
    async fn fetch_returns_actionable_error_when_neither_path_has_project() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: r#"{"currentTier":{"id":"free-tier"}}"#.to_string(),
            },
            MockResponse {
                method: "GET",
                path: "/projects",
                status: 200,
                body: r#"{"projects":[]}"#.to_string(),
            },
        ])
        .await;

        let error = fetch_at(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            FetchEndpoints {
                load_code_assist: &format!("{base_url}/load"),
                retrieve_user_quota: &format!("{base_url}/quota"),
                token: &format!("{base_url}/token"),
                cloud_resource_manager: &format!("{base_url}/projects"),
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(error, GeminiError::NoCloudaicompanionProject));
        assert!(error.to_string().contains("gemini"));
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn quota_403_with_api_log_shows_api_charts() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let log = temp.path().join(api_log::API_LOG_FILE);
        let now = chrono::Local::now().to_rfc3339();
        std::fs::write(
            &log,
            format!("{{\"ts\":\"{now}\",\"model\":\"gemini-4-neon\",\"total\":42}}\n"),
        )
        .unwrap();
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: load_body("free-tier", "proj-1"),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 403,
                body: r#"{"error":{"code":403}}"#.to_string(),
            },
        ])
        .await;

        let before = std::fs::read(&log).unwrap();
        let snapshot = fetch_with_usage(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            endpoints_at(&base_url),
            log.clone(),
        )
        .await
        .unwrap();

        assert!(snapshot.windows.is_empty());
        assert_eq!(snapshot.source, api_log::SOURCE);
        let today = snapshot.tokens_by_day.iter().find(|d| d.is_today).unwrap();
        assert_eq!(today.token_count, 42);
        assert_eq!(snapshot.tokens_by_model[0].model_name, "Gemini 4 Neon");
        assert_eq!(snapshot.identity.email.as_deref(), Some("user@example.com"));
        assert_eq!(std::fs::read(&log).unwrap(), before);
        handle.await.unwrap();
    }

    fn endpoints_at(base_url: &str) -> FetchEndpoints<'static> {
        let leak = |path: &str| -> &'static str {
            Box::leak(format!("{base_url}{path}").into_boxed_str())
        };
        FetchEndpoints {
            load_code_assist: leak("/load"),
            retrieve_user_quota: leak("/quota"),
            token: leak("/token"),
            cloud_resource_manager: leak("/projects"),
        }
    }

    fn today_line(model: &str, total: u64) -> String {
        let now = chrono::Local::now().to_rfc3339();
        format!("{{\"ts\":\"{now}\",\"model\":\"{model}\",\"total\":{total}}}\n")
    }

    #[tokio::test]
    async fn quota_503_with_api_log_stays_an_error_and_keeps_the_saved_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let prior = UsageSnapshot {
            provider: ProviderId::Gemini,
            source: "OAuth".to_string(),
            updated_at: Utc::now(),
            headline: UsageHeadline::first_available(&[]),
            windows: Vec::new(),
            provider_cost: None,
            extra_usage: None,
            identity: ProviderIdentity::default(),
            tokens_by_day: Vec::new(),
            tokens_by_model: Vec::new(),
            credits_by_key: Vec::new(),
        };
        storage.save_snapshot(&account_id, &prior).unwrap();
        let log = temp.path().join(api_log::API_LOG_FILE);
        std::fs::write(&log, today_line("gemini-4-neon", 42)).unwrap();
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: load_body("free-tier", "proj-1"),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 503,
                body: r#"{"error":{"code":503}}"#.to_string(),
            },
        ])
        .await;

        let error = fetch_with_usage(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            endpoints_at(&base_url),
            log,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, GeminiError::QuotaHttp { status: 503 }));
        assert_eq!(storage.load_snapshot(&account_id).unwrap(), Some(prior));
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn production_log_path_is_read_and_never_written() {
        let _env = crate::test_support::test_env();
        let log = api_log::api_log_path();
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, today_line("models/gemini-4-neon", 7)).unwrap();
        let before = std::fs::read(&log).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let storage = ProviderAccountStorage::new(temp.path());
        let (account_id, account_dir) = create_account(&storage, Utc::now() + Duration::hours(1));
        let (base_url, handle) = server(vec![
            MockResponse {
                method: "POST",
                path: "/load",
                status: 200,
                body: load_body("free-tier", "proj-1"),
            },
            MockResponse {
                method: "POST",
                path: "/quota",
                status: 403,
                body: r#"{"error":{"code":403}}"#.to_string(),
            },
        ])
        .await;

        let snapshot = fetch_with_usage(
            &reqwest::Client::new(),
            &account_id,
            account_dir,
            None,
            endpoints_at(&base_url),
            api_log::api_log_path(),
        )
        .await
        .unwrap();

        assert_eq!(snapshot.tokens_by_model[0].model_name, "Gemini 4 Neon");
        assert_eq!(std::fs::read(&log).unwrap(), before);
        handle.await.unwrap();
    }

    fn sample_managed_config() -> ManagedGeminiAccountConfig {
        let now = Utc::now();
        ManagedGeminiAccountConfig {
            id: "gemini-test".to_string(),
            label: "user@example.com".to_string(),
            account_root: PathBuf::from("/tmp/yapcap/gemini-test"),
            email: "user@example.com".to_string(),
            sub: "1234567890".to_string(),
            hd: None,
            last_tier_id: None,
            last_cloudaicompanion_project: None,
            created_at: now,
            updated_at: now,
            last_authenticated_at: None,
        }
    }

    #[test]
    fn handle_round_trips_through_provider_account_handle() {
        let managed = sample_managed_config();
        let handle = ProviderAccountHandle::Gemini(managed.clone());
        match handle {
            ProviderAccountHandle::Gemini(round_tripped) => {
                assert_eq!(round_tripped, managed);
            }
            _ => panic!("expected Gemini variant"),
        }
    }
}
