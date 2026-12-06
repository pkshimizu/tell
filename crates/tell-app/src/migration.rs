//! 起動したときの設定の読み込みと、Electron 版の設定の取り込み。
//!
//! Electron 版の設定（macOS は `~/Library/Application Support/tell/config.json`、Windows は
//! `%APPDATA%\tell\config.json`）があり、まだ取り込んでいなければ、PAT を資格情報の保存場所へ、残りを
//! `settings.json` へ移し、取り込んだことを `settings.json` に記録する。元のファイルは消さない。
//!
//! 取り込みに失敗したとき（読めない・解釈できない・PAT を置けない・`settings.json` に書けない）は、
//! 記録を残さないので、次の起動でやり直す。やり直しても同じ結果になるよう、PAT は同じ場所に置き直し、
//! アカウントは同じ ID・同じ login のものを足さない。
//!
//! `settings.json` に登録したアカウントがあるときは、Electron 版のアカウントのうち、まだ無いものだけを
//! 足し、テーマなどの表示の設定は今の値を残す。アカウントが無いときは、表示の設定も Electron 版の値にする。
//!
//! Mac App Store 版（`mas` のフィーチャー、#180）は App Sandbox の中で動き、Electron 版の設定フォルダを
//! 読めないので、取り込まない（[`electron_dir_to_import`]）。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{SecondsFormat, Utc};
use tell_core::electron_config::{ElectronConfigError, parse_electron_config};
use tell_core::settings::{ElectronImport, Settings};

use crate::credentials::{CredentialError, CredentialStore, GITHUB_SERVICE, Secret};
use crate::settings_store::{LoadStatus, SettingsStore};

/// Electron 版の設定のファイル名。
pub const ELECTRON_CONFIG_FILE: &str = "config.json";

/// 取り込む Electron 版の設定フォルダ。Mac App Store 版（`mas`）は Sandbox の外を読めないので、
/// 取り込まない（`None` を返す）。
pub fn electron_dir_to_import(electron_dir: Option<PathBuf>) -> Option<PathBuf> {
    if cfg!(feature = "mas") {
        None
    } else {
        electron_dir
    }
}

/// 取り込みの結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    /// 取り込み済み（何もしない）
    AlreadyImported,
    /// Electron 版の設定が無い（何もしない。記録も残さない）
    NotFound,
    /// 取り込まないビルド（Mac App Store 版。何もしない。記録も残さない）
    Disabled,
    /// 取り込んだ
    Imported {
        /// 足したアカウントの数
        accounts: usize,
        /// PAT が無かったアカウントの ID（画面で PAT を入れ直してもらう）
        accounts_without_token: Vec<String>,
    },
}

/// 取り込みに失敗した理由。次の起動でやり直す。
#[derive(Debug)]
pub enum ImportError {
    /// `config.json` を読めない
    Read(io::Error),
    /// `config.json` を解釈できない
    Parse(ElectronConfigError),
    /// PAT を資格情報の保存場所に置けない
    Credential(CredentialError),
    /// `settings.json` を保存できない（取り込んだ記録を残せない）
    Save(io::Error),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => write!(f, "failed to read the Electron config: {error}"),
            Self::Parse(error) => write!(f, "failed to parse the Electron config: {error}"),
            Self::Credential(error) => write!(f, "failed to store a token: {error}"),
            Self::Save(error) => write!(f, "failed to save the imported settings: {error}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// Electron 版の設定を `settings` に取り込む（保存はしない）。
///
/// 成功したときだけ `settings` を書き換え、取り込んだ記録（`imported_at`）を付ける。失敗したときは
/// `settings` を変えない。
pub fn import_electron_config(
    config_path: &Path,
    settings: &mut Settings,
    credentials: &dyn CredentialStore,
    imported_at: &str,
) -> Result<ImportOutcome, ImportError> {
    if settings.is_electron_imported() {
        return Ok(ImportOutcome::AlreadyImported);
    }
    let json = match std::fs::read_to_string(config_path) {
        Ok(json) => json,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ImportOutcome::NotFound);
        }
        Err(error) => return Err(ImportError::Read(error)),
    };
    let config = parse_electron_config(&json).map_err(ImportError::Parse)?;

    let mut merged = settings.clone();
    let fresh = merged.github.accounts.is_empty();
    let mut added = Vec::new();
    for account in config.settings.github.accounts {
        let exists = merged.github.find_account(&account.id).is_some()
            || merged
                .github
                .find_account_by_login(&account.login)
                .is_some();
        if !exists {
            added.push(account.id.clone());
            merged.github.accounts.push(account);
        }
    }
    if fresh {
        merged.theme = config.settings.theme;
        merged.pull_requests = config.settings.pull_requests;
    }

    // 足したアカウントの PAT だけを置く（今のアカウントの PAT は置き換えない）
    for token in config
        .tokens
        .iter()
        .filter(|t| added.contains(&t.account_id))
    {
        credentials
            .set(
                GITHUB_SERVICE,
                &token.account_id,
                &Secret::new(&token.token),
            )
            .map_err(ImportError::Credential)?;
    }

    merged.electron_import = Some(ElectronImport {
        imported_at: imported_at.to_owned(),
    });
    *settings = merged;
    Ok(ImportOutcome::Imported {
        accounts: added.len(),
        accounts_without_token: config
            .accounts_without_token
            .into_iter()
            .filter(|id| added.contains(id))
            .collect(),
    })
}

/// 起動したときに読み込んだ設定。
#[derive(Debug)]
pub struct Startup {
    pub store: SettingsStore,
    pub settings: Settings,
    pub load_status: LoadStatus,
    /// Electron 版の設定の取り込みの結果。失敗したら画面で知らせる
    pub import: Result<ImportOutcome, ImportError>,
}

/// `settings.json` を読み込み、Electron 版の設定を取り込む。
///
/// `config_dir` は tell の設定フォルダ、`electron_dir` は Electron 版の設定フォルダ。`electron_dir` が
/// `None` なら取り込まない（Mac App Store 版。[`electron_dir_to_import`]）。
pub fn load_settings(
    config_dir: &Path,
    electron_dir: Option<&Path>,
    credentials: &dyn CredentialStore,
) -> Startup {
    let mut store = SettingsStore::new(config_dir);
    let (mut settings, load_status) = store.load();
    let import = match electron_dir {
        Some(electron_dir) => {
            let imported_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
            import_and_save(
                &store,
                &mut settings,
                &electron_dir.join(ELECTRON_CONFIG_FILE),
                credentials,
                &imported_at,
            )
        }
        None => Ok(ImportOutcome::Disabled),
    };
    match &import {
        Ok(ImportOutcome::Imported {
            accounts,
            accounts_without_token,
        }) => tracing::info!(
            "Imported the Electron config: {accounts} accounts ({} without a token)",
            accounts_without_token.len()
        ),
        Ok(outcome) => tracing::debug!("Electron config import: {outcome:?}"),
        Err(error) => tracing::error!("{error}. It will be retried on the next launch."),
    }
    Startup {
        store,
        settings,
        load_status,
        import,
    }
}

fn import_and_save(
    store: &SettingsStore,
    settings: &mut Settings,
    config_path: &Path,
    credentials: &dyn CredentialStore,
    imported_at: &str,
) -> Result<ImportOutcome, ImportError> {
    if settings.is_electron_imported() {
        return Ok(ImportOutcome::AlreadyImported);
    }
    if !store.can_save() {
        // 取り込んだ記録を残せない。settings.json を読めるようになってから取り込む
        return Err(ImportError::Save(io::Error::other(
            "settings.json cannot be saved",
        )));
    }
    let outcome = import_electron_config(config_path, settings, credentials, imported_at)?;
    if matches!(outcome, ImportOutcome::Imported { .. }) {
        store.save(settings).map_err(ImportError::Save)?;
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tell_core::settings::{NewAccount, ReloadInterval, SortKey, ThemeMode};

    use super::*;
    use crate::credentials::MemoryStore;
    use crate::settings_store::SETTINGS_FILE;

    const NOW: &str = "2026-12-02T00:00:00.000Z";
    const ALICE: &str = "6f1c2d4e-0000-4000-8000-000000000001";
    const BOB: &str = "6f1c2d4e-0000-4000-8000-000000000002";

    /// Electron 版が書く config.json の例。
    const CONFIG: &str = r#"{
      "settings": {
        "github": {"accounts": [
          {"id": "6f1c2d4e-0000-4000-8000-000000000001", "login": "alice", "name": "Alice",
           "htmlUrl": "https://github.com/alice", "avatarUrl": null,
           "personalAccessToken": "ghp_alice_secret", "expiredAt": "2027-01-01T00:00:00.000Z",
           "owners": [{"login": "org", "htmlUrl": "https://github.com/org", "avatarUrl": null,
             "repositories": [{"name": "app", "htmlUrl": "https://github.com/org/app"}]}]},
          {"id": "6f1c2d4e-0000-4000-8000-000000000002", "login": "bob",
           "htmlUrl": "https://github.com/bob", "personalAccessToken": "", "owners": []}
        ]},
        "theme": {"mode": "dark"},
        "pullRequests": {"sortBy": "author", "sortOrder": "asc", "reloadInterval": 10}
      },
      "window": {"x": 1, "y": 2, "width": 1024, "height": 768}
    }"#;

    struct Dirs {
        _root: tempfile::TempDir,
        config: std::path::PathBuf,
        electron: std::path::PathBuf,
    }

    fn dirs_with_electron_config(config: Option<&str>) -> Dirs {
        let root = tempfile::tempdir().unwrap();
        let electron = root.path().join("tell");
        fs::create_dir_all(&electron).unwrap();
        if let Some(config) = config {
            fs::write(electron.join(ELECTRON_CONFIG_FILE), config).unwrap();
        }
        Dirs {
            config: root.path().join("net.noncore.tell"),
            electron,
            _root: root,
        }
    }

    fn token(store: &MemoryStore, account: &str) -> Option<String> {
        store
            .get(GITHUB_SERVICE, account)
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    #[test]
    fn imports_accounts_repositories_and_display_settings() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let credentials = MemoryStore::default();
        let startup = load_settings(&dirs.config, Some(&dirs.electron), &credentials);

        assert_eq!(startup.load_status, LoadStatus::Missing);
        assert_eq!(
            startup.import.unwrap(),
            ImportOutcome::Imported {
                accounts: 2,
                accounts_without_token: vec![BOB.into()]
            }
        );
        let settings = &startup.settings;
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert_eq!(settings.pull_requests.sort_by, SortKey::Author);
        assert_eq!(settings.pull_requests.reload_interval, ReloadInterval::Ten);
        assert_eq!(settings.window, None);
        let registered: Vec<_> = settings
            .github
            .all_repositories()
            .into_iter()
            .map(|r| (r.account.login.as_str(), r.repository.name.as_str()))
            .collect();
        assert_eq!(registered, [("alice", "app")]);
        assert!(settings.is_electron_imported());

        // PAT は資格情報の保存場所へ
        assert_eq!(
            token(&credentials, ALICE).as_deref(),
            Some("ghp_alice_secret")
        );
        assert_eq!(token(&credentials, BOB), None);
        // settings.json に保存され、PAT は平文で入らない
        let saved = fs::read_to_string(dirs.config.join(SETTINGS_FILE)).unwrap();
        assert!(!saved.contains("ghp_alice_secret"), "{saved}");
        assert!(saved.contains("electron_import"), "{saved}");
        let mut store = SettingsStore::new(&dirs.config);
        assert_eq!(store.load(), (startup.settings.clone(), LoadStatus::Loaded));
        // 元のファイルは消さない
        assert_eq!(
            fs::read_to_string(dirs.electron.join(ELECTRON_CONFIG_FILE)).unwrap(),
            CONFIG
        );
    }

    #[test]
    fn does_not_import_twice() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let credentials = MemoryStore::default();
        let first = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(first.import, Ok(ImportOutcome::Imported { .. })));

        // 取り込んだあとに PAT を替えても、次の起動で戻さない
        credentials
            .set(GITHUB_SERVICE, ALICE, &Secret::new("ghp_new"))
            .unwrap();
        let second = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert_eq!(second.import.unwrap(), ImportOutcome::AlreadyImported);
        assert_eq!(second.settings, first.settings);
        assert_eq!(token(&credentials, ALICE).as_deref(), Some("ghp_new"));
    }

    #[test]
    fn nothing_happens_without_the_electron_config() {
        let dirs = dirs_with_electron_config(None);
        let credentials = MemoryStore::default();
        let startup = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert_eq!(startup.import.unwrap(), ImportOutcome::NotFound);
        assert_eq!(startup.settings, Settings::default());
        // 記録も残さない（保存もしない）
        assert!(!dirs.config.join(SETTINGS_FILE).exists());
        assert!(credentials.keys().is_empty());
    }

    #[test]
    fn does_not_import_when_the_import_is_disabled() {
        // Mac App Store 版: Electron 版の設定があっても読まない
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let credentials = MemoryStore::default();
        let startup = load_settings(&dirs.config, None, &credentials);
        assert_eq!(startup.import.unwrap(), ImportOutcome::Disabled);
        assert_eq!(startup.load_status, LoadStatus::Missing);
        assert_eq!(startup.settings, Settings::default());
        assert!(!startup.settings.is_electron_imported());
        // 記録も残さない（保存もしない）。PAT も置かない
        assert!(!dirs.config.join(SETTINGS_FILE).exists());
        assert!(credentials.keys().is_empty());
    }

    #[test]
    fn disabled_import_keeps_saved_settings() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let credentials = MemoryStore::default();
        let store = SettingsStore::new(&dirs.config);
        let saved = Settings {
            theme: ThemeMode::Light,
            ..Settings::default()
        };
        store.save(&saved).unwrap();

        let startup = load_settings(&dirs.config, None, &credentials);
        assert_eq!(startup.import.unwrap(), ImportOutcome::Disabled);
        assert_eq!(startup.load_status, LoadStatus::Loaded);
        assert_eq!(startup.settings, saved);
        assert!(credentials.keys().is_empty());
    }

    /// `mas` のフィーチャーのときだけ、Electron 版の設定を取り込まない。
    #[test]
    fn imports_the_electron_config_except_in_the_mas_build() {
        let electron_dir = PathBuf::from("/home/alice/.config/tell");
        let expected = if cfg!(feature = "mas") {
            None
        } else {
            Some(electron_dir.clone())
        };
        assert_eq!(electron_dir_to_import(Some(electron_dir)), expected);
        assert_eq!(electron_dir_to_import(None), None);
    }

    #[test]
    fn a_broken_electron_config_is_retried_on_the_next_launch() {
        let dirs = dirs_with_electron_config(Some(r#"{"settings": "#));
        let credentials = MemoryStore::default();
        let failed = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(failed.import, Err(ImportError::Parse(_))));
        assert_eq!(failed.settings, Settings::default());
        assert!(!dirs.config.join(SETTINGS_FILE).exists());

        // 直したあとの起動で取り込む
        fs::write(dirs.electron.join(ELECTRON_CONFIG_FILE), CONFIG).unwrap();
        let retried = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(retried.import, Ok(ImportOutcome::Imported { .. })));
        assert_eq!(retried.settings.github.accounts.len(), 2);
    }

    #[test]
    fn a_credential_failure_is_retried_without_changing_settings() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let failing = MemoryStore::failing_on(ALICE);
        let failed = load_settings(&dirs.config, Some(&dirs.electron), &failing);
        assert!(matches!(failed.import, Err(ImportError::Credential(_))));
        assert_eq!(failed.settings, Settings::default());
        assert!(!dirs.config.join(SETTINGS_FILE).exists());

        let credentials = MemoryStore::default();
        let retried = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(retried.import, Ok(ImportOutcome::Imported { .. })));
        assert_eq!(
            token(&credentials, ALICE).as_deref(),
            Some("ghp_alice_secret")
        );
    }

    #[test]
    fn a_save_failure_is_retried_on_the_next_launch() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        // 設定フォルダの場所にファイルを置いて、保存できなくする
        fs::write(&dirs.config, "").unwrap();
        let credentials = MemoryStore::default();
        let failed = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(
            matches!(failed.import, Err(ImportError::Save(_))),
            "{:?}",
            failed.import
        );

        fs::remove_file(&dirs.config).unwrap();
        let retried = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(
            retried.import,
            Ok(ImportOutcome::Imported { accounts: 2, .. })
        ));
        assert_eq!(retried.settings.github.accounts.len(), 2);
    }

    #[test]
    fn does_not_import_when_settings_cannot_be_saved() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        // settings.json を読めない（フォルダになっている）
        fs::create_dir_all(dirs.config.join(SETTINGS_FILE)).unwrap();
        let credentials = MemoryStore::default();
        let startup = load_settings(&dirs.config, Some(&dirs.electron), &credentials);
        assert!(matches!(startup.load_status, LoadStatus::Unreadable { .. }));
        assert!(matches!(startup.import, Err(ImportError::Save(_))));
        assert!(credentials.keys().is_empty());
    }

    #[test]
    fn merges_into_existing_accounts_and_keeps_display_settings() {
        let mut settings = Settings {
            theme: ThemeMode::Light,
            ..Settings::default()
        };
        settings
            .github
            .add_account(
                "id-existing",
                NewAccount {
                    login: "alice".into(),
                    name: None,
                    html_url: "https://github.com/alice".into(),
                    avatar_url: None,
                    expired_at: None,
                },
            )
            .unwrap();
        let credentials = MemoryStore::default();
        credentials
            .set(GITHUB_SERVICE, "id-existing", &Secret::new("ghp_current"))
            .unwrap();
        let dirs = dirs_with_electron_config(Some(CONFIG));

        let outcome = import_electron_config(
            &dirs.electron.join(ELECTRON_CONFIG_FILE),
            &mut settings,
            &credentials,
            NOW,
        )
        .unwrap();

        // 同じ login の alice は足さず、bob だけを足す
        assert_eq!(
            outcome,
            ImportOutcome::Imported {
                accounts: 1,
                accounts_without_token: vec![BOB.into()]
            }
        );
        let logins: Vec<_> = settings
            .github
            .accounts
            .iter()
            .map(|a| (a.id.as_str(), a.login.as_str()))
            .collect();
        assert_eq!(logins, [("id-existing", "alice"), (BOB, "bob")]);
        assert_eq!(settings.theme, ThemeMode::Light);
        assert_eq!(settings.pull_requests.sort_by, SortKey::UpdatedAt);
        assert_eq!(
            settings.electron_import,
            Some(ElectronImport {
                imported_at: NOW.into()
            })
        );
        // 今のアカウントの PAT は置き換えず、Electron 版の alice の PAT も置かない
        assert_eq!(
            token(&credentials, "id-existing").as_deref(),
            Some("ghp_current")
        );
        assert_eq!(token(&credentials, ALICE), None);
    }

    #[test]
    fn a_failed_import_leaves_settings_unchanged() {
        let dirs = dirs_with_electron_config(Some("[]"));
        let mut settings = Settings::default();
        let error = import_electron_config(
            &dirs.electron.join(ELECTRON_CONFIG_FILE),
            &mut settings,
            &MemoryStore::default(),
            NOW,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            ImportError::Parse(ElectronConfigError::NotAnObject)
        ));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn an_unreadable_electron_config_is_a_read_error() {
        let dirs = dirs_with_electron_config(None);
        fs::create_dir(dirs.electron.join(ELECTRON_CONFIG_FILE)).unwrap();
        let mut settings = Settings::default();
        let error = import_electron_config(
            &dirs.electron.join(ELECTRON_CONFIG_FILE),
            &mut settings,
            &MemoryStore::default(),
            NOW,
        )
        .unwrap_err();
        assert!(matches!(error, ImportError::Read(_)), "{error:?}");
    }

    #[test]
    fn import_errors_do_not_contain_tokens() {
        let dirs = dirs_with_electron_config(Some(CONFIG));
        let failing = MemoryStore::failing_on(ALICE);
        let startup = load_settings(&dirs.config, Some(&dirs.electron), &failing);
        let error = startup.import.unwrap_err();
        assert!(!error.to_string().contains("ghp_alice_secret"));
        assert!(!format!("{error:?}").contains("ghp_alice_secret"));
    }
}
