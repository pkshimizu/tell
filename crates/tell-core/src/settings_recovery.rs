//! 読み込めなかった `settings.json` から、読める項目だけを取り出す。
//!
//! [`Settings`] は serde でそのまま読むため、知らない値（例: `"theme": "purple"`）・範囲外の値（例:
//! `"reload_interval": 7`）・必須の項目の欠け（例: アカウントの `html_url`）が 1 つでもあると、
//! ファイル全体の読み込みに失敗する。そのとき、登録したアカウント・リポジトリを失わないよう、項目ごとに
//! 読み直す（#216）。
//!
//! - テーマ・言語・並べ替え・更新の間隔・ウィンドウの状態: 読めない項目だけを既定の値（ウィンドウは無し）にする
//! - アカウント: `id` か `login` が無いものは取り出さない。`html_url` が無ければ `login` から作る。
//!   同じ `id` か同じ `login` が続いたら、最初のものだけを取り出す
//! - オーナー・リポジトリ: `login` / `name` が無いものは取り出さない。`html_url` が無ければ作る
//! - AI の有効 / 無効（`ai.anthropic`・`ai.openai`）: 読めない提供元だけを既定の値（無効）にする
//! - Electron 版の取り込みの記録: 項目があれば、形が崩れていても取り込み済みとして残す（取り込みを
//!   繰り返さないため）
//!
//! 取り出せなかった項目は [`RecoveredSettings::issues`] に記録する（ログに出すため）。理由には serde の
//! エラーの文言をそのまま入れるので、``unknown variant `purple` `` のように値を含むことがある
//! （`settings.json` に PAT は無い）。ファイルの退避は呼び出し側（tell-app）が行う。

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::ai::{AiProviderSettings, AiSettings};
use crate::settings::{
    Account, ElectronImport, Owner, PullRequestSettings, Repository, Settings, SortKey, SortOrder,
};
use crate::window_state::WindowState;

/// 項目ごとに読み直した設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredSettings {
    pub settings: Settings,
    /// 取り出せずに既定の値にした・捨てた項目（`github.accounts[1]` のような場所と理由）
    pub issues: Vec<String>,
}

/// 項目ごとにも読めなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoverError {
    /// JSON として読めない
    InvalidJson(String),
    /// 一番外側が JSON のオブジェクトでない
    NotAnObject,
}

impl fmt::Display for RecoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(f, "settings.json is not valid JSON: {message}"),
            Self::NotAnObject => write!(f, "settings.json is not a JSON object"),
        }
    }
}

impl std::error::Error for RecoverError {}

/// `settings.json` の中身を、項目ごとに読み直す。
pub fn recover_settings(json: &str) -> Result<RecoveredSettings, RecoverError> {
    let root: Value =
        serde_json::from_str(json).map_err(|error| RecoverError::InvalidJson(error.to_string()))?;
    let root = root.as_object().ok_or(RecoverError::NotAnObject)?;
    let mut recovery = Recovery::default();

    let settings = Settings {
        github: crate::settings::GithubSettings {
            accounts: recovery.accounts(root),
        },
        theme: recovery.field(root, "theme", "theme"),
        language: recovery.field(root, "language", "language"),
        pull_requests: recovery.pull_requests(root),
        ai: recovery.ai(root),
        window: recovery.optional::<WindowState>(root, "window", "window"),
        electron_import: electron_import(root),
    };
    Ok(RecoveredSettings {
        settings,
        issues: recovery.issues,
    })
}

#[derive(Default)]
struct Recovery {
    issues: Vec<String>,
}

impl Recovery {
    fn issue(&mut self, path: &str, reason: impl fmt::Display) {
        self.issues.push(format!("{path}: {reason}"));
    }

    /// 項目を読む。無ければ既定の値。読めなければ既定の値にして記録する。
    fn field<T: DeserializeOwned + Default>(
        &mut self,
        source: &Map<String, Value>,
        key: &str,
        path: &str,
    ) -> T {
        match source.get(key) {
            None | Some(Value::Null) => T::default(),
            Some(value) => serde_json::from_value(value.clone()).unwrap_or_else(|error| {
                self.issue(path, error);
                T::default()
            }),
        }
    }

    /// 無くてもよい項目を読む。読めなければ無しにして記録する。
    fn optional<T: DeserializeOwned>(
        &mut self,
        source: &Map<String, Value>,
        key: &str,
        path: &str,
    ) -> Option<T> {
        match source.get(key) {
            None | Some(Value::Null) => None,
            Some(value) => serde_json::from_value(value.clone())
                .map_err(|error| self.issue(path, error))
                .ok(),
        }
    }

    fn ai(&mut self, root: &Map<String, Value>) -> AiSettings {
        let Some(source) = self.object(root, "ai", "ai") else {
            return AiSettings::default();
        };
        AiSettings {
            anthropic: self.field::<AiProviderSettings>(source, "anthropic", "ai.anthropic"),
            openai: self.field::<AiProviderSettings>(source, "openai", "ai.openai"),
        }
    }

    fn pull_requests(&mut self, root: &Map<String, Value>) -> PullRequestSettings {
        let Some(source) = self.object(root, "pull_requests", "pull_requests") else {
            return PullRequestSettings::default();
        };
        PullRequestSettings {
            sort_by: self.field::<SortKey>(source, "sort_by", "pull_requests.sort_by"),
            sort_order: self.field::<SortOrder>(source, "sort_order", "pull_requests.sort_order"),
            reload_interval: self.field(source, "reload_interval", "pull_requests.reload_interval"),
        }
    }

    fn accounts(&mut self, root: &Map<String, Value>) -> Vec<Account> {
        let Some(github) = self.object(root, "github", "github") else {
            return Vec::new();
        };
        let mut accounts: Vec<Account> = Vec::new();
        for (index, value) in self
            .array(github, "accounts", "github.accounts")
            .iter()
            .enumerate()
        {
            let path = format!("github.accounts[{index}]");
            let Some(source) = value.as_object() else {
                self.issue(&path, "not an object");
                continue;
            };
            let (Some(id), Some(login)) = (text(source, "id"), text(source, "login")) else {
                self.issue(&path, "missing id or login");
                continue;
            };
            if accounts.iter().any(|a| a.id == id || a.login == login) {
                self.issue(&path, "duplicate id or login");
                continue;
            }
            let owners = self.owners(source, &path);
            accounts.push(Account {
                html_url: text(source, "html_url").unwrap_or_else(|| github_url(&login)),
                id,
                login,
                name: text(source, "name"),
                avatar_url: text(source, "avatar_url"),
                expired_at: text(source, "expired_at"),
                owners,
            });
        }
        accounts
    }

    fn owners(&mut self, account: &Map<String, Value>, account_path: &str) -> Vec<Owner> {
        let mut owners: Vec<Owner> = Vec::new();
        let path = format!("{account_path}.owners");
        for (index, value) in self.array(account, "owners", &path).iter().enumerate() {
            let path = format!("{path}[{index}]");
            let Some(source) = value.as_object() else {
                self.issue(&path, "not an object");
                continue;
            };
            let Some(login) = text(source, "login") else {
                self.issue(&path, "missing login");
                continue;
            };
            let repositories = self.repositories(source, &login, &path);
            // 同じ login のオーナーが続いたら、最初のものにリポジトリをまとめる
            if let Some(existing) = owners.iter_mut().find(|owner| owner.login == login) {
                self.issue(&path, "duplicate login");
                for repository in repositories {
                    if !existing
                        .repositories
                        .iter()
                        .any(|r| r.name == repository.name)
                    {
                        existing.repositories.push(repository);
                    }
                }
                continue;
            }
            owners.push(Owner {
                html_url: text(source, "html_url").unwrap_or_else(|| github_url(&login)),
                avatar_url: text(source, "avatar_url"),
                login,
                repositories,
            });
        }
        owners
    }

    fn repositories(
        &mut self,
        owner: &Map<String, Value>,
        owner_login: &str,
        owner_path: &str,
    ) -> Vec<Repository> {
        let mut repositories: Vec<Repository> = Vec::new();
        let path = format!("{owner_path}.repositories");
        for (index, value) in self.array(owner, "repositories", &path).iter().enumerate() {
            let path = format!("{path}[{index}]");
            let Some(name) = value.as_object().and_then(|source| text(source, "name")) else {
                self.issue(&path, "missing name");
                continue;
            };
            if repositories.iter().any(|r| r.name == name) {
                self.issue(&path, "duplicate name");
                continue;
            }
            repositories.push(Repository {
                html_url: value
                    .as_object()
                    .and_then(|source| text(source, "html_url"))
                    .unwrap_or_else(|| github_url(&format!("{owner_login}/{name}"))),
                name,
            });
        }
        repositories
    }

    /// オブジェクトの項目。無ければ `None`、型が違えば記録して `None`。
    fn object<'a>(
        &mut self,
        source: &'a Map<String, Value>,
        key: &str,
        path: &str,
    ) -> Option<&'a Map<String, Value>> {
        match source.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::Object(object)) => Some(object),
            Some(_) => {
                self.issue(path, "not an object");
                None
            }
        }
    }

    /// 配列の項目。無ければ空、型が違えば記録して空。
    fn array<'a>(&mut self, source: &'a Map<String, Value>, key: &str, path: &str) -> &'a [Value] {
        match source.get(key) {
            None | Some(Value::Null) => &[],
            Some(Value::Array(array)) => array,
            Some(_) => {
                self.issue(path, "not an array");
                &[]
            }
        }
    }
}

/// 取り込みの記録。項目があれば、形が崩れていても取り込み済みとして残す。
fn electron_import(root: &Map<String, Value>) -> Option<ElectronImport> {
    match root.get("electron_import") {
        None | Some(Value::Null) => None,
        Some(value) => Some(ElectronImport {
            imported_at: value
                .get("imported_at")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
    }
}

/// 空でない文字列の項目（前後の空白は除く）。
fn text(source: &Map<String, Value>, key: &str) -> Option<String> {
    source
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn github_url(path: &str) -> String {
    format!("https://github.com/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::LanguageSetting;
    use crate::settings::{ReloadInterval, ThemeMode};

    /// serde では読めない（`html_url` の欠け・知らないテーマ・範囲外の間隔）が、アカウントと
    /// リポジトリは取り出せる `settings.json`。
    const BROKEN: &str = r#"{
      "github": {
        "accounts": [
          {
            "id": "id-alice",
            "login": "alice",
            "name": "Alice",
            "expired_at": "2027-01-01T00:00:00.000Z",
            "owners": [
              {
                "login": "org",
                "html_url": "https://github.com/org",
                "repositories": [
                  { "name": "app", "html_url": "https://github.com/org/app" },
                  { "name": "api" }
                ]
              }
            ]
          },
          {
            "id": "id-bob",
            "login": "bob",
            "html_url": "https://github.com/bob",
            "owners": [{ "login": "bob", "repositories": [{ "name": "dotfiles" }] }]
          }
        ]
      },
      "theme": "purple",
      "language": "ja",
      "pull_requests": { "sort_by": "author", "sort_order": "sideways", "reload_interval": 7 },
      "window": { "width": "wide" },
      "ai": { "anthropic": { "enabled": true }, "openai": { "enabled": "yes" } },
      "electron_import": { "imported_at": "2026-12-02T00:00:00.000Z" },
      "future_item": { "anything": true }
    }"#;

    #[test]
    fn the_broken_example_cannot_be_read_by_serde() {
        assert!(serde_json::from_str::<Settings>(BROKEN).is_err());
    }

    #[test]
    fn keeps_accounts_owners_and_repositories() {
        let recovered = recover_settings(BROKEN).unwrap();
        let github = &recovered.settings.github;
        let alice = github.find_account("id-alice").unwrap();
        assert_eq!(alice.login, "alice");
        assert_eq!(alice.name.as_deref(), Some("Alice"));
        assert_eq!(alice.html_url, "https://github.com/alice");
        assert_eq!(
            alice.expired_at.as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
        assert_eq!(
            alice.owners,
            [Owner {
                login: "org".into(),
                html_url: "https://github.com/org".into(),
                avatar_url: None,
                repositories: vec![
                    Repository {
                        name: "app".into(),
                        html_url: "https://github.com/org/app".into()
                    },
                    Repository {
                        name: "api".into(),
                        html_url: "https://github.com/org/api".into()
                    },
                ],
            }]
        );
        let registered: Vec<_> = github
            .all_repositories()
            .into_iter()
            .map(|r| (r.account.login.as_str(), r.repository.name.as_str()))
            .collect();
        assert_eq!(
            registered,
            [("alice", "app"), ("alice", "api"), ("bob", "dotfiles")]
        );
    }

    #[test]
    fn uses_defaults_only_for_unreadable_items() {
        let recovered = recover_settings(BROKEN).unwrap();
        let settings = &recovered.settings;
        assert_eq!(settings.theme, ThemeMode::System);
        // 読める項目は残す
        assert_eq!(settings.language, LanguageSetting::Japanese);
        assert_eq!(settings.pull_requests.sort_by, SortKey::Author);
        assert_eq!(settings.pull_requests.sort_order, SortOrder::Desc);
        assert_eq!(settings.pull_requests.reload_interval, ReloadInterval::Five);
        assert_eq!(settings.window, None);
        // 読める提供元は残し、読めない提供元だけを無効にする
        assert!(settings.ai.anthropic.enabled);
        assert!(!settings.ai.openai.enabled);
        assert_eq!(
            settings.electron_import,
            Some(ElectronImport {
                imported_at: "2026-12-02T00:00:00.000Z".into()
            })
        );
    }

    #[test]
    fn unreadable_language_becomes_system() {
        let recovered = recover_settings(r#"{ "theme": "purple", "language": 5 }"#).unwrap();
        assert_eq!(recovered.settings.language, LanguageSetting::System);
        assert!(
            recovered
                .issues
                .iter()
                .any(|issue| issue.starts_with("language:")),
            "{:?}",
            recovered.issues
        );
    }

    #[test]
    fn records_the_unreadable_items() {
        let issues = recover_settings(BROKEN).unwrap().issues;
        for path in [
            "theme:",
            "pull_requests.sort_order:",
            "pull_requests.reload_interval:",
            "window:",
            "ai.openai:",
        ] {
            assert!(
                issues.iter().any(|issue| issue.starts_with(path)),
                "{path} {issues:?}"
            );
        }
        assert_eq!(issues.len(), 5, "{issues:?}");
    }

    #[test]
    fn readable_settings_are_recovered_as_they_are() {
        let mut settings = Settings::default();
        settings
            .github
            .add_account(
                "id-alice",
                crate::settings::NewAccount {
                    login: "alice".into(),
                    name: None,
                    html_url: "https://github.com/alice".into(),
                    avatar_url: Some("https://avatars.example/alice".into()),
                    expired_at: None,
                },
            )
            .unwrap();
        settings
            .github
            .add_repository(
                "id-alice",
                crate::settings::OwnerInfo {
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
        settings.theme = ThemeMode::Dark;
        settings.pull_requests.reload_interval = ReloadInterval::Fifteen;
        settings.window = Some(WindowState::default());
        settings.ai.openai.enabled = true;
        let json = serde_json::to_string(&settings).unwrap();
        let recovered = recover_settings(&json).unwrap();
        assert_eq!(recovered.settings, settings);
        assert!(recovered.issues.is_empty(), "{:?}", recovered.issues);
    }

    #[test]
    fn skips_accounts_without_id_or_login_and_duplicates() {
        let recovered = recover_settings(
            r#"{"github": {"accounts": [
              {"login": "no-id"},
              {"id": "no-login"},
              {"id": "", "login": "empty-id"},
              "not an account",
              {"id": "a", "login": "alice"},
              {"id": "a", "login": "alice2"},
              {"id": "b", "login": "alice"},
              {"id": "c", "login": "carol"}
            ]}}"#,
        )
        .unwrap();
        let logins: Vec<_> = recovered
            .settings
            .github
            .accounts
            .iter()
            .map(|a| a.login.as_str())
            .collect();
        assert_eq!(logins, ["alice", "carol"]);
        assert_eq!(recovered.issues.len(), 6, "{:?}", recovered.issues);
    }

    #[test]
    fn merges_duplicate_owners_and_skips_unnamed_repositories() {
        let recovered = recover_settings(
            r#"{"github": {"accounts": [{"id": "a", "login": "alice", "owners": [
              {"login": "org", "repositories": [{"name": "app"}, {"html_url": "x"}, {"name": "app"}]},
              {"repositories": [{"name": "lost"}]},
              {"login": "org", "repositories": [{"name": "api"}, {"name": "app"}]},
              {"login": "empty", "repositories": "nope"}
            ]}]}}"#,
        )
        .unwrap();
        let account = recovered.settings.github.find_account("a").unwrap();
        let owners: Vec<_> = account
            .owners
            .iter()
            .map(|owner| {
                (
                    owner.login.as_str(),
                    owner
                        .repositories
                        .iter()
                        .map(|r| r.name.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(owners, [("org", vec!["app", "api"]), ("empty", Vec::new())]);
        assert_eq!(account.owners[1].html_url, "https://github.com/empty");
    }

    #[test]
    fn uses_defaults_for_items_of_the_wrong_type() {
        let recovered = recover_settings(
            r#"{"github": [], "theme": 1, "pull_requests": "fast", "window": 3, "ai": true, "electron_import": null}"#,
        )
        .unwrap();
        assert_eq!(recovered.settings, Settings::default());
        assert_eq!(recovered.issues.len(), 5, "{:?}", recovered.issues);

        let recovered =
            recover_settings(r#"{"github": {"accounts": {"id": "a", "login": "alice"}}}"#).unwrap();
        assert!(recovered.settings.github.accounts.is_empty());
        assert_eq!(recovered.issues, ["github.accounts: not an array"]);
    }

    #[test]
    fn keeps_a_broken_import_record_as_imported() {
        for json in [
            r#"{"electron_import": {}}"#,
            r#"{"electron_import": {"imported_at": 1}}"#,
            r#"{"electron_import": true}"#,
        ] {
            let settings = recover_settings(json).unwrap().settings;
            assert!(settings.is_electron_imported(), "{json}");
        }
    }

    #[test]
    fn rejects_broken_json_and_non_objects() {
        for json in ["", "{", r#"{"github": }"#, "\u{feff}{}"] {
            assert!(
                matches!(recover_settings(json), Err(RecoverError::InvalidJson(_))),
                "{json:?}"
            );
        }
        for json in ["[]", "null", "42"] {
            assert_eq!(
                recover_settings(json),
                Err(RecoverError::NotAnObject),
                "{json:?}"
            );
        }
    }
}
