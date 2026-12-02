//! Electron 版の設定（electron-store の `config.json`）の解釈。
//!
//! 初回の起動で Electron 版の設定を取り込むときに使う。`config.json` の中身を、資格情報の保存場所へ
//! 移す PAT と、`settings.json` へ移す残りの設定に分ける。ファイルを読む・書く・取り込み済みを記録する
//! のは呼び出し側（tell-app）が行う。
//!
//! 手で書き換えられたファイルや前の版のファイルでも取り込めるよう、項目が欠けている・型が違う・値が
//! 範囲外のときは、その項目だけを既定の値にする（ファイル全体を失敗にはしない）。
//!
//! - アカウント: `id` か `login` が無いものは取り込まない。同じ `id` か同じ `login` が続いたら、
//!   最初のものだけを取り込む
//! - PAT: 空（空白だけを含む）か無いときは、アカウントだけを取り込み、
//!   [`ElectronConfig::accounts_without_token`] に入れる（画面で PAT を入れ直してもらう）
//! - オーナー・リポジトリ: `login` / `name` が無いものは取り込まない。同じ名前が続いたら 1 つにまとめる
//! - ウィンドウの位置は取り込まない（Electron と Slint でディスプレイの ID が違い、復元できないため）

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::settings::{
    GithubSettings, NewAccount, Owner, OwnerInfo, PullRequestSettings, ReloadInterval, Repository,
    Settings,
};

/// `config.json` を PAT と残りの設定に分けたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronConfig {
    /// `settings.json` に移す設定。取り込んだ記録（`electron_import`）は呼び出し側が付ける
    pub settings: Settings,
    /// 資格情報の保存場所に移す PAT（`settings` のアカウントの順）
    pub tokens: Vec<AccountToken>,
    /// PAT が無かったアカウントの ID
    pub accounts_without_token: Vec<String>,
}

/// アカウントの PAT。
#[derive(Clone, PartialEq, Eq)]
pub struct AccountToken {
    pub account_id: String,
    pub token: String,
}

// ログなどに PAT が出ないよう、Debug では伏せる
impl fmt::Debug for AccountToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountToken")
            .field("account_id", &self.account_id)
            .field("token", &"***")
            .finish()
    }
}

/// `config.json` を解釈できなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElectronConfigError {
    /// JSON として読めない
    InvalidJson(String),
    /// 一番外側が JSON のオブジェクトでない
    NotAnObject,
}

impl fmt::Display for ElectronConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(f, "config.json is not valid JSON: {message}"),
            Self::NotAnObject => write!(f, "config.json is not a JSON object"),
        }
    }
}

impl std::error::Error for ElectronConfigError {}

/// `config.json` の中身を解釈する。
pub fn parse_electron_config(json: &str) -> Result<ElectronConfig, ElectronConfigError> {
    let root: Value = serde_json::from_str(json)
        .map_err(|error| ElectronConfigError::InvalidJson(error.to_string()))?;
    let root = root.as_object().ok_or(ElectronConfigError::NotAnObject)?;
    let settings = object(root, "settings");

    let mut result = ElectronConfig {
        settings: Settings::default(),
        tokens: Vec::new(),
        accounts_without_token: Vec::new(),
    };

    if let Some(theme) = object(settings, "theme").get("mode").and_then(enum_value) {
        result.settings.theme = theme;
    }
    result.settings.pull_requests = pull_requests(object(settings, "pullRequests"));

    for account in array(object(settings, "github"), "accounts") {
        if let Some(account) = account.as_object() {
            import_account(&mut result, account);
        }
    }

    Ok(result)
}

fn pull_requests(source: &Map<String, Value>) -> PullRequestSettings {
    let mut settings = PullRequestSettings::default();
    if let Some(sort_by) = source.get("sortBy").and_then(enum_value) {
        settings.sort_by = sort_by;
    }
    if let Some(sort_order) = source.get("sortOrder").and_then(enum_value) {
        settings.sort_order = sort_order;
    }
    if let Some(interval) = source
        .get("reloadInterval")
        .and_then(Value::as_u64)
        .and_then(|minutes| u32::try_from(minutes).ok())
        .and_then(|minutes| ReloadInterval::try_from(minutes).ok())
    {
        settings.reload_interval = interval;
    }
    settings
}

fn import_account(result: &mut ElectronConfig, source: &Map<String, Value>) {
    let (Some(id), Some(login)) = (non_empty(source, "id"), non_empty(source, "login")) else {
        return;
    };
    let github: &mut GithubSettings = &mut result.settings.github;
    if github.find_account(&id).is_some() {
        return;
    }
    let new_account = NewAccount {
        html_url: non_empty(source, "htmlUrl").unwrap_or_else(|| github_url(&login)),
        login,
        name: non_empty(source, "name"),
        avatar_url: non_empty(source, "avatarUrl"),
        expired_at: non_empty(source, "expiredAt"),
    };
    // 同じ login が続いたら、最初のものだけを取り込む
    if github.add_account(id.clone(), new_account).is_err() {
        return;
    }

    for owner in array(source, "owners") {
        let Some(owner) = owner.as_object() else {
            continue;
        };
        let Some(owner_login) = non_empty(owner, "login") else {
            continue;
        };
        let owner_info = OwnerInfo {
            html_url: non_empty(owner, "htmlUrl").unwrap_or_else(|| github_url(&owner_login)),
            avatar_url: non_empty(owner, "avatarUrl"),
            login: owner_login,
        };
        let repositories: Vec<Repository> = array(owner, "repositories")
            .iter()
            .filter_map(Value::as_object)
            .filter_map(|repository| {
                let name = non_empty(repository, "name")?;
                Some(Repository {
                    html_url: non_empty(repository, "htmlUrl")
                        .unwrap_or_else(|| github_url(&format!("{}/{name}", owner_info.login))),
                    name,
                })
            })
            .collect();
        // リポジトリの無いオーナーも、Electron 版と同じく残す。同じ login のオーナーが続いたら、
        // 最初のものにリポジトリをまとめる
        let has_owner = github
            .find_account(&id)
            .is_some_and(|account| account.owners.iter().any(|o| o.login == owner_info.login));
        if !has_owner {
            // アカウントは足したばかりなので失敗しない
            let _ = github.upsert_owner(
                &id,
                Owner {
                    login: owner_info.login.clone(),
                    html_url: owner_info.html_url.clone(),
                    avatar_url: owner_info.avatar_url.clone(),
                    repositories: Vec::new(),
                },
            );
        }
        for repository in repositories {
            let _ = github.add_repository(&id, owner_info.clone(), repository);
        }
    }

    match source
        .get("personalAccessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        Some(token) => result.tokens.push(AccountToken {
            account_id: id,
            token: token.to_owned(),
        }),
        None => result.accounts_without_token.push(id),
    }
}

fn github_url(path: &str) -> String {
    format!("https://github.com/{path}")
}

/// オブジェクトの項目のオブジェクト。無いか型が違えば空。
fn object<'a>(source: &'a Map<String, Value>, key: &str) -> &'a Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    source
        .get(key)
        .and_then(Value::as_object)
        .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

/// オブジェクトの項目の配列。無いか型が違えば空。
fn array<'a>(source: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    source
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// 空でない文字列の項目（前後の空白は除く）。
fn non_empty(source: &Map<String, Value>, key: &str) -> Option<String> {
    source
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// 文字列の値を enum にする。知らない値なら無し。
fn enum_value<T: DeserializeOwned>(value: &Value) -> Option<T> {
    value
        .as_str()
        .and_then(|text| serde_json::from_value(Value::String(text.to_owned())).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SortKey, SortOrder, ThemeMode};

    /// Electron 版が書く `config.json` の例。
    const FULL: &str = r#"{
      "settings": {
        "github": {
          "accounts": [
            {
              "id": "6f1c2d4e-0000-4000-8000-000000000001",
              "login": "alice",
              "name": "Alice",
              "htmlUrl": "https://github.com/alice",
              "avatarUrl": "https://avatars.githubusercontent.com/u/1",
              "personalAccessToken": "ghp_alice",
              "expiredAt": "2027-01-01T00:00:00.000Z",
              "owners": [
                {
                  "login": "org",
                  "htmlUrl": "https://github.com/org",
                  "avatarUrl": null,
                  "repositories": [
                    { "name": "app", "htmlUrl": "https://github.com/org/app" },
                    { "name": "api", "htmlUrl": "https://github.com/org/api" }
                  ]
                }
              ]
            },
            {
              "id": "6f1c2d4e-0000-4000-8000-000000000002",
              "login": "bob",
              "name": null,
              "htmlUrl": "https://github.com/bob",
              "avatarUrl": null,
              "personalAccessToken": "github_pat_bob",
              "expiredAt": null,
              "owners": []
            }
          ]
        },
        "theme": { "mode": "dark" },
        "pullRequests": { "sortBy": "author", "sortOrder": "asc", "reloadInterval": 10 }
      },
      "window": {
        "x": 100, "y": 100, "width": 1024, "height": 768,
        "isMaximized": false, "isFullScreen": false,
        "display": { "id": 1, "bounds": { "x": 0, "y": 0, "width": 1440, "height": 900 } }
      }
    }"#;

    const ALICE: &str = "6f1c2d4e-0000-4000-8000-000000000001";
    const BOB: &str = "6f1c2d4e-0000-4000-8000-000000000002";

    fn token(account_id: &str, token: &str) -> AccountToken {
        AccountToken {
            account_id: account_id.to_owned(),
            token: token.to_owned(),
        }
    }

    #[test]
    fn splits_tokens_from_the_other_settings() {
        let config = parse_electron_config(FULL).unwrap();

        assert_eq!(
            config.tokens,
            [token(ALICE, "ghp_alice"), token(BOB, "github_pat_bob")]
        );
        assert!(config.accounts_without_token.is_empty());

        let settings = &config.settings;
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert_eq!(settings.pull_requests.sort_by, SortKey::Author);
        assert_eq!(settings.pull_requests.sort_order, SortOrder::Asc);
        assert_eq!(settings.pull_requests.reload_interval, ReloadInterval::Ten);
        assert_eq!(settings.window, None);
        assert!(!settings.is_electron_imported());

        let alice = settings.github.find_account(ALICE).unwrap();
        assert_eq!(alice.login, "alice");
        assert_eq!(alice.name.as_deref(), Some("Alice"));
        assert_eq!(alice.html_url, "https://github.com/alice");
        assert_eq!(
            alice.avatar_url.as_deref(),
            Some("https://avatars.githubusercontent.com/u/1")
        );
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

        let bob = settings.github.find_account(BOB).unwrap();
        assert_eq!(bob.name, None);
        assert_eq!(bob.expired_at, None);
        assert!(bob.owners.is_empty());
    }

    #[test]
    fn settings_contain_no_tokens() {
        let config = parse_electron_config(FULL).unwrap();
        let json = serde_json::to_string(&config.settings).unwrap();
        assert!(!json.contains("ghp_alice"), "{json}");
        assert!(!json.contains("github_pat_bob"), "{json}");
    }

    #[test]
    fn debug_output_hides_tokens() {
        let config = parse_electron_config(FULL).unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains("ghp_alice"), "{debug}");
        assert!(debug.contains(ALICE), "{debug}");
    }

    #[test]
    fn rejects_broken_json() {
        for json in ["", "{", r#"{"settings": }"#, "not json"] {
            assert!(
                matches!(
                    parse_electron_config(json),
                    Err(ElectronConfigError::InvalidJson(_))
                ),
                "{json:?}"
            );
        }
    }

    #[test]
    fn rejects_json_that_is_not_an_object() {
        for json in ["[]", "null", "42", r#""settings""#] {
            assert_eq!(
                parse_electron_config(json),
                Err(ElectronConfigError::NotAnObject),
                "{json:?}"
            );
        }
    }

    #[test]
    fn uses_defaults_when_items_are_missing() {
        for json in [
            "{}",
            r#"{"settings": {}}"#,
            r#"{"settings": {"github": {}, "theme": {}, "pullRequests": {}}}"#,
            r#"{"settings": {"github": {"accounts": []}}}"#,
        ] {
            let config = parse_electron_config(json).unwrap();
            assert_eq!(config.settings, Settings::default(), "{json}");
            assert!(config.tokens.is_empty(), "{json}");
            assert!(config.accounts_without_token.is_empty(), "{json}");
        }
    }

    #[test]
    fn uses_defaults_for_items_of_the_wrong_type_or_unknown_values() {
        let config = parse_electron_config(
            r#"{"settings": {
              "github": {"accounts": {"id": "x"}},
              "theme": {"mode": "purple"},
              "pullRequests": {"sortBy": 1, "sortOrder": "sideways", "reloadInterval": 7}
            }}"#,
        )
        .unwrap();
        assert_eq!(config.settings, Settings::default());

        let config = parse_electron_config(
            r#"{"settings": {"theme": "dark", "pullRequests": {"reloadInterval": "5"}}}"#,
        )
        .unwrap();
        assert_eq!(config.settings, Settings::default());

        let config =
            parse_electron_config(r#"{"settings": {"pullRequests": {"reloadInterval": -1}}}"#)
                .unwrap();
        assert_eq!(config.settings, Settings::default());
    }

    #[test]
    fn keeps_the_other_pull_request_settings_when_one_is_invalid() {
        let config = parse_electron_config(
            r#"{"settings": {"pullRequests": {"sortBy": "createdAt", "reloadInterval": 99}}}"#,
        )
        .unwrap();
        let pull_requests = config.settings.pull_requests;
        assert_eq!(pull_requests.sort_by, SortKey::CreatedAt);
        assert_eq!(pull_requests.sort_order, SortOrder::Desc);
        assert_eq!(pull_requests.reload_interval, ReloadInterval::Five);
    }

    #[test]
    fn imports_an_account_without_token_when_the_pat_is_empty_or_missing() {
        let config = parse_electron_config(
            r#"{"settings": {"github": {"accounts": [
              {"id": "a", "login": "alice", "htmlUrl": "https://github.com/alice", "personalAccessToken": ""},
              {"id": "b", "login": "bob", "htmlUrl": "https://github.com/bob", "personalAccessToken": "   "},
              {"id": "c", "login": "carol", "htmlUrl": "https://github.com/carol"},
              {"id": "d", "login": "dave", "htmlUrl": "https://github.com/dave", "personalAccessToken": null},
              {"id": "e", "login": "erin", "htmlUrl": "https://github.com/erin", "personalAccessToken": " ghp_erin\n"}
            ]}}}"#,
        )
        .unwrap();
        assert_eq!(config.settings.github.accounts.len(), 5);
        assert_eq!(config.accounts_without_token, ["a", "b", "c", "d"]);
        assert_eq!(config.tokens, [token("e", "ghp_erin")]);
    }

    #[test]
    fn skips_accounts_without_id_or_login() {
        let config = parse_electron_config(
            r#"{"settings": {"github": {"accounts": [
              {"login": "alice", "personalAccessToken": "ghp_1"},
              {"id": "b", "personalAccessToken": "ghp_2"},
              {"id": "", "login": "carol", "personalAccessToken": "ghp_3"},
              {"id": "d", "login": 4, "personalAccessToken": "ghp_4"},
              "not an account",
              {"id": "e", "login": "erin", "personalAccessToken": "ghp_5"}
            ]}}}"#,
        )
        .unwrap();
        let ids: Vec<_> = config
            .settings
            .github
            .accounts
            .iter()
            .map(|account| account.id.as_str())
            .collect();
        assert_eq!(ids, ["e"]);
        assert_eq!(config.tokens, [token("e", "ghp_5")]);
    }

    #[test]
    fn keeps_only_the_first_of_duplicate_accounts() {
        let config = parse_electron_config(
            r#"{"settings": {"github": {"accounts": [
              {"id": "a", "login": "alice", "personalAccessToken": "ghp_first"},
              {"id": "a", "login": "alice2", "personalAccessToken": "ghp_same_id"},
              {"id": "b", "login": "alice", "personalAccessToken": "ghp_same_login"}
            ]}}}"#,
        )
        .unwrap();
        let accounts = &config.settings.github.accounts;
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].login, "alice");
        assert_eq!(config.tokens, [token("a", "ghp_first")]);
        assert!(config.accounts_without_token.is_empty());
    }

    #[test]
    fn fills_missing_urls_and_skips_unnamed_owners_and_repositories() {
        let config = parse_electron_config(
            r#"{"settings": {"github": {"accounts": [
              {"id": "a", "login": "alice", "personalAccessToken": "ghp", "owners": [
                {"login": "org", "repositories": [
                  {"name": "app"},
                  {"htmlUrl": "https://github.com/org/unnamed"},
                  {"name": "app", "htmlUrl": "https://github.com/org/app-duplicate"},
                  {"name": "api", "htmlUrl": "https://github.com/org/api"}
                ]},
                {"htmlUrl": "https://github.com/no-login", "repositories": [{"name": "x"}]},
                {"login": "empty"},
                {"login": "org", "repositories": [{"name": "more"}]},
                {"login": "org", "repositories": []}
              ]}
            ]}}}"#,
        )
        .unwrap();
        let account = config.settings.github.find_account("a").unwrap();
        assert_eq!(account.html_url, "https://github.com/alice");
        assert_eq!(account.name, None);
        assert_eq!(account.expired_at, None);
        let owners: Vec<_> = account
            .owners
            .iter()
            .map(|owner| {
                (
                    owner.login.as_str(),
                    owner.html_url.as_str(),
                    owner
                        .repositories
                        .iter()
                        .map(|repository| (repository.name.as_str(), repository.html_url.as_str()))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            owners,
            [
                (
                    "org",
                    "https://github.com/org",
                    vec![
                        ("app", "https://github.com/org/app"),
                        ("api", "https://github.com/org/api"),
                        ("more", "https://github.com/org/more"),
                    ]
                ),
                ("empty", "https://github.com/empty", vec![]),
            ]
        );
    }

    #[test]
    fn ignores_unknown_items() {
        let config = parse_electron_config(
            r#"{"__internal__": {"migrations": {"version": "0.2.2"}}, "settings": {"theme": {"mode": "light", "extra": 1}}, "other": true}"#,
        )
        .unwrap();
        assert_eq!(config.settings.theme, ThemeMode::Light);
    }
}
