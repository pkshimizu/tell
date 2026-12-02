//! 登録したアカウントの PAT の更新（Electron 版の `SettingsService.updateGitHubAccountToken`）。
//!
//! 1. 別スレッドで、新しい PAT の持ち主と有効期限を GitHub の API で確かめる（[`verify_token`]）
//! 2. 画面のスレッドで、登録したアカウントと同じ持ち主かを確かめ、PAT を資格情報の保存場所に置き、
//!    設定の有効期限を変えて保存する（[`save_token`]）。オーナーとリポジトリはそのまま残す
//!
//! PR の一覧のトークンの更新のダイアログ（#218）から使う。設定の画面（#220）の Update Token でも使える。

use std::fmt;

use tell_core::github::GitHubError;
use tell_core::settings::SettingsError;

use crate::app_settings::AppSettings;
use crate::credentials::{CredentialError, CredentialStore, GITHUB_SERVICE, Secret};
use crate::github_client::GitHubClient;

/// GitHub の API で確かめた、PAT の持ち主と有効期限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedToken {
    pub login: String,
    /// 有効期限（ISO 8601）。期限の無い PAT や、取れなかったときは `None`
    pub expired_at: Option<String>,
}

/// PAT の持ち主と有効期限を確かめる。
pub async fn verify_token(
    client: &GitHubClient,
    token: &Secret,
) -> Result<VerifiedToken, GitHubError> {
    let account = client.get_account(token).await?;
    let expired_at = client.get_token_expiration(token).await;
    Ok(VerifiedToken {
        login: account.login,
        expired_at,
    })
}

/// PAT を保存できなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenUpdateError {
    /// アカウントが無い、または別のアカウントの PAT
    Settings(SettingsError),
    /// 資格情報の保存場所に置けなかった
    Credential(CredentialError),
}

impl fmt::Display for TokenUpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settings(error) => error.fmt(f),
            Self::Credential(error) => error.fmt(f),
        }
    }
}

/// 確かめた PAT を保存する。成功したらアカウントの login を返す。
///
/// 別のアカウントの PAT なら、PAT も設定も変えない。PAT を置けなければ、設定も変えない。
pub fn save_token(
    settings: &AppSettings,
    credentials: &dyn CredentialStore,
    account_id: &str,
    token: &Secret,
    verified: &VerifiedToken,
) -> Result<String, TokenUpdateError> {
    // 先に、変えずに確かめる（別のアカウントの PAT を置かないため）
    settings
        .get()
        .github
        .update_account_token(account_id, &verified.login, verified.expired_at.clone())
        .map_err(TokenUpdateError::Settings)?;
    credentials
        .set(GITHUB_SERVICE, account_id, token)
        .map_err(TokenUpdateError::Credential)?;
    settings
        .update(|settings| {
            settings
                .github
                .update_account_token(account_id, &verified.login, verified.expired_at.clone())
                .map(|account| account.login.clone())
        })
        .map_err(TokenUpdateError::Settings)
}

#[cfg(test)]
mod tests {
    use tell_core::settings::{NewAccount, Settings};

    use super::*;
    use crate::credentials::MemoryStore;

    fn settings() -> std::rc::Rc<AppSettings> {
        let mut settings = Settings::default();
        settings
            .github
            .add_account(
                "id-alice",
                NewAccount {
                    login: "alice".into(),
                    name: None,
                    html_url: "https://github.com/alice".into(),
                    avatar_url: None,
                    expired_at: Some("2026-01-01T00:00:00.000Z".into()),
                },
            )
            .unwrap();
        AppSettings::new(settings, None)
    }

    fn verified(login: &str) -> VerifiedToken {
        VerifiedToken {
            login: login.into(),
            expired_at: Some("2027-01-01T00:00:00.000Z".into()),
        }
    }

    fn expired_at(settings: &AppSettings) -> Option<String> {
        settings.get().github.accounts[0].expired_at.clone()
    }

    #[test]
    fn saves_the_token_and_the_expiration() {
        let settings = settings();
        let credentials = MemoryStore::default();
        let token = Secret::new("ghp_new");
        assert_eq!(
            save_token(
                &settings,
                &credentials,
                "id-alice",
                &token,
                &verified("alice")
            ),
            Ok("alice".to_owned())
        );
        assert_eq!(
            credentials.get(GITHUB_SERVICE, "id-alice").unwrap(),
            Some(token)
        );
        assert_eq!(
            expired_at(&settings).as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
    }

    #[test]
    fn refuses_a_token_of_another_account() {
        let settings = settings();
        let credentials = MemoryStore::default();
        let error = save_token(
            &settings,
            &credentials,
            "id-alice",
            &Secret::new("ghp_bob"),
            &verified("bob"),
        )
        .unwrap_err();
        assert_eq!(
            error,
            TokenUpdateError::Settings(SettingsError::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            })
        );
        assert!(credentials.keys().is_empty());
        assert_eq!(
            expired_at(&settings).as_deref(),
            Some("2026-01-01T00:00:00.000Z")
        );
    }

    #[test]
    fn refuses_an_unknown_account() {
        let settings = settings();
        let credentials = MemoryStore::default();
        let error = save_token(
            &settings,
            &credentials,
            "missing",
            &Secret::new("ghp_x"),
            &verified("alice"),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            TokenUpdateError::Settings(SettingsError::AccountNotFound { .. })
        ));
        assert!(credentials.keys().is_empty());
    }

    #[test]
    fn keeps_the_settings_when_the_token_cannot_be_stored() {
        let settings = settings();
        let credentials = MemoryStore::failing_on("id-alice");
        let error = save_token(
            &settings,
            &credentials,
            "id-alice",
            &Secret::new("ghp_new"),
            &verified("alice"),
        )
        .unwrap_err();
        assert!(matches!(error, TokenUpdateError::Credential(_)));
        assert_eq!(
            expired_at(&settings).as_deref(),
            Some("2026-01-01T00:00:00.000Z")
        );
    }
}
