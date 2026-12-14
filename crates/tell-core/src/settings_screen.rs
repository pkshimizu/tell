//! 設定の画面（General / GitHub / AI）のロジック。AI の API キーの入力欄の状態は [`crate::ai`] にある。
//!
//! Electron 版の `src/renderer/routes/settings/` と `src/renderer/features/settings/` のうち、画面に
//! 依存しない判断（入力の確かめ、知らせる内容、リポジトリの選択ダイアログの状態、有効期限の表示）を
//! 移したもの。通信・資格情報・保存は tell-app で行い、その結果をここに渡す。

use crate::ai::{AiKeyError, AiProvider};
use crate::github::{self, GitHubError, OtherError};
use crate::language::Language;
use crate::pull_request_list::{Timestamp, format_date_time, parse_timestamp};
use crate::pull_request_priority::AssessmentError;
use crate::settings::{Account, GithubSettings, OwnerInfo, Repository, SettingsError};

/// 入力された PAT を確かめる。前後の空白を除き、空なら `None`（Electron 版の yup の `required()`）。
pub fn normalize_token(input: &str) -> Option<&str> {
    let token = input.trim();
    (!token.is_empty()).then_some(token)
}

/// 設定の画面からトーストで知らせる内容。文言は画面の側で作る（翻訳のため）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsNotice {
    /// アカウントを登録した
    AccountRegistered { login: String, name: Option<String> },
    /// PAT を更新した
    TokenUpdated { login: String },
    /// アカウントを消した
    AccountDeleted { login: String },
    /// 同じ login のアカウントが登録済み
    AccountAlreadyRegistered { login: String },
    /// 新しい PAT が別のアカウントのもの
    TokenBelongsToDifferentAccount { expected: String, actual: String },
    /// アカウントが見つからない（画面を開いている間に消えたなど）
    AccountNotFound { id: String },
    /// GitHub の API のエラー
    GitHub(GitHubError),
    /// 資格情報の保存場所を使えなかった
    CredentialFailed { detail: String },
    /// 設定を保存できなかった（次の起動で残らない）。`detail` は失敗の説明。保存が止まっていて
    /// 保存しなかったときは空
    SettingsNotSaved { detail: String },
    /// AI の API キーを確かめて保存した
    AiKeySaved { provider: AiProvider },
    /// AI の API キーを消した
    AiKeyDeleted { provider: AiProvider },
    /// AI の API キーを保存したが、一時的な失敗（429・5xx・通信の失敗など）で確かめられなかった
    AiKeySavedUnverified {
        provider: AiProvider,
        error: AiKeyError,
    },
    /// AI の API キーを提供元に拒まれた（401 / 403。保存しない）
    AiKeyRejected {
        provider: AiProvider,
        error: AiKeyError,
    },
    /// AI で PR の緊急度・優先度を判定できなかった（#161。一覧はそのまま使える）
    AiAssessmentFailed {
        provider: AiProvider,
        error: AssessmentError,
    },
}

impl SettingsNotice {
    /// 成功の知らせか（トーストの色を決める）。
    pub fn is_success(&self) -> bool {
        matches!(
            self,
            Self::AccountRegistered { .. }
                | Self::TokenUpdated { .. }
                | Self::AccountDeleted { .. }
                | Self::AiKeySaved { .. }
                | Self::AiKeyDeleted { .. }
        )
    }
}

impl From<SettingsError> for SettingsNotice {
    fn from(error: SettingsError) -> Self {
        match error {
            SettingsError::AccountAlreadyRegistered { login } => {
                Self::AccountAlreadyRegistered { login }
            }
            SettingsError::AccountNotFound { id } => Self::AccountNotFound { id },
            SettingsError::TokenBelongsToDifferentAccount { expected, actual } => {
                Self::TokenBelongsToDifferentAccount { expected, actual }
            }
        }
    }
}

impl From<GitHubError> for SettingsNotice {
    fn from(error: GitHubError) -> Self {
        Self::GitHub(error)
    }
}

/// [`OtherError`] を、トーストに添える短い説明にする。
pub fn other_error_detail(error: &OtherError) -> String {
    match error {
        OtherError::Http {
            status,
            message: Some(message),
        } => format!("{message} (HTTP {status})"),
        OtherError::Http {
            status,
            message: None,
        } => format!("HTTP {status}"),
        OtherError::GraphQl { errors } => errors.clone(),
        OtherError::InvalidResponse { detail } | OtherError::Network { detail } => detail.clone(),
    }
}

/// PAT の有効期限の表示（書式は言語ごと。[`format_date_time`]）。期限が無ければ `None`（画面では
/// 「No expires」）。
///
/// `utc_offset_of` は、その時刻のローカルのタイムゾーンの UTC からの差（秒）を返す。読めない日時は
/// そのまま出す。
pub fn format_expiration(
    expired_at: Option<&str>,
    utc_offset_of: impl Fn(Timestamp) -> i32,
    language: Language,
) -> Option<String> {
    let text = expired_at?;
    Some(match parse_timestamp(text) {
        Some(timestamp) => format_date_time(timestamp, utc_offset_of(timestamp), language),
        None => text.to_owned(),
    })
}

/// 開発版の Debug の画面の「長い名前のアカウントの見本を出す」で足す、見本のアカウントの ID の頭。
/// 本物のアカウントの ID は UUID なので重ならない。
const SAMPLE_ACCOUNT_ID_PREFIX: &str = "debug-sample-";

/// 見本のアカウント（ログイン名 20 文字と、日本語の全角 20 文字・英語 20 文字の名前）。最小の幅でも
/// 省略されずに読めるかを確かめるための、表示だけのもの。設定にも資格情報の保存場所にも入れない。
///
/// プロフィールの URL は空にし、ログイン名のリンクを押しても外部を開かないようにする。有効期限には
/// 日付と時刻が出るようにする。
pub fn sample_accounts() -> Vec<Account> {
    let sample = |suffix: &str, login: &str, name: &str| Account {
        id: format!("{SAMPLE_ACCOUNT_ID_PREFIX}{suffix}"),
        login: login.to_owned(),
        name: Some(name.to_owned()),
        html_url: String::new(),
        avatar_url: None,
        expired_at: Some("2026-01-31T03:00:00.000Z".to_owned()),
        owners: Vec::new(),
    };
    vec![
        sample(
            "japanese",
            "sample-login-name-ja",
            "山田太郎の長い名前のアカウントの見本です",
        ),
        sample("english", "sample-login-name-en", "Long Sample Name Wxy"),
    ]
}

/// 見本のアカウント（[`sample_accounts`]）の ID か。見本の行の操作は、本物の設定も外部も変えない。
pub fn is_sample_account(id: &str) -> bool {
    id.starts_with(SAMPLE_ACCOUNT_ID_PREFIX)
}

/// アカウントの行の操作（PAT の更新・削除・リポジトリの選択）で、ダイアログをどう開くか。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountDialogTarget {
    /// 見本のアカウントの行。本物の設定も外部も変えないので、ダイアログを開かない（何もしない）
    Sample,
    /// 設定に無いアカウント（知らせて、ダイアログを開かない）
    NotFound,
    /// 設定にあるアカウント。このアカウントのダイアログを開く
    Account(Account),
}

/// `account_id` の行の操作で開くダイアログの対象を決める。
pub fn account_dialog_target(github: &GithubSettings, account_id: &str) -> AccountDialogTarget {
    if is_sample_account(account_id) {
        return AccountDialogTarget::Sample;
    }
    match github.find_account(account_id) {
        Some(account) => AccountDialogTarget::Account(account.clone()),
        None => AccountDialogTarget::NotFound,
    }
}

/// 設定の GitHub のアカウントの一覧に並べるアカウント。登録してあるアカウントの後ろに、
/// `show_samples` なら見本のアカウントを足す。
pub fn listed_accounts(github: &GithubSettings, show_samples: bool) -> Vec<Account> {
    let mut accounts = github.accounts.clone();
    if show_samples {
        accounts.extend(sample_accounts());
    }
    accounts
}

/// リポジトリの一覧をどこから取るか（Electron 版の `GitHubService.getRepositories`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositorySource {
    /// アカウント自身のリポジトリ（`GET /user/repos`）
    User,
    /// 組織のリポジトリ（`GET /orgs/{login}/repos`）
    Organization { login: String },
}

/// リポジトリの一覧を取る依頼。`request` は結果を返すときに渡す（古い結果を捨てるため）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryRequest {
    pub request: u64,
    pub source: RepositorySource,
}

/// リポジトリの選択ダイアログの、一覧の部分の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerStatus {
    /// オーナーを選んでいない（「Select an organization to view repositories」）
    SelectOwner,
    /// 一覧を取っている
    Loading,
    /// オーナーにリポジトリが無い（「No repositories found」）
    Empty,
    /// 一覧を出す
    List,
}

/// ダイアログの一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRow {
    pub name: String,
    pub html_url: String,
    /// 登録済みか（ボタンを Remove にする）
    pub registered: bool,
}

/// Add / Remove のボタンを押したときに行うこと。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerToggle {
    Add {
        owner: OwnerInfo,
        repository: Repository,
    },
    Remove {
        owner_login: String,
        repository_name: String,
    },
}

/// リポジトリの選択ダイアログ（Electron 版の `GitHubRepositorySelectDialog`）の状態。
///
/// オーナーの選択肢は、アカウント自身を先頭に、所属する組織を続ける。オーナーを選ぶと一覧を取り直し、
/// 名前で絞り込み、行ごとに Add / Remove を切り替える。オーナーを続けて選び直したときに、古い一覧が
/// あとから届いても捨てる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryPicker {
    account_id: String,
    account_login: String,
    owners: Vec<OwnerInfo>,
    selected: Option<usize>,
    repositories: Vec<github::Repository>,
    loading: bool,
    keyword: String,
    /// 最後に出した依頼の番号
    last_request: u64,
    /// 組織の一覧の依頼の番号
    owners_request: u64,
}

impl RepositoryPicker {
    /// アカウントのダイアログを開く。続けて組織の一覧を取り、[`Self::set_organizations`] に渡す。
    pub fn open(account: &Account) -> Self {
        let mut picker = Self {
            account_id: account.id.clone(),
            account_login: account.login.clone(),
            owners: vec![OwnerInfo {
                login: account.login.clone(),
                html_url: account.html_url.clone(),
                avatar_url: account.avatar_url.clone(),
            }],
            selected: None,
            repositories: Vec::new(),
            loading: false,
            keyword: String::new(),
            last_request: 0,
            owners_request: 0,
        };
        picker.owners_request = picker.next_request();
        picker
    }

    fn next_request(&mut self) -> u64 {
        self.last_request += 1;
        self.last_request
    }

    pub fn account_id(&self) -> &str {
        &self.account_id
    }

    /// 組織の一覧の依頼の番号。
    pub fn owners_request(&self) -> u64 {
        self.owners_request
    }

    /// 組織の一覧が届いた。アカウント自身と同じ login の組織は足さない。古い依頼なら `false`。
    pub fn set_organizations(&mut self, request: u64, organizations: Vec<github::Owner>) -> bool {
        if request != self.owners_request {
            return false;
        }
        self.owners.truncate(1);
        for organization in organizations {
            if self
                .owners
                .iter()
                .any(|owner| owner.login == organization.login)
            {
                continue;
            }
            self.owners.push(OwnerInfo {
                login: organization.login,
                html_url: organization.html_url,
                avatar_url: organization.avatar_url.filter(|url| !url.is_empty()),
            });
        }
        true
    }

    /// オーナーの選択肢（login）。
    pub fn owner_logins(&self) -> Vec<String> {
        self.owners
            .iter()
            .map(|owner| owner.login.clone())
            .collect()
    }

    /// 選んでいるオーナーの位置。
    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    pub fn selected_owner(&self) -> Option<&OwnerInfo> {
        self.selected.and_then(|index| self.owners.get(index))
    }

    /// オーナーを選ぶ。一覧を取る依頼を返す（範囲外・同じオーナーなら `None`）。
    pub fn select_owner(&mut self, index: usize) -> Option<RepositoryRequest> {
        if index >= self.owners.len() || self.selected == Some(index) {
            return None;
        }
        self.selected = Some(index);
        self.repositories.clear();
        self.loading = true;
        let login = self.owners[index].login.clone();
        let source = if login == self.account_login {
            RepositorySource::User
        } else {
            RepositorySource::Organization { login }
        };
        Some(RepositoryRequest {
            request: self.next_request(),
            source,
        })
    }

    /// リポジトリの一覧が届いた。失敗したら空にする。古い依頼なら `false`。
    pub fn set_repositories<E>(
        &mut self,
        request: u64,
        result: Result<Vec<github::Repository>, E>,
    ) -> bool {
        if request != self.last_request || !self.loading {
            return false;
        }
        self.loading = false;
        self.repositories = result.unwrap_or_default();
        true
    }

    /// 絞り込みの言葉を変える。
    pub fn set_keyword(&mut self, keyword: &str) {
        keyword.clone_into(&mut self.keyword);
    }

    pub fn status(&self) -> PickerStatus {
        if self.selected.is_none() {
            PickerStatus::SelectOwner
        } else if self.loading {
            PickerStatus::Loading
        } else if self.repositories.is_empty() {
            PickerStatus::Empty
        } else {
            PickerStatus::List
        }
    }

    /// 絞り込んだ一覧と、それぞれが登録済みか。
    pub fn rows(&self, github: &GithubSettings) -> Vec<PickerRow> {
        let Some(owner) = self.selected_owner() else {
            return Vec::new();
        };
        let registered = github
            .repositories(&self.account_id, &owner.login)
            .unwrap_or_default();
        filter_repositories(&self.repositories, &self.keyword)
            .into_iter()
            .map(|repository| PickerRow {
                name: repository.name.clone(),
                html_url: repository.html_url.clone(),
                registered: registered
                    .iter()
                    .any(|existing| existing.name == repository.name),
            })
            .collect()
    }

    /// 行のボタンを押したときに行うこと。選んでいるオーナーの一覧に無い名前なら `None`。
    pub fn toggle(&self, github: &GithubSettings, name: &str) -> Option<PickerToggle> {
        let owner = self.selected_owner()?;
        let repository = self
            .repositories
            .iter()
            .find(|repository| repository.name == name)?;
        let registered = github
            .repositories(&self.account_id, &owner.login)
            .unwrap_or_default()
            .iter()
            .any(|existing| existing.name == name);
        Some(if registered {
            PickerToggle::Remove {
                owner_login: owner.login.clone(),
                repository_name: repository.name.clone(),
            }
        } else {
            PickerToggle::Add {
                owner: owner.clone(),
                repository: Repository {
                    name: repository.name.clone(),
                    html_url: repository.html_url.clone(),
                },
            }
        })
    }
}

/// 名前で絞り込む。前後の空白を除いた言葉を、大文字と小文字を区別せずに含むもの。言葉が空なら全部。
pub fn filter_repositories<'a>(
    repositories: &'a [github::Repository],
    keyword: &str,
) -> Vec<&'a github::Repository> {
    let keyword = keyword.trim().to_lowercase();
    repositories
        .iter()
        .filter(|repository| {
            keyword.is_empty() || repository.name.to_lowercase().contains(&keyword)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::NewAccount;

    fn account() -> Account {
        Account {
            id: "id-alice".into(),
            login: "alice".into(),
            name: Some("Alice".into()),
            html_url: "https://github.com/alice".into(),
            avatar_url: Some("https://avatars.example/alice".into()),
            expired_at: None,
            owners: Vec::new(),
        }
    }

    fn settings_with_account() -> GithubSettings {
        let mut github = GithubSettings::default();
        let account = account();
        github
            .add_account(
                account.id.clone(),
                NewAccount {
                    login: account.login,
                    name: account.name,
                    html_url: account.html_url,
                    avatar_url: account.avatar_url,
                    expired_at: None,
                },
            )
            .unwrap();
        github
    }

    fn org(login: &str) -> github::Owner {
        github::Owner {
            login: login.into(),
            html_url: format!("https://github.com/{login}"),
            avatar_url: Some(String::new()),
        }
    }

    fn repo(name: &str) -> github::Repository {
        github::Repository {
            name: name.into(),
            html_url: format!("https://github.com/org/{name}"),
        }
    }

    #[test]
    fn token_is_required() {
        assert_eq!(normalize_token("ghp_abc"), Some("ghp_abc"));
        assert_eq!(normalize_token("  ghp_abc\n"), Some("ghp_abc"));
        assert_eq!(normalize_token(""), None);
        assert_eq!(normalize_token(" \t\n"), None);
    }

    #[test]
    fn notices_from_settings_errors() {
        assert_eq!(
            SettingsNotice::from(SettingsError::AccountAlreadyRegistered {
                login: "alice".into()
            }),
            SettingsNotice::AccountAlreadyRegistered {
                login: "alice".into()
            }
        );
        assert_eq!(
            SettingsNotice::from(SettingsError::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            }),
            SettingsNotice::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into()
            }
        );
        assert_eq!(
            SettingsNotice::from(SettingsError::AccountNotFound { id: "x".into() }),
            SettingsNotice::AccountNotFound { id: "x".into() }
        );
    }

    #[test]
    fn only_completed_operations_are_successes() {
        assert!(
            SettingsNotice::AccountRegistered {
                login: "a".into(),
                name: None
            }
            .is_success()
        );
        assert!(SettingsNotice::TokenUpdated { login: "a".into() }.is_success());
        assert!(SettingsNotice::AccountDeleted { login: "a".into() }.is_success());
        assert!(!SettingsNotice::AccountAlreadyRegistered { login: "a".into() }.is_success());
        assert!(!SettingsNotice::GitHub(GitHubError::Unauthorized).is_success());
        assert!(!SettingsNotice::CredentialFailed { detail: "x".into() }.is_success());
        assert!(!SettingsNotice::SettingsNotSaved { detail: "x".into() }.is_success());
        assert!(
            SettingsNotice::AiKeySaved {
                provider: AiProvider::Anthropic
            }
            .is_success()
        );
        assert!(
            SettingsNotice::AiKeyDeleted {
                provider: AiProvider::OpenAi
            }
            .is_success()
        );
        assert!(
            !SettingsNotice::AiKeyRejected {
                provider: AiProvider::OpenAi,
                error: AiKeyError::InvalidKey
            }
            .is_success()
        );
        // 保存はしたが確かめられなかった（警告。ログに残す）
        assert!(
            !SettingsNotice::AiKeySavedUnverified {
                provider: AiProvider::OpenAi,
                error: AiKeyError::RateLimited
            }
            .is_success()
        );
    }

    #[test]
    fn describes_other_errors() {
        assert_eq!(
            other_error_detail(&OtherError::Http {
                status: 422,
                message: Some("Validation Failed".into())
            }),
            "Validation Failed (HTTP 422)"
        );
        assert_eq!(
            other_error_detail(&OtherError::Http {
                status: 418,
                message: None
            }),
            "HTTP 418"
        );
        assert_eq!(
            other_error_detail(&OtherError::Network {
                detail: "timed out".into()
            }),
            "timed out"
        );
        assert_eq!(
            other_error_detail(&OtherError::GraphQl {
                errors: "[]".into()
            }),
            "[]"
        );
    }

    #[test]
    fn formats_expiration_in_local_time() {
        let jst = |_| 9 * 3600;
        assert_eq!(
            format_expiration(Some("2027-01-01T00:00:00.000Z"), jst, Language::Japanese).as_deref(),
            Some("2027/01/01 09:00:00")
        );
        assert_eq!(
            format_expiration(Some("2027-01-01T00:00:00.000Z"), jst, Language::English).as_deref(),
            Some("Jan 1, 2027 09:00:00")
        );
        assert_eq!(format_expiration(None, jst, Language::English), None);
        // 読めない日時はそのまま
        assert_eq!(
            format_expiration(Some("someday"), jst, Language::Japanese).as_deref(),
            Some("someday")
        );
    }

    #[test]
    fn picker_starts_with_the_account_itself() {
        let picker = RepositoryPicker::open(&account());
        assert_eq!(picker.account_id(), "id-alice");
        assert_eq!(picker.owner_logins(), ["alice"]);
        assert_eq!(picker.status(), PickerStatus::SelectOwner);
        assert_eq!(picker.selected_index(), None);
        assert!(picker.rows(&settings_with_account()).is_empty());
    }

    #[test]
    fn picker_adds_organizations_after_the_account() {
        let mut picker = RepositoryPicker::open(&account());
        let request = picker.owners_request();
        assert!(picker.set_organizations(request, vec![org("org"), org("alice"), org("org")]));
        // アカウント自身・重複は足さない。空のアバターは無いものとして扱う
        assert_eq!(picker.owner_logins(), ["alice", "org"]);
        assert_eq!(picker.owners[1].avatar_url, None);
        // 古い依頼の結果は捨てる
        assert!(!picker.set_organizations(request + 1, vec![org("other")]));
        assert_eq!(picker.owner_logins(), ["alice", "org"]);
    }

    #[test]
    fn selecting_the_account_lists_user_repositories() {
        let mut picker = RepositoryPicker::open(&account());
        let request = picker.select_owner(0).unwrap();
        assert_eq!(request.source, RepositorySource::User);
        assert_eq!(picker.status(), PickerStatus::Loading);
        // 同じオーナーを選び直しても取り直さない
        assert_eq!(picker.select_owner(0), None);
        // 範囲外
        assert_eq!(picker.select_owner(5), None);
    }

    #[test]
    fn selecting_an_organization_lists_its_repositories() {
        let mut picker = RepositoryPicker::open(&account());
        picker.set_organizations(picker.owners_request(), vec![org("org")]);
        let request = picker.select_owner(1).unwrap();
        assert_eq!(
            request.source,
            RepositorySource::Organization {
                login: "org".into()
            }
        );
        assert!(picker.set_repositories::<()>(request.request, Ok(vec![repo("app")])));
        assert_eq!(picker.status(), PickerStatus::List);
    }

    #[test]
    fn picker_ignores_results_of_a_previous_owner() {
        let mut picker = RepositoryPicker::open(&account());
        picker.set_organizations(picker.owners_request(), vec![org("org")]);
        let first = picker.select_owner(0).unwrap();
        let second = picker.select_owner(1).unwrap();
        assert_ne!(first.request, second.request);
        // 前のオーナーの一覧があとから届いても使わない
        assert!(!picker.set_repositories::<()>(first.request, Ok(vec![repo("mine")])));
        assert_eq!(picker.status(), PickerStatus::Loading);
        assert!(picker.set_repositories::<()>(second.request, Ok(vec![repo("app")])));
        let names: Vec<_> = picker
            .rows(&settings_with_account())
            .into_iter()
            .map(|row| row.name)
            .collect();
        assert_eq!(names, ["app"]);
        // 同じ依頼の結果が 2 回届いても、2 回目は使わない
        assert!(!picker.set_repositories::<()>(second.request, Ok(Vec::new())));
    }

    #[test]
    fn picker_shows_empty_for_no_repositories_or_a_failure() {
        let mut picker = RepositoryPicker::open(&account());
        let request = picker.select_owner(0).unwrap();
        picker.set_repositories::<()>(request.request, Ok(Vec::new()));
        assert_eq!(picker.status(), PickerStatus::Empty);

        picker.set_organizations(picker.owners_request(), vec![org("org")]);
        let request = picker.select_owner(1).unwrap();
        picker.set_repositories(request.request, Err("network"));
        assert_eq!(picker.status(), PickerStatus::Empty);
    }

    #[test]
    fn picker_marks_registered_repositories_and_toggles_them() {
        let mut github = settings_with_account();
        let mut picker = RepositoryPicker::open(&account());
        picker.set_organizations(picker.owners_request(), vec![org("org")]);
        let request = picker.select_owner(1).unwrap();
        picker.set_repositories::<()>(request.request, Ok(vec![repo("app"), repo("api")]));

        // 未登録なら Add
        let toggle = picker.toggle(&github, "app").unwrap();
        let PickerToggle::Add { owner, repository } = toggle.clone() else {
            panic!("{toggle:?}");
        };
        assert_eq!(owner.login, "org");
        assert_eq!(owner.html_url, "https://github.com/org");
        assert_eq!(repository.html_url, "https://github.com/org/app");
        github
            .add_repository("id-alice", owner, repository)
            .unwrap();

        let rows = picker.rows(&github);
        assert_eq!(
            rows.iter()
                .map(|row| (row.name.as_str(), row.registered))
                .collect::<Vec<_>>(),
            [("app", true), ("api", false)]
        );
        // 登録済みなら Remove
        assert_eq!(
            picker.toggle(&github, "app"),
            Some(PickerToggle::Remove {
                owner_login: "org".into(),
                repository_name: "app".into()
            })
        );
        // 一覧に無い名前
        assert_eq!(picker.toggle(&github, "missing"), None);
    }

    #[test]
    fn registered_state_is_per_owner() {
        let mut github = settings_with_account();
        github
            .add_repository(
                "id-alice",
                OwnerInfo {
                    login: "alice".into(),
                    html_url: "https://github.com/alice".into(),
                    avatar_url: None,
                },
                Repository {
                    name: "app".into(),
                    html_url: "https://github.com/alice/app".into(),
                },
            )
            .unwrap();
        let mut picker = RepositoryPicker::open(&account());
        picker.set_organizations(picker.owners_request(), vec![org("org")]);
        let request = picker.select_owner(1).unwrap();
        picker.set_repositories::<()>(request.request, Ok(vec![repo("app")]));
        // alice/app は登録済みでも、org/app は未登録
        assert!(!picker.rows(&github)[0].registered);
    }

    #[test]
    fn picker_filters_by_keyword() {
        let mut picker = RepositoryPicker::open(&account());
        let request = picker.select_owner(0).unwrap();
        picker.set_repositories::<()>(
            request.request,
            Ok(vec![repo("tell"), repo("Hotel"), repo("dotfiles")]),
        );
        picker.set_keyword(" TEL ");
        let names: Vec<_> = picker
            .rows(&settings_with_account())
            .into_iter()
            .map(|row| row.name)
            .collect();
        assert_eq!(names, ["tell", "Hotel"]);
        // 絞り込んで 0 件になっても、一覧の表示（絞り込みの入力欄）は残す
        picker.set_keyword("zzz");
        assert!(picker.rows(&settings_with_account()).is_empty());
        assert_eq!(picker.status(), PickerStatus::List);
    }

    #[test]
    fn filter_keeps_all_for_an_empty_keyword() {
        let repositories = [repo("a"), repo("b")];
        assert_eq!(filter_repositories(&repositories, "").len(), 2);
        assert_eq!(filter_repositories(&repositories, "  ").len(), 2);
        assert!(filter_repositories(&[], "a").is_empty());
    }

    #[test]
    fn sample_accounts_have_long_names_and_expiration_with_time() {
        let samples = sample_accounts();
        assert_eq!(samples.len(), 2);
        for sample in &samples {
            // ログイン名は 20 文字の英数字とハイフン
            assert_eq!(sample.login.chars().count(), 20, "{}", sample.login);
            assert!(
                sample
                    .login
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "{}",
                sample.login
            );
            // 名前は 20 文字
            let name = sample.name.as_deref().unwrap();
            assert_eq!(name.chars().count(), 20, "{name}");
            // プロフィールを開かない（リンクの URL が空）。登録したリポジトリは無い
            assert_eq!(sample.html_url, "");
            assert!(sample.owners.is_empty());
            // 有効期限に日付と時刻が出る
            assert_eq!(
                format_expiration(sample.expired_at.as_deref(), |_| 0, Language::Japanese)
                    .as_deref(),
                Some("2026/01/31 03:00:00")
            );
            assert!(is_sample_account(&sample.id));
        }
        // 日本語は全角の文字だけ、英語は半角の英字と空白だけ
        let japanese = samples[0].name.as_deref().unwrap();
        assert!(japanese.chars().all(|c| !c.is_ascii()), "{japanese}");
        let english = samples[1].name.as_deref().unwrap();
        assert!(
            english.chars().all(|c| c.is_ascii_alphabetic() || c == ' '),
            "{english}"
        );
        assert_ne!(samples[0].id, samples[1].id);
        assert_ne!(samples[0].login, samples[1].login);
    }

    #[test]
    fn registered_accounts_are_not_samples() {
        let github = settings_with_account();
        assert!(!is_sample_account(&github.accounts[0].id));
        assert!(!is_sample_account("2f1c6a3e-0000-4000-8000-000000000000"));
        assert!(!is_sample_account(""));
    }

    #[test]
    fn account_dialog_target_skips_samples_and_opens_registered_accounts() {
        let github = settings_with_account();
        // 見本の行の操作ではダイアログを開かない（見本を一覧に出していても、設定には無い）
        for sample in sample_accounts() {
            assert_eq!(
                account_dialog_target(&github, &sample.id),
                AccountDialogTarget::Sample
            );
        }
        // ふつうのアカウントは、そのアカウントのダイアログを開く
        assert_eq!(
            account_dialog_target(&github, "id-alice"),
            AccountDialogTarget::Account(github.accounts[0].clone())
        );
        // 設定に無いアカウントは開かない
        assert_eq!(
            account_dialog_target(&github, "id-unknown"),
            AccountDialogTarget::NotFound
        );
    }

    #[test]
    fn listed_accounts_add_samples_after_registered_ones_only_when_shown() {
        let github = settings_with_account();
        let ids = |accounts: Vec<Account>| -> Vec<String> {
            accounts.into_iter().map(|account| account.id).collect()
        };
        assert_eq!(ids(listed_accounts(&github, false)), ["id-alice"]);
        let shown = ids(listed_accounts(&github, true));
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[0], "id-alice");
        assert!(shown[1..].iter().all(|id| is_sample_account(id)));
        // 見本を出しても、設定のアカウントは変わらない
        assert_eq!(github, settings_with_account());
        // 登録したアカウントが無くても、見本だけが出る
        let empty = GithubSettings::default();
        assert!(listed_accounts(&empty, false).is_empty());
        assert_eq!(listed_accounts(&empty, true).len(), 2);
    }
}
