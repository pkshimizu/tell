//! 設定の画面の操作（アカウントの登録・PAT の更新・削除、リポジトリの追加・削除）。
//!
//! GitHub の API で確かめた結果を受け取り、共有の設定（[`SharedSettings`]）と資格情報の保存場所を
//! 書き換える。画面と通信には依存しないので、ここでテストする。PAT は `settings.json` に入れず、
//! アカウントの ID をキーにして資格情報の保存場所に置く。

use tell_core::github;
use tell_core::settings::{NewAccount, OwnerInfo, Repository};
use tell_core::settings_screen::SettingsNotice;

use crate::credentials::{CredentialError, CredentialStore, GITHUB_SERVICE, Secret};
use crate::shared_settings::{SaveOutcome, SharedSettings};

/// 資格情報の保存場所を使えなかったことを、ログに残して知らせにする。
pub fn credential_failed(error: &CredentialError) -> SettingsNotice {
    tracing::error!("{error}");
    SettingsNotice::CredentialFailed {
        detail: error.detail.clone(),
    }
}

/// 保存の結果を確かめる。次の起動で残らない（保存しなかった・失敗した）ならエラーの知らせにする。
pub fn check_saved(save: &SaveOutcome) -> Result<(), SettingsNotice> {
    match save {
        SaveOutcome::Unchanged | SaveOutcome::Saved => Ok(()),
        SaveOutcome::Skipped => Err(SettingsNotice::SettingsNotSaved {
            detail: String::new(),
        }),
        SaveOutcome::Failed(detail) => Err(SettingsNotice::SettingsNotSaved {
            detail: detail.clone(),
        }),
    }
}

/// アカウントを登録する。`id` は新しく作った UUID、`account` と `expired_at` は PAT で GitHub の API
/// から取った値。
///
/// 同じ login のアカウントがあれば登録しない。PAT を置けなければ登録しない。設定を保存できなければ
/// （次の起動で消えるので）登録を取り消し、置いた PAT も消す。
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
    let result =
        added
            .map_err(SettingsNotice::from)
            .and_then(|added| match check_saved(&added.save) {
                Ok(()) => Ok(added.value),
                Err(notice) => {
                    // 次の起動で消えるアカウントを、今も残さない（取り消しも保存できないことがあるが、
                    // そのときも前の状態のファイルが残っている）
                    let _ = shared.try_update(|settings| settings.github.delete_account(id));
                    Err(notice)
                }
            });
    match result {
        Ok(account) => Ok(SettingsNotice::AccountRegistered {
            login: account.login,
            name: account.name,
        }),
        Err(notice) => {
            // 置いた PAT を残さない
            if let Err(error) = credentials.delete(GITHUB_SERVICE, id) {
                tracing::error!("{error}");
            }
            Err(notice)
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
    let updated = shared.try_update(|settings| {
        settings
            .github
            .update_account_token(account_id, token_login, expired_at)
            .cloned()
    })?;
    // 保存できなくても、置いた PAT は同じアカウントのものなので残してよい（有効期限だけが古いまま）
    check_saved(&updated.save)?;
    Ok(SettingsNotice::TokenUpdated {
        login: updated.value.login,
    })
}

/// アカウントを、登録したリポジトリと PAT ごと消す。設定を保存できなければ（次の起動でアカウントが
/// 戻るので）PAT は消さない。
pub fn delete_account(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    account_id: &str,
) -> Result<SettingsNotice, SettingsNotice> {
    let deleted = shared.try_update(|settings| settings.github.delete_account(account_id))?;
    check_saved(&deleted.save)?;
    // PAT を消せなくても、アカウントは消えている（ログに残す）
    if let Err(error) = credentials.delete(GITHUB_SERVICE, account_id) {
        tracing::error!("{error}");
    }
    Ok(SettingsNotice::AccountDeleted {
        login: deleted.value.login,
    })
}

/// 監視するリポジトリを足す。
pub fn add_repository(
    shared: &SharedSettings,
    account_id: &str,
    owner: OwnerInfo,
    repository: Repository,
) -> Result<(), SettingsNotice> {
    let updated = shared.try_update(|settings| {
        settings
            .github
            .add_repository(account_id, owner, repository)
            .map(|_| ())
    })?;
    check_saved(&updated.save)
}

/// 監視するリポジトリを外す。
pub fn remove_repository(
    shared: &SharedSettings,
    account_id: &str,
    owner_login: &str,
    repository_name: &str,
) -> Result<(), SettingsNotice> {
    let updated = shared.try_update(|settings| {
        settings
            .github
            .remove_repository(account_id, owner_login, repository_name)
    })?;
    check_saved(&updated.save)
}

/// アカウントの PAT を読む。無ければ（空も含む）認証エラーとして扱う（Electron 版の設定を取り込んだ
/// ときに PAT が無かったアカウントなど）。
pub fn token_of(
    credentials: &dyn CredentialStore,
    account_id: &str,
) -> Result<Secret, SettingsNotice> {
    match credentials.get(GITHUB_SERVICE, account_id) {
        Ok(Some(token)) if !token.expose().is_empty() => Ok(token),
        Ok(_) => Err(SettingsNotice::GitHub(github::GitHubError::Unauthorized)),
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

    /// 保存が止まっている設定（settings.json がフォルダで読めない）。`settings` はメモリの上の値。
    fn unsaveable_in(dir: &std::path::Path, settings: Settings) -> Rc<SharedSettings> {
        std::fs::create_dir(dir.join("settings.json")).unwrap();
        let mut store = SettingsStore::new(dir);
        let _ = store.load();
        assert!(!store.can_save());
        SharedSettings::new(settings, Some(store))
    }

    /// 書き込みに失敗する設定（設定フォルダの場所がファイル）。
    fn failing_in(dir: &std::path::Path) -> Rc<SharedSettings> {
        let blocker = dir.join("not-a-folder");
        std::fs::write(&blocker, "x").unwrap();
        SharedSettings::new(Settings::default(), Some(SettingsStore::new(&blocker)))
    }

    fn settings_with_alice() -> Settings {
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
                    expired_at: None,
                },
            )
            .unwrap();
        settings
    }

    #[test]
    fn check_saved_rejects_changes_that_will_be_lost() {
        assert_eq!(check_saved(&SaveOutcome::Saved), Ok(()));
        assert_eq!(check_saved(&SaveOutcome::Unchanged), Ok(()));
        assert_eq!(
            check_saved(&SaveOutcome::Skipped),
            Err(SettingsNotice::SettingsNotSaved {
                detail: String::new()
            })
        );
        assert_eq!(
            check_saved(&SaveOutcome::Failed("disk full".into())),
            Err(SettingsNotice::SettingsNotSaved {
                detail: "disk full".into()
            })
        );
    }

    #[test]
    fn does_not_register_when_saving_is_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = unsaveable_in(dir.path(), Settings::default());
        let error = register_account(
            &shared,
            &credentials,
            "id-alice",
            &token("ghp_alice"),
            api_account("alice"),
            None,
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::SettingsNotSaved {
                detail: String::new()
            }
        );
        // 次の起動で消えるアカウントは今も残さず、PAT だけが残ることもない
        assert!(shared.get().github.accounts.is_empty());
        assert_eq!(stored(&credentials, "id-alice"), None);
    }

    #[test]
    fn does_not_register_when_saving_fails() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = failing_in(dir.path());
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
            matches!(&error, SettingsNotice::SettingsNotSaved { detail } if !detail.is_empty()),
            "{error:?}"
        );
        assert!(shared.get().github.accounts.is_empty());
        assert_eq!(stored(&credentials, "id-alice"), None);
    }

    #[test]
    fn keeps_the_token_when_the_deletion_cannot_be_saved() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        credentials
            .set(GITHUB_SERVICE, "id-alice", &token("ghp_alice"))
            .unwrap();
        let shared = unsaveable_in(dir.path(), settings_with_alice());
        let error = delete_account(&shared, &credentials, "id-alice").unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::SettingsNotSaved {
                detail: String::new()
            }
        );
        // 次の起動でアカウントが戻るので、PAT は残す
        assert_eq!(
            stored(&credentials, "id-alice").as_deref(),
            Some("ghp_alice")
        );
    }

    #[test]
    fn reports_unsaved_token_and_repository_changes() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = unsaveable_in(dir.path(), settings_with_alice());
        let not_saved = Err(SettingsNotice::SettingsNotSaved {
            detail: String::new(),
        });
        assert_eq!(
            update_token(
                &shared,
                &credentials,
                "id-alice",
                &token("ghp_new"),
                "alice",
                Some("2027-01-01T00:00:00.000Z".into()),
            ),
            not_saved
        );
        assert_eq!(
            add_repository(&shared, "id-alice", org(), app()),
            not_saved.clone().map(|_: SettingsNotice| ())
        );
        assert_eq!(
            remove_repository(&shared, "id-alice", "org", "app"),
            not_saved.map(|_: SettingsNotice| ())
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
        // 空の PAT も無いのと同じ
        credentials
            .set(GITHUB_SERVICE, "id-empty", &token(""))
            .unwrap();
        assert_eq!(
            token_of(&credentials, "id-empty"),
            Err(SettingsNotice::GitHub(github::GitHubError::Unauthorized))
        );
    }
}
