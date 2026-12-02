//! `settings.json` の読み書き。
//!
//! 設定フォルダ（`tell_core::app_dirs`）の `settings.json` に、`tell_core::settings::Settings` を
//! JSON で置く。PAT は入れない（`credentials` に置く）。
//!
//! - 書き込み: 同じフォルダの一時ファイルに書いてから置き換える（書いている途中で落ちても、前の
//!   ファイルが残る）
//! - 読み込みに失敗したとき（知らない値・範囲外の値・項目の欠け・JSON として読めない）: 元のファイルを
//!   `settings.json.broken-{日時}` に写して残し、`tell_core::settings_recovery` で項目ごとに読み直す。
//!   失敗はログに記録する。写せたら、読み直した値をすぐに保存する（次の起動で退避を繰り返さない）。
//!   写せなかったときは、元のファイルを上書きしないよう、保存を止める
//! - ファイルを読めないとき（権限など）: 既定の値で動かし、保存を止める（元のファイルを上書きしない）

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use tell_core::settings::Settings;
use tell_core::settings_recovery::recover_settings;

/// 設定のファイル名。
pub const SETTINGS_FILE: &str = "settings.json";

/// 読み込んだ結果の種類。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// ファイルが無い（初めての起動）。既定の値
    Missing,
    /// そのまま読めた
    Loaded,
    /// そのままでは読めなかったので、項目ごとに読み直した（読めなければ既定の値）
    Recovered {
        /// 元のファイルを写した先。写せなかったときは `None`（保存を止めている）
        backup: Option<PathBuf>,
        /// 読み直せなかった項目、または読み直せなかった理由
        issues: Vec<String>,
    },
    /// ファイルを読めなかった。既定の値で、保存を止めている
    Unreadable { error: String },
}

/// `settings.json` の読み書き。
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    /// 読めなかったファイルを写す先（設定フォルダ）
    backup_dir: PathBuf,
    /// 保存を止めている理由（元のファイルを上書きしないため）
    save_blocked: Option<String>,
}

impl SettingsStore {
    /// 設定フォルダの `settings.json` を読み書きする。
    pub fn new(config_dir: &Path) -> Self {
        Self {
            path: config_dir.join(SETTINGS_FILE),
            backup_dir: config_dir.to_path_buf(),
            save_blocked: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 保存できるか（読み込みに失敗して、元のファイルを守るために保存を止めていないか）。
    pub fn can_save(&self) -> bool {
        self.save_blocked.is_none()
    }

    /// 読み込む。失敗しても既定の値（または読み直した値）を返す。
    pub fn load(&mut self) -> (Settings, LoadStatus) {
        let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        self.load_with_timestamp(&timestamp)
    }

    fn load_with_timestamp(&mut self, timestamp: &str) -> (Settings, LoadStatus) {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (Settings::default(), LoadStatus::Missing);
            }
            Err(error) => {
                tracing::error!(
                    "Failed to read {}: {error}. Saving is disabled to keep the file.",
                    self.path.display()
                );
                self.save_blocked = Some(format!("failed to read settings: {error}"));
                return (
                    Settings::default(),
                    LoadStatus::Unreadable {
                        error: error.to_string(),
                    },
                );
            }
        };

        let text = String::from_utf8_lossy(&bytes);
        let error = match serde_json::from_str::<Settings>(&text) {
            Ok(settings) => return (settings, LoadStatus::Loaded),
            Err(error) => error,
        };
        tracing::error!(
            "Failed to parse {}: {error}. Recovering the readable items.",
            self.path.display()
        );

        let backup = match self.back_up(timestamp, &bytes) {
            Ok(backup) => {
                tracing::error!("Kept the original settings as {}", backup.display());
                Some(backup)
            }
            Err(backup_error) => {
                tracing::error!(
                    "Failed to back up {}: {backup_error}. Saving is disabled to keep the file.",
                    self.path.display()
                );
                self.save_blocked = Some(format!("failed to back up settings: {backup_error}"));
                None
            }
        };

        let (settings, issues) = match recover_settings(&text) {
            Ok(recovered) => (recovered.settings, recovered.issues),
            Err(recover_error) => (Settings::default(), vec![recover_error.to_string()]),
        };
        for issue in &issues {
            tracing::error!("settings.json: dropped {issue}");
        }
        // 退避できたら、読み直した値をすぐに保存する（次の起動で退避とログを繰り返さないため）
        if backup.is_some()
            && let Err(save_error) = self.save(&settings)
        {
            tracing::error!(
                "Failed to save the recovered settings to {}: {save_error}",
                self.path.display()
            );
        }
        (settings, LoadStatus::Recovered { backup, issues })
    }

    /// 元のファイル（読み込んだ `bytes`）を `settings.json.broken-{timestamp}` に写す。同じ名前があれば
    /// 番号を付ける。このあとすぐに `settings.json` を置き換えるので、写したファイルはディスクに書き切る
    /// （`sync_all`）。
    fn back_up(&self, timestamp: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let base = format!("{SETTINGS_FILE}.broken-{timestamp}");
        let dir = &self.backup_dir;
        let mut backup = dir.join(&base);
        let mut number = 1;
        while backup.exists() {
            backup = dir.join(format!("{base}-{number}"));
            number += 1;
        }
        if let Err(error) = write_and_sync(&backup, bytes) {
            let _ = fs::remove_file(&backup);
            return Err(error);
        }
        Ok(backup)
    }

    /// 保存する。一時ファイルに書いてから置き換える。
    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if let Some(reason) = &self.save_blocked {
            return Err(io::Error::other(format!(
                "saving settings is disabled: {reason}"
            )));
        }
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let json = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
        let temporary = dir.join(format!("{SETTINGS_FILE}.tmp"));
        let written = write_and_sync(&temporary, json.as_bytes())
            .and_then(|()| fs::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written
    }
}

fn write_and_sync(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use tell_core::settings::{
        ElectronImport, NewAccount, OwnerInfo, ReloadInterval, Repository, SortKey, ThemeMode,
    };

    use super::*;
    use crate::test_logs::Logs;

    fn settings_with_repository() -> Settings {
        let mut settings = Settings {
            theme: ThemeMode::Dark,
            ..Settings::default()
        };
        settings.pull_requests.sort_by = SortKey::Author;
        settings
            .github
            .add_account(
                "id-alice",
                NewAccount {
                    login: "alice".into(),
                    name: Some("Alice".into()),
                    html_url: "https://github.com/alice".into(),
                    avatar_url: None,
                    expired_at: None,
                },
            )
            .unwrap();
        settings
            .github
            .add_repository(
                "id-alice",
                OwnerInfo {
                    login: "org".into(),
                    html_url: "https://github.com/org".into(),
                    avatar_url: None,
                },
                Repository {
                    name: "app".into(),
                    html_url: "https://github.com/org/app".into(),
                },
            )
            .unwrap();
        settings
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn missing_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(&dir.path().join("config"));
        assert_eq!(store.load(), (Settings::default(), LoadStatus::Missing));
        assert!(store.can_save());
    }

    #[test]
    fn saves_and_loads_settings_creating_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let settings = settings_with_repository();
        SettingsStore::new(&config).save(&settings).unwrap();
        assert_eq!(file_names(&config), [SETTINGS_FILE]);

        let mut store = SettingsStore::new(&config);
        assert_eq!(store.load(), (settings, LoadStatus::Loaded));
    }

    #[test]
    fn save_replaces_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path());
        store.save(&settings_with_repository()).unwrap();
        store.save(&Settings::default()).unwrap();
        let mut store = SettingsStore::new(dir.path());
        assert_eq!(store.load().0, Settings::default());
        // 一時ファイルは残さない
        assert_eq!(file_names(dir.path()), [SETTINGS_FILE]);
    }

    /// 知らない値・範囲外の値・項目の欠けを含む settings.json（#234 のレビューの指摘）。
    const BROKEN: &str = r#"{
      "github": {"accounts": [
        {"id": "id-alice", "login": "alice", "owners": [
          {"login": "org", "html_url": "https://github.com/org", "repositories": [
            {"name": "app", "html_url": "https://github.com/org/app"},
            {"name": "api"}
          ]}
        ]},
        {"id": "id-bob", "login": "bob", "html_url": "https://github.com/bob"}
      ]},
      "theme": "purple",
      "pull_requests": {"sort_by": "author", "reload_interval": 7},
      "future_item": 1
    }"#;

    #[test]
    fn broken_file_keeps_accounts_and_repositories_and_the_original() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), BROKEN).unwrap();
        let mut store = SettingsStore::new(dir.path());
        let (settings, status) = store.load_with_timestamp("20261202T000000Z");

        // 登録したアカウント・リポジトリは失われない
        let registered: Vec<_> = settings
            .github
            .all_repositories()
            .into_iter()
            .map(|r| {
                (
                    r.account.login.as_str(),
                    r.owner.login.as_str(),
                    r.repository.name.as_str(),
                )
            })
            .collect();
        assert_eq!(
            registered,
            [("alice", "org", "app"), ("alice", "org", "api")]
        );
        assert!(settings.github.find_account("id-bob").is_some());
        // 読めない項目だけ既定の値
        assert_eq!(settings.theme, ThemeMode::System);
        assert_eq!(settings.pull_requests.sort_by, SortKey::Author);
        assert_eq!(settings.pull_requests.reload_interval, ReloadInterval::Five);

        // 元のファイルは写して残す
        let backup = dir.path().join("settings.json.broken-20261202T000000Z");
        let LoadStatus::Recovered {
            backup: Some(actual),
            issues,
        } = status
        else {
            panic!("{status:?}");
        };
        assert_eq!(actual, backup);
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert_eq!(fs::read_to_string(&backup).unwrap(), BROKEN);

        // 読み直した値で保存しても、退避したファイルは残り、次はそのまま読める
        assert!(store.can_save());
        store.save(&settings).unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), BROKEN);
        let mut store = SettingsStore::new(dir.path());
        assert_eq!(store.load(), (settings, LoadStatus::Loaded));
    }

    #[test]
    fn broken_file_is_backed_up_only_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), BROKEN).unwrap();
        let (settings, _) = SettingsStore::new(dir.path()).load_with_timestamp("T1");

        // 読み直した値はすぐに保存されるので、2 回目は退避もログも無くそのまま読める
        let logs = Logs::default();
        logs.capture();
        let mut store = SettingsStore::new(dir.path());
        assert_eq!(
            store.load_with_timestamp("T2"),
            (settings, LoadStatus::Loaded)
        );
        assert_eq!(
            file_names(dir.path()),
            [SETTINGS_FILE, "settings.json.broken-T1"]
        );
        assert_eq!(logs.text(), "");
    }

    #[test]
    fn broken_file_is_logged_with_the_backup_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), BROKEN).unwrap();
        let logs = Logs::default();
        logs.capture();
        SettingsStore::new(dir.path()).load_with_timestamp("T1");

        let text = logs.text();
        let line = |needle: &str| {
            text.lines()
                .find(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("{needle} が無い: {text}"))
                .to_owned()
        };
        assert!(line("Failed to parse").contains("ERROR"), "{text}");
        let backup = dir.path().join("settings.json.broken-T1");
        let kept = line("Kept the original settings as");
        assert!(kept.contains("ERROR"), "{kept}");
        assert!(kept.contains(&backup.display().to_string()), "{kept}");
        assert!(line("settings.json: dropped").contains("ERROR"), "{text}");
    }

    #[test]
    fn unparsable_json_is_kept_and_defaults_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let broken = r#"{"github": {"accounts": [{"id": "a", "login": "alice""#;
        fs::write(dir.path().join(SETTINGS_FILE), broken).unwrap();
        let mut store = SettingsStore::new(dir.path());
        let (settings, status) = store.load_with_timestamp("T1");
        assert_eq!(settings, Settings::default());
        assert!(
            matches!(&status, LoadStatus::Recovered { backup: Some(_), issues } if issues.len() == 1),
            "{status:?}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("settings.json.broken-T1")).unwrap(),
            broken
        );
    }

    #[test]
    fn invalid_utf8_is_treated_as_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), b"{\"theme\": \"\xff\"}").unwrap();
        let mut store = SettingsStore::new(dir.path());
        let (_, status) = store.load_with_timestamp("T1");
        assert!(
            matches!(
                status,
                LoadStatus::Recovered {
                    backup: Some(_),
                    ..
                }
            ),
            "{status:?}"
        );
    }

    #[test]
    fn backups_do_not_overwrite_each_other() {
        let dir = tempfile::tempdir().unwrap();
        for content in ["first", "second", "third"] {
            fs::write(dir.path().join(SETTINGS_FILE), content).unwrap();
            SettingsStore::new(dir.path()).load_with_timestamp("T1");
        }
        assert_eq!(
            file_names(dir.path()),
            [
                "settings.json",
                "settings.json.broken-T1",
                "settings.json.broken-T1-1",
                "settings.json.broken-T1-2"
            ]
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("settings.json.broken-T1-2")).unwrap(),
            "third"
        );
    }

    #[test]
    fn keeps_the_import_record_of_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"theme": "purple", "electron_import": {"imported_at": "2026-12-02T00:00:00.000Z"}}"#,
        )
        .unwrap();
        let (settings, _) = SettingsStore::new(dir.path()).load_with_timestamp("T1");
        assert_eq!(
            settings.electron_import,
            Some(ElectronImport {
                imported_at: "2026-12-02T00:00:00.000Z".into()
            })
        );
    }

    #[test]
    fn unreadable_file_blocks_saving() {
        let dir = tempfile::tempdir().unwrap();
        // settings.json がフォルダだと、読めない（権限のエラーの代わり）
        fs::create_dir(dir.path().join(SETTINGS_FILE)).unwrap();
        let mut store = SettingsStore::new(dir.path());
        let (settings, status) = store.load();
        assert_eq!(settings, Settings::default());
        assert!(
            matches!(status, LoadStatus::Unreadable { .. }),
            "{status:?}"
        );
        assert!(!store.can_save());
        assert!(store.save(&Settings::default()).is_err());
        assert!(dir.path().join(SETTINGS_FILE).is_dir());
    }

    #[test]
    fn failed_backup_blocks_saving() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), BROKEN).unwrap();
        // 退避先をファイルの下にして、写せなくする
        fs::write(dir.path().join("file"), "").unwrap();
        let mut store = SettingsStore::new(dir.path());
        store.backup_dir = dir.path().join("file").join("backups");
        let (settings, status) = store.load_with_timestamp("T1");

        // 読み直した値は使えるが、元のファイルを上書きしないよう保存を止める
        assert_eq!(settings.github.accounts.len(), 2);
        assert!(
            matches!(&status, LoadStatus::Recovered { backup: None, .. }),
            "{status:?}"
        );
        assert!(!store.can_save());
        assert!(store.save(&settings).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap(),
            BROKEN
        );
    }
}
