//! 設定（`settings.json`）のモデルと操作。
//!
//! Electron 版の electron-store の設定（`src/main/models/store/`）と、その操作
//! （`StoreSettingsGithubRepository` / `SettingsService`）を移したもの。PAT はここに持たず、OS の
//! 資格情報の保存場所に、アカウントの ID をキーにして置く（tell-app）。
//!
//! GitHub の API で確かめる処理（PAT からアカウントを取る、有効期限を取る）は呼び出し側で行い、その
//! 結果をここの操作に渡す。ファイルの読み書きも呼び出し側で行う。
//!
//! 読み込むときは、項目が無くても既定の値で補う（版を上げて項目を足しても、前の版の `settings.json`
//! を読めるようにするため）。

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ai::AiSettings;
use crate::language::LanguageSetting;
use crate::window_state::WindowState;

/// `settings.json` の中身。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub github: GithubSettings,
    pub theme: ThemeMode,
    /// 画面の言語（#132）。無ければ System（OS の言語に従う）
    pub language: LanguageSetting,
    pub pull_requests: PullRequestSettings,
    /// AI の API の有効 / 無効（#159）。API キーは資格情報の保存場所に置き、ここには入れない
    pub ai: AiSettings,
    /// メインウィンドウの位置とサイズ。まだ保存していなければ無い
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    /// Electron 版の設定を取り込んだ記録。取り込んでいなければ無い
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electron_import: Option<ElectronImport>,
}

impl Settings {
    /// Electron 版の設定を取り込み済みか。
    pub fn is_electron_imported(&self) -> bool {
        self.electron_import.is_some()
    }
}

/// Electron 版の設定を取り込んだ記録。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElectronImport {
    /// 取り込んだ日時（ISO 8601）。呼び出し側が決めて渡す
    pub imported_at: String,
}

/// テーマ。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    /// OS の設定に従う
    #[default]
    System,
}

/// PR の一覧の並べ替えと、自動の更新の間隔。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestSettings {
    pub sort_by: SortKey,
    pub sort_order: SortOrder,
    pub reload_interval: ReloadInterval,
}

/// 並べ替えの項目。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    CreatedAt,
    #[default]
    UpdatedAt,
    Author,
}

/// 並べ替えの向き。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
    Asc,
    #[default]
    Desc,
}

/// 自動の更新の間隔（分）。選べるのは 1・3・5・10・15 分。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub enum ReloadInterval {
    One,
    Three,
    #[default]
    Five,
    Ten,
    Fifteen,
}

impl ReloadInterval {
    /// 選べる間隔のすべて（短い順）。
    pub const ALL: [Self; 5] = [Self::One, Self::Three, Self::Five, Self::Ten, Self::Fifteen];

    /// 分。
    pub const fn minutes(self) -> u32 {
        match self {
            Self::One => 1,
            Self::Three => 3,
            Self::Five => 5,
            Self::Ten => 10,
            Self::Fifteen => 15,
        }
    }

    /// 選択肢（[`Self::ALL`]）の中の位置。設定の画面のセレクトで使う。
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|interval| *interval == self)
            .expect("ALL has every interval")
    }

    /// 選択肢の位置から間隔を引く。範囲外なら `None`。
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

impl From<ReloadInterval> for u32 {
    fn from(interval: ReloadInterval) -> Self {
        interval.minutes()
    }
}

impl TryFrom<u32> for ReloadInterval {
    type Error = String;

    fn try_from(minutes: u32) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|interval| interval.minutes() == minutes)
            .ok_or_else(|| format!("unsupported reload interval: {minutes} minutes"))
    }
}

/// GitHub のアカウントの一覧（アカウント → オーナー → リポジトリ）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GithubSettings {
    pub accounts: Vec<Account>,
}

/// 登録した GitHub のアカウント。PAT は持たない（資格情報の保存場所に `id` をキーにして置く）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// tell が付けた ID（UUID）
    pub id: String,
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    /// PAT の有効期限（ISO 8601）。期限の無い PAT なら無い
    #[serde(default)]
    pub expired_at: Option<String>,
    #[serde(default)]
    pub owners: Vec<Owner>,
}

/// 監視するリポジトリの持ち主（ユーザーか組織）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub login: String,
    pub html_url: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub repositories: Vec<Repository>,
}

/// 監視するリポジトリ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub name: String,
    pub html_url: String,
}

/// 新しく登録するアカウント（PAT から GitHub の API で取った値）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub login: String,
    pub name: Option<String>,
    pub html_url: String,
    pub avatar_url: Option<String>,
    pub expired_at: Option<String>,
}

/// リポジトリを足すときの、オーナーの情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerInfo {
    pub login: String,
    pub html_url: String,
    pub avatar_url: Option<String>,
}

/// 登録したリポジトリを、アカウントとオーナーと組にしたもの（[`GithubSettings::all_repositories`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisteredRepository<'a> {
    pub account: &'a Account,
    pub owner: &'a Owner,
    pub repository: &'a Repository,
}

/// 設定の操作の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    /// 同じ login のアカウントが登録済み
    AccountAlreadyRegistered { login: String },
    /// アカウントが見つからない
    AccountNotFound { id: String },
    /// 新しい PAT が、別のアカウントのもの
    TokenBelongsToDifferentAccount { expected: String, actual: String },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountAlreadyRegistered { login } => write!(
                f,
                "GitHub account '{login}' is already registered. Please use a different account or update the existing one."
            ),
            Self::AccountNotFound { id } => write!(f, "GitHub account with id '{id}' not found"),
            Self::TokenBelongsToDifferentAccount { expected, actual } => write!(
                f,
                "Token belongs to a different account '{actual}'. Expected '{expected}'."
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

impl GithubSettings {
    /// ID でアカウントを探す。
    pub fn find_account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.id == id)
    }

    /// login でアカウントを探す。
    pub fn find_account_by_login(&self, login: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.login == login)
    }

    fn account_mut(&mut self, id: &str) -> Result<&mut Account, SettingsError> {
        self.accounts
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or_else(|| SettingsError::AccountNotFound { id: id.to_owned() })
    }

    /// アカウントを登録する。`id` は呼び出し側が作った UUID。
    ///
    /// 同じ login のアカウントがあれば登録しない。
    pub fn add_account(
        &mut self,
        id: impl Into<String>,
        account: NewAccount,
    ) -> Result<&Account, SettingsError> {
        if self.find_account_by_login(&account.login).is_some() {
            return Err(SettingsError::AccountAlreadyRegistered {
                login: account.login,
            });
        }
        self.accounts.push(Account {
            id: id.into(),
            login: account.login,
            name: account.name,
            html_url: account.html_url,
            avatar_url: account.avatar_url,
            expired_at: account.expired_at,
            owners: Vec::new(),
        });
        Ok(self.accounts.last().expect("pushed above"))
    }

    /// PAT を替えたアカウントの、有効期限を更新する。オーナーとリポジトリはそのまま残す。
    ///
    /// `token_login` は、新しい PAT で GitHub の API から取った login。登録したアカウントと違えば
    /// 更新しない（PAT の保存も呼び出し側でやめる）。
    pub fn update_account_token(
        &mut self,
        id: &str,
        token_login: &str,
        expired_at: Option<String>,
    ) -> Result<&Account, SettingsError> {
        let account = self.account_mut(id)?;
        if account.login != token_login {
            return Err(SettingsError::TokenBelongsToDifferentAccount {
                expected: account.login.clone(),
                actual: token_login.to_owned(),
            });
        }
        account.expired_at = expired_at;
        Ok(account)
    }

    /// アカウントを、オーナーとリポジトリごと消す。
    pub fn delete_account(&mut self, id: &str) -> Result<Account, SettingsError> {
        let index = self
            .accounts
            .iter()
            .position(|account| account.id == id)
            .ok_or_else(|| SettingsError::AccountNotFound { id: id.to_owned() })?;
        Ok(self.accounts.remove(index))
    }

    /// オーナーを足す。同じ login のオーナーがあれば、渡した値で置き換える（リポジトリも置き換わる）。
    pub fn upsert_owner(
        &mut self,
        account_id: &str,
        owner: Owner,
    ) -> Result<&Owner, SettingsError> {
        let account = self.account_mut(account_id)?;
        let index = match account
            .owners
            .iter()
            .position(|existing| existing.login == owner.login)
        {
            Some(index) => {
                account.owners[index] = owner;
                index
            }
            None => {
                account.owners.push(owner);
                account.owners.len() - 1
            }
        };
        Ok(&account.owners[index])
    }

    /// 監視するリポジトリを足す。オーナーが無ければ作る。
    ///
    /// 同じ名前のリポジトリが登録済みなら、足さずに登録済みのものを返す。
    pub fn add_repository(
        &mut self,
        account_id: &str,
        owner: OwnerInfo,
        repository: Repository,
    ) -> Result<&Repository, SettingsError> {
        let account = self.account_mut(account_id)?;
        let owner_index = match account
            .owners
            .iter()
            .position(|existing| existing.login == owner.login)
        {
            Some(index) => index,
            None => {
                account.owners.push(Owner {
                    login: owner.login,
                    html_url: owner.html_url,
                    avatar_url: owner.avatar_url,
                    repositories: Vec::new(),
                });
                account.owners.len() - 1
            }
        };
        let repositories = &mut account.owners[owner_index].repositories;
        let repository_index = match repositories
            .iter()
            .position(|existing| existing.name == repository.name)
        {
            Some(index) => index,
            None => {
                repositories.push(repository);
                repositories.len() - 1
            }
        };
        Ok(&repositories[repository_index])
    }

    /// 監視するリポジトリを外す。オーナーやリポジトリが無ければ何もしない。
    ///
    /// リポジトリが無くなったオーナーも残す（Electron 版と同じ）。
    pub fn remove_repository(
        &mut self,
        account_id: &str,
        owner_login: &str,
        repository_name: &str,
    ) -> Result<(), SettingsError> {
        let account = self.account_mut(account_id)?;
        if let Some(owner) = account
            .owners
            .iter_mut()
            .find(|owner| owner.login == owner_login)
        {
            owner
                .repositories
                .retain(|repository| repository.name != repository_name);
        }
        Ok(())
    }

    /// アカウントのオーナーの、監視するリポジトリ。オーナーが無ければ空。
    pub fn repositories(
        &self,
        account_id: &str,
        owner_login: &str,
    ) -> Result<&[Repository], SettingsError> {
        let account =
            self.find_account(account_id)
                .ok_or_else(|| SettingsError::AccountNotFound {
                    id: account_id.to_owned(),
                })?;
        Ok(account
            .owners
            .iter()
            .find(|owner| owner.login == owner_login)
            .map_or(&[][..], |owner| owner.repositories.as_slice()))
    }

    /// すべてのアカウントの、監視するリポジトリ（アカウント・オーナー・リポジトリの登録順）。
    pub fn all_repositories(&self) -> Vec<RegisteredRepository<'_>> {
        self.accounts
            .iter()
            .flat_map(|account| {
                account.owners.iter().flat_map(move |owner| {
                    owner
                        .repositories
                        .iter()
                        .map(move |repository| RegisteredRepository {
                            account,
                            owner,
                            repository,
                        })
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_account(login: &str) -> NewAccount {
        NewAccount {
            login: login.to_owned(),
            name: Some(format!("{login} name")),
            html_url: format!("https://github.com/{login}"),
            avatar_url: None,
            expired_at: Some("2027-01-01T00:00:00.000Z".to_owned()),
        }
    }

    fn owner_info(login: &str) -> OwnerInfo {
        OwnerInfo {
            login: login.to_owned(),
            html_url: format!("https://github.com/{login}"),
            avatar_url: Some(format!("https://avatars.example/{login}")),
        }
    }

    fn repository(owner: &str, name: &str) -> Repository {
        Repository {
            name: name.to_owned(),
            html_url: format!("https://github.com/{owner}/{name}"),
        }
    }

    fn with_account() -> GithubSettings {
        let mut github = GithubSettings::default();
        github
            .add_account("id-alice", new_account("alice"))
            .unwrap();
        github
    }

    #[test]
    fn adds_an_account_without_owners() {
        let mut github = GithubSettings::default();
        let account = github
            .add_account("id-alice", new_account("alice"))
            .unwrap();
        assert_eq!(account.id, "id-alice");
        assert_eq!(account.login, "alice");
        assert_eq!(account.name.as_deref(), Some("alice name"));
        assert_eq!(
            account.expired_at.as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
        assert!(account.owners.is_empty());
        assert_eq!(github.find_account("id-alice").unwrap().login, "alice");
        assert_eq!(
            github.find_account_by_login("alice").unwrap().id,
            "id-alice"
        );
    }

    #[test]
    fn rejects_an_account_with_the_same_login() {
        let mut github = with_account();
        let error = github
            .add_account("id-2", new_account("alice"))
            .unwrap_err();
        assert_eq!(
            error,
            SettingsError::AccountAlreadyRegistered {
                login: "alice".into()
            }
        );
        assert_eq!(github.accounts.len(), 1);
    }

    #[test]
    fn adds_accounts_with_different_logins() {
        let mut github = with_account();
        github.add_account("id-bob", new_account("bob")).unwrap();
        let logins: Vec<_> = github.accounts.iter().map(|a| a.login.as_str()).collect();
        assert_eq!(logins, ["alice", "bob"]);
    }

    #[test]
    fn updates_the_token_expiration_and_keeps_repositories() {
        let mut github = with_account();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        let account = github
            .update_account_token("id-alice", "alice", None)
            .unwrap();
        assert_eq!(account.expired_at, None);
        assert_eq!(account.owners.len(), 1);
        assert_eq!(account.owners[0].repositories, [repository("org", "app")]);
    }

    #[test]
    fn rejects_a_token_of_another_account() {
        let mut github = with_account();
        let error = github
            .update_account_token("id-alice", "bob", None)
            .unwrap_err();
        assert_eq!(
            error,
            SettingsError::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            }
        );
        assert_eq!(
            github
                .find_account("id-alice")
                .unwrap()
                .expired_at
                .as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
    }

    #[test]
    fn rejects_a_token_update_for_an_unknown_account() {
        let mut github = with_account();
        assert_eq!(
            github.update_account_token("missing", "alice", None),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn deletes_an_account_with_its_owners() {
        let mut github = with_account();
        github.add_account("id-bob", new_account("bob")).unwrap();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        let deleted = github.delete_account("id-alice").unwrap();
        assert_eq!(deleted.login, "alice");
        assert!(github.find_account("id-alice").is_none());
        assert_eq!(github.accounts.len(), 1);
        assert!(github.all_repositories().is_empty());
        // 消したあとは同じ login で登録し直せる
        github.add_account("id-3", new_account("alice")).unwrap();
    }

    #[test]
    fn rejects_deleting_an_unknown_account() {
        let mut github = with_account();
        assert_eq!(
            github.delete_account("missing"),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
        assert_eq!(github.accounts.len(), 1);
    }

    #[test]
    fn upsert_owner_adds_a_new_owner() {
        let mut github = with_account();
        let owner = Owner {
            login: "org".into(),
            html_url: "https://github.com/org".into(),
            avatar_url: None,
            repositories: vec![repository("org", "app")],
        };
        assert_eq!(
            github.upsert_owner("id-alice", owner.clone()).unwrap(),
            &owner
        );
        assert_eq!(github.find_account("id-alice").unwrap().owners, [owner]);
    }

    #[test]
    fn upsert_owner_replaces_an_owner_with_the_same_login() {
        let mut github = with_account();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        github
            .add_repository("id-alice", owner_info("other"), repository("other", "x"))
            .unwrap();
        let updated = Owner {
            login: "org".into(),
            html_url: "https://github.com/org-renamed".into(),
            avatar_url: None,
            repositories: Vec::new(),
        };
        github.upsert_owner("id-alice", updated.clone()).unwrap();
        let owners = &github.find_account("id-alice").unwrap().owners;
        assert_eq!(owners.len(), 2);
        // 位置は変えない
        assert_eq!(owners[0], updated);
        assert_eq!(owners[1].login, "other");
    }

    #[test]
    fn upsert_owner_rejects_an_unknown_account() {
        let mut github = with_account();
        let owner = Owner {
            login: "org".into(),
            html_url: "https://github.com/org".into(),
            avatar_url: None,
            repositories: Vec::new(),
        };
        assert_eq!(
            github.upsert_owner("missing", owner),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn add_repository_creates_the_owner() {
        let mut github = with_account();
        let added = github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        assert_eq!(added, &repository("org", "app"));
        let owners = &github.find_account("id-alice").unwrap().owners;
        assert_eq!(
            owners,
            &[Owner {
                login: "org".into(),
                html_url: "https://github.com/org".into(),
                avatar_url: Some("https://avatars.example/org".into()),
                repositories: vec![repository("org", "app")],
            }]
        );
    }

    #[test]
    fn add_repository_keeps_the_existing_owner() {
        let mut github = with_account();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        // 2 回目のオーナーの情報では上書きしない
        let changed = OwnerInfo {
            html_url: "https://github.com/changed".into(),
            ..owner_info("org")
        };
        github
            .add_repository("id-alice", changed, repository("org", "api"))
            .unwrap();
        let owners = &github.find_account("id-alice").unwrap().owners;
        assert_eq!(owners.len(), 1);
        assert_eq!(owners[0].html_url, "https://github.com/org");
        assert_eq!(
            owners[0].repositories,
            [repository("org", "app"), repository("org", "api")]
        );
    }

    #[test]
    fn add_repository_returns_the_existing_repository_for_the_same_name() {
        let mut github = with_account();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        let duplicate = Repository {
            name: "app".into(),
            html_url: "https://example.com/other".into(),
        };
        let returned = github
            .add_repository("id-alice", owner_info("org"), duplicate)
            .unwrap();
        assert_eq!(returned, &repository("org", "app"));
        assert_eq!(github.repositories("id-alice", "org").unwrap().len(), 1);
    }

    #[test]
    fn add_repository_rejects_an_unknown_account() {
        let mut github = with_account();
        assert_eq!(
            github.add_repository("missing", owner_info("org"), repository("org", "app")),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn remove_repository_keeps_the_others_and_the_owner() {
        let mut github = with_account();
        for name in ["app", "api"] {
            github
                .add_repository("id-alice", owner_info("org"), repository("org", name))
                .unwrap();
        }
        github.remove_repository("id-alice", "org", "app").unwrap();
        assert_eq!(
            github.repositories("id-alice", "org").unwrap(),
            [repository("org", "api")]
        );
        github.remove_repository("id-alice", "org", "api").unwrap();
        assert!(github.repositories("id-alice", "org").unwrap().is_empty());
        assert_eq!(github.find_account("id-alice").unwrap().owners.len(), 1);
    }

    #[test]
    fn remove_repository_ignores_unknown_owner_or_repository() {
        let mut github = with_account();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        let before = github.clone();
        github
            .remove_repository("id-alice", "nobody", "app")
            .unwrap();
        github
            .remove_repository("id-alice", "org", "missing")
            .unwrap();
        assert_eq!(github, before);
    }

    #[test]
    fn remove_repository_rejects_an_unknown_account() {
        let mut github = with_account();
        assert_eq!(
            github.remove_repository("missing", "org", "app"),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn repositories_are_empty_for_an_unknown_owner() {
        let github = with_account();
        assert!(github.repositories("id-alice", "org").unwrap().is_empty());
        assert_eq!(
            github.repositories("missing", "org"),
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
    }

    #[test]
    fn lists_all_repositories_in_registration_order() {
        let mut github = with_account();
        github.add_account("id-bob", new_account("bob")).unwrap();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();
        github
            .add_repository("id-bob", owner_info("bob"), repository("bob", "dotfiles"))
            .unwrap();
        github
            .add_repository("id-alice", owner_info("alice"), repository("alice", "blog"))
            .unwrap();
        github
            .add_repository("id-alice", owner_info("org"), repository("org", "api"))
            .unwrap();
        // 同じ名前のリポジトリでも、別のアカウントのものは別に数える
        github
            .add_repository("id-bob", owner_info("org"), repository("org", "app"))
            .unwrap();

        let listed: Vec<_> = github
            .all_repositories()
            .into_iter()
            .map(|r| {
                (
                    r.account.id.as_str(),
                    r.owner.login.as_str(),
                    r.repository.name.as_str(),
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                ("id-alice", "org", "app"),
                ("id-alice", "org", "api"),
                ("id-alice", "alice", "blog"),
                ("id-bob", "bob", "dotfiles"),
                ("id-bob", "org", "app"),
            ]
        );
    }

    #[test]
    fn lists_no_repositories_without_accounts() {
        assert!(GithubSettings::default().all_repositories().is_empty());
    }

    #[test]
    fn errors_have_the_same_messages_as_the_electron_version() {
        assert_eq!(
            SettingsError::AccountAlreadyRegistered {
                login: "alice".into()
            }
            .to_string(),
            "GitHub account 'alice' is already registered. Please use a different account or update the existing one."
        );
        assert_eq!(
            SettingsError::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            }
            .to_string(),
            "Token belongs to a different account 'bob'. Expected 'alice'."
        );
    }

    // settings.json の形

    #[test]
    fn defaults_match_the_electron_version() {
        let settings = Settings::default();
        assert!(settings.github.accounts.is_empty());
        assert_eq!(settings.theme, ThemeMode::System);
        assert_eq!(settings.language, LanguageSetting::System);
        assert_eq!(settings.pull_requests.sort_by, SortKey::UpdatedAt);
        assert_eq!(settings.pull_requests.sort_order, SortOrder::Desc);
        assert_eq!(settings.pull_requests.reload_interval.minutes(), 5);
        assert_eq!(settings.window, None);
        assert!(!settings.is_electron_imported());
    }

    #[test]
    fn reads_an_empty_object_as_defaults() {
        assert_eq!(
            serde_json::from_str::<Settings>("{}").unwrap(),
            Settings::default()
        );
        let partial: Settings =
            serde_json::from_str(r#"{"pull_requests":{"sort_order":"asc"}}"#).unwrap();
        assert_eq!(partial.pull_requests.sort_order, SortOrder::Asc);
        assert_eq!(partial.pull_requests.sort_by, SortKey::UpdatedAt);
    }

    #[test]
    fn round_trips_through_json_without_tokens() {
        let mut settings = Settings {
            theme: ThemeMode::Dark,
            language: LanguageSetting::Japanese,
            pull_requests: PullRequestSettings {
                sort_by: SortKey::Author,
                sort_order: SortOrder::Asc,
                reload_interval: ReloadInterval::Fifteen,
            },
            window: Some(WindowState::default()),
            electron_import: Some(ElectronImport {
                imported_at: "2026-12-02T00:00:00Z".into(),
            }),
            ..Settings::default()
        };
        settings
            .github
            .add_account("id-alice", new_account("alice"))
            .unwrap();
        settings
            .github
            .add_repository("id-alice", owner_info("org"), repository("org", "app"))
            .unwrap();

        let json = serde_json::to_string_pretty(&settings).unwrap();
        assert!(!json.to_lowercase().contains("token"), "{json}");
        assert!(json.contains(r#""theme": "dark""#), "{json}");
        assert!(json.contains(r#""language": "ja""#), "{json}");
        assert!(json.contains(r#""sort_by": "author""#), "{json}");
        assert!(json.contains(r#""reload_interval": 15"#), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        assert!(settings.is_electron_imported());
    }

    #[test]
    fn reload_interval_accepts_only_supported_minutes() {
        for interval in ReloadInterval::ALL {
            assert_eq!(ReloadInterval::try_from(interval.minutes()), Ok(interval));
        }
        for minutes in [0, 2, 4, 30] {
            assert!(ReloadInterval::try_from(minutes).is_err(), "{minutes}");
        }
        assert!(serde_json::from_str::<PullRequestSettings>(r#"{"reload_interval":7}"#).is_err());
    }

    #[test]
    fn reload_interval_choices_are_in_the_electron_order() {
        let minutes: Vec<_> = ReloadInterval::ALL.iter().map(|i| i.minutes()).collect();
        assert_eq!(minutes, [1, 3, 5, 10, 15]);
        for (index, interval) in ReloadInterval::ALL.into_iter().enumerate() {
            assert_eq!(interval.index(), index);
            assert_eq!(ReloadInterval::from_index(index), Some(interval));
        }
        // 既定の 5 分は 3 番目
        assert_eq!(ReloadInterval::default().index(), 2);
        assert_eq!(ReloadInterval::from_index(5), None);
        assert_eq!(ReloadInterval::from_index(usize::MAX), None);
    }
}
