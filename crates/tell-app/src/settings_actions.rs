//! 設定の画面の操作（アカウントの登録・PAT の更新・削除、リポジトリの追加・削除）。
//!
//! GitHub の API で確かめた結果を受け取り、共有の設定（[`SharedSettings`]）と資格情報の保存場所を
//! 書き換える。画面と通信には依存しないので、ここでテストする。PAT は `settings.json` に入れず、
//! アカウントの ID をキーにして資格情報の保存場所に置く。

use tell_core::github;
use tell_core::settings::{NewAccount, OwnerInfo, Repository};
use tell_core::settings_screen::SettingsNotice;

use crate::credentials::{CredentialError, CredentialStore, GITHUB_SERVICE, Secret};
use crate::shared_settings::SharedSettings;

fn credential_failed(error: &CredentialError) -> SettingsNotice {
    tracing::error!("{error}");
    SettingsNotice::CredentialFailed {
        detail: error.detail.clone(),
    }
}

/// アカウントを登録する。`id` は新しく作った UUID、`account` と `expired_at` は PAT で GitHub の API
/// から取った値。
///
/// 同じ login のアカウントがあれば登録しない。PAT を置けなければ登録しない。
pub fn register_account(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    id: &str,
    token: &Secret,
    account: github::Account,
    expired_at: Option<String>,
) -> Result<SettingsNotice, SettingsNotice> {
    if shared.read(|settings| {
        settings
            .github
            .find_account_by_login(&account.login)
            .is_some()
    }) {
        return Err(SettingsNotice::AccountAlreadyRegistered {
            login: account.login,
        });
    }
    credentials
        .set(GITHUB_SERVICE, id, token)
        .map_err(|error| credential_failed(&error))?;
    let added = shared.try_update(|settings| {
        settings
            .github
            .add_account(
                id,
                NewAccount {
                    login: account.login,
                    name: account.name,
                    html_url: account.html_url,
                    avatar_url: Some(account.avatar_url).filter(|url| !url.is_empty()),
                    expired_at,
                },
            )
            .cloned()
    });
    match added {
        Ok(account) => Ok(SettingsNotice::AccountRegistered {
            login: account.login,
            name: account.name,
        }),
        Err(error) => {
            // 置いた PAT を残さない
            if let Err(error) = credentials.delete(GITHUB_SERVICE, id) {
                tracing::error!("{error}");
            }
            Err(error.into())
        }
    }
}

/// アカウントの PAT を替える。`token_login` と `expired_at` は、新しい PAT で GitHub の API から
/// 取った値。別のアカウントの PAT なら替えない（PAT も置かない）。
pub fn update_token(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    account_id: &str,
    token: &Secret,
    token_login: &str,
    expired_at: Option<String>,
) -> Result<SettingsNotice, SettingsNotice> {
    // 先に確かめる（PAT を置いてから断ると、別のアカウントの PAT が残る）
    shared.read(|settings| {
        let mut github = settings.github.clone();
        github
            .update_account_token(account_id, token_login, None)
            .map(|_| ())
    })?;
    credentials
        .set(GITHUB_SERVICE, account_id, token)
        .map_err(|error| credential_failed(&error))?;
    let account = shared.try_update(|settings| {
        settings
            .github
            .update_account_token(account_id, token_login, expired_at)
            .cloned()
    })?;
    Ok(SettingsNotice::TokenUpdated {
        login: account.login,
    })
}

/// アカウントを、登録したリポジトリと PAT ごと消す。
pub fn delete_account(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    account_id: &str,
) -> Result<SettingsNotice, SettingsNotice> {
    let account = shared.try_update(|settings| settings.github.delete_account(account_id))?;
    // PAT を消せなくても、アカウントは消えている（ログに残す）
    if let Err(error) = credentials.delete(GITHUB_SERVICE, account_id) {
        tracing::error!("{error}");
    }
    Ok(SettingsNotice::AccountDeleted {
        login: account.login,
    })
}

/// 監視するリポジトリを足す。
pub fn add_repository(
    shared: &SharedSettings,
    account_id: &str,
    owner: OwnerInfo,
    repository: Repository,
) -> Result<(), SettingsNotice> {
    shared
        .try_update(|settings| {
            settings
                .github
                .add_repository(account_id, owner, repository)
                .map(|_| ())
        })
        .map_err(Into::into)
}

/// 監視するリポジトリを外す。
pub fn remove_repository(
    shared: &SharedSettings,
    account_id: &str,
    owner_login: &str,
    repository_name: &str,
) -> Result<(), SettingsNotice> {
    shared
        .try_update(|settings| {
            settings
                .github
                .remove_repository(account_id, owner_login, repository_name)
        })
        .map_err(Into::into)
}

/// アカウントの PAT を読む。無ければ認証エラーとして扱う（Electron 版の設定を取り込んだときに PAT が
/// 無かったアカウントなど）。
pub fn token_of(
    credentials: &dyn CredentialStore,
    account_id: &str,
) -> Result<Secret, SettingsNotice> {
    match credentials.get(GITHUB_SERVICE, account_id) {
        Ok(Some(token)) => Ok(token),
        Ok(None) => Err(SettingsNotice::GitHub(github::GitHubError::Unauthorized)),
        Err(error) => Err(credential_failed(&error)),
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use tell_core::settings::Settings;

    use super::*;
    use crate::credentials::MemoryStore;
    use crate::settings_store::SettingsStore;

    fn api_account(login: &str) -> github::Account {
        github::Account {
            login: login.into(),
            name: Some(format!("{login} name")),
            html_url: format!("https://github.com/{login}"),
            avatar_url: format!("https://avatars.example/{login}"),
        }
    }

    fn token(value: &str) -> Secret {
        Secret::new(value)
    }

    fn stored(credentials: &MemoryStore, id: &str) -> Option<String> {
        credentials
            .get(GITHUB_SERVICE, id)
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    fn shared_in(dir: &std::path::Path) -> Rc<SharedSettings> {
        SharedSettings::new(Settings::default(), Some(SettingsStore::new(dir)))
    }

    fn saved(dir: &std::path::Path) -> Settings {
        SettingsStore::new(dir).load().0
    }

    fn with_alice(dir: &std::path::Path, credentials: &MemoryStore) -> Rc<SharedSettings> {
        let shared = shared_in(dir);
        register_account(
            &shared,
            credentials,
            "id-alice",
            &token("ghp_alice"),
            api_account("alice"),
            Some("2027-01-01T00:00:00.000Z".into()),
        )
        .unwrap();
        shared
    }

    fn org() -> OwnerInfo {
        OwnerInfo {
            login: "org".into(),
            html_url: "https://github.com/org".into(),
            avatar_url: None,
        }
    }

    fn app() -> Repository {
        Repository {
            name: "app".into(),
            html_url: "https://github.com/org/app".into(),
        }
    }

    #[test]
    fn registers_an_account_and_keeps_the_token_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = shared_in(dir.path());
        let notice = register_account(
            &shared,
            &credentials,
            "id-alice",
            &token("ghp_alice"),
            api_account("alice"),
            None,
        )
        .unwrap();
        assert_eq!(
            notice,
            SettingsNotice::AccountRegistered {
                login: "alice".into(),
                name: Some("alice name".into())
            }
        );
        assert_eq!(
            stored(&credentials, "id-alice").as_deref(),
            Some("ghp_alice")
        );

        // 次の起動でも残る
        let saved = saved(dir.path());
        let account = saved.github.find_account("id-alice").unwrap();
        assert_eq!(account.login, "alice");
        assert_eq!(
            account.avatar_url.as_deref(),
            Some("https://avatars.example/alice")
        );
        let json = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!json.contains("ghp_alice"), "{json}");
    }

    #[test]
    fn rejects_the_same_login() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = with_alice(dir.path(), &credentials);
        let error = register_account(
            &shared,
            &credentials,
            "id-2",
            &token("ghp_other"),
            api_account("alice"),
            None,
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::AccountAlreadyRegistered {
                login: "alice".into()
            }
        );
        assert_eq!(saved(dir.path()).github.accounts.len(), 1);
        // 新しい PAT は置かず、今の PAT も替えない
        assert_eq!(stored(&credentials, "id-2"), None);
        assert_eq!(
            stored(&credentials, "id-alice").as_deref(),
            Some("ghp_alice")
        );
    }

    #[test]
    fn does_not_register_when_the_token_cannot_be_stored() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::failing_on("id-alice");
        let shared = shared_in(dir.path());
        let error = register_account(
            &shared,
            &credentials,
            "id-alice",
            &token("ghp_alice"),
            api_account("alice"),
            None,
        )
        .unwrap_err();
        assert!(
            matches!(error, SettingsNotice::CredentialFailed { .. }),
            "{error:?}"
        );
        assert!(shared.get().github.accounts.is_empty());
    }

    #[test]
    fn updates_the_token_of_the_same_account() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = with_alice(dir.path(), &credentials);
        add_repository(&shared, "id-alice", org(), app()).unwrap();
        let notice = update_token(
            &shared,
            &credentials,
            "id-alice",
            &token("ghp_new"),
            "alice",
            None,
        )
        .unwrap();
        assert_eq!(
            notice,
            SettingsNotice::TokenUpdated {
                login: "alice".into()
            }
        );
        assert_eq!(stored(&credentials, "id-alice").as_deref(), Some("ghp_new"));
        let saved = saved(dir.path());
        let account = saved.github.find_account("id-alice").unwrap();
        assert_eq!(account.expired_at, None);
        // 登録したリポジトリは残る
        assert_eq!(saved.github.all_repositories().len(), 1);
    }

    #[test]
    fn rejects_a_token_of_another_account() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = with_alice(dir.path(), &credentials);
        let error = update_token(
            &shared,
            &credentials,
            "id-alice",
            &token("ghp_bob"),
            "bob",
            None,
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            }
        );
        // PAT も有効期限も替えない
        assert_eq!(
            stored(&credentials, "id-alice").as_deref(),
            Some("ghp_alice")
        );
        assert_eq!(
            saved(dir.path()).github.accounts[0].expired_at.as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
    }

    #[test]
    fn rejects_a_token_update_for_a_deleted_account() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = shared_in(dir.path());
        let error = update_token(
            &shared,
            &credentials,
            "missing",
            &token("ghp"),
            "alice",
            None,
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::AccountNotFound {
                id: "missing".into()
            }
        );
        assert_eq!(stored(&credentials, "missing"), None);
    }

    #[test]
    fn deletes_an_account_with_its_token_and_repositories() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = with_alice(dir.path(), &credentials);
        add_repository(&shared, "id-alice", org(), app()).unwrap();
        let notice = delete_account(&shared, &credentials, "id-alice").unwrap();
        assert_eq!(
            notice,
            SettingsNotice::AccountDeleted {
                login: "alice".into()
            }
        );
        assert_eq!(stored(&credentials, "id-alice"), None);
        assert!(saved(dir.path()).github.accounts.is_empty());
        assert_eq!(
            delete_account(&shared, &credentials, "id-alice"),
            Err(SettingsNotice::AccountNotFound {
                id: "id-alice".into()
            })
        );
    }

    #[test]
    fn adds_and_removes_repositories() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = with_alice(dir.path(), &credentials);
        add_repository(&shared, "id-alice", org(), app()).unwrap();
        assert_eq!(
            saved(dir.path())
                .github
                .repositories("id-alice", "org")
                .unwrap(),
            [app()]
        );
        remove_repository(&shared, "id-alice", "org", "app").unwrap();
        assert!(
            saved(dir.path())
                .github
                .repositories("id-alice", "org")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            add_repository(&shared, "missing", org(), app()),
            Err(SettingsNotice::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn missing_token_is_an_authentication_error() {
        let credentials = MemoryStore::default();
        assert_eq!(
            token_of(&credentials, "id-alice"),
            Err(SettingsNotice::GitHub(github::GitHubError::Unauthorized))
        );
        credentials
            .set(GITHUB_SERVICE, "id-alice", &token("ghp"))
            .unwrap();
        assert_eq!(token_of(&credentials, "id-alice").unwrap().expose(), "ghp");
    }
}
