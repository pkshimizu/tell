//! 設定の画面（ui/screens/settings/）を Rust につなぐ。
//!
//! 画面の `SettingsState`（ui/screens/settings/settings-state.slint）のコールバックを受け、GitHub の
//! API（別スレッド）で確かめてから、[`settings_actions`] で共有の設定と資格情報を書き換える。設定が
//! 変わったら（[`SharedSettings::subscribe`]）、アカウントの一覧などを画面に入れ直す。結果はトーストで
//! 知らせる（文言は画面の側で作る）。
//!
//! アップデートのカードは、表示まで（Check for updates と Restart to update は updater.rs でつなぐ）。

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use chrono::{Local, TimeZone};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tell_core::ai::AiKeyError;
use tell_core::github::{self, GitHubError};
use tell_core::language::Language;
use tell_core::pull_request_list::Timestamp;
use tell_core::pull_request_priority::AssessmentError;
use tell_core::settings::{Account, GithubSettings, ReloadInterval, Settings};
use tell_core::settings_screen::{
    AccountDialogTarget, PickerStatus, PickerToggle, RepositoryPicker, RepositorySource,
    SettingsNotice, account_dialog_target, format_expiration, listed_accounts, normalize_token,
    other_error_detail,
};
use tell_core::update::{UnsupportedReason, UpdateStatus, release_notes_version, should_check};

use crate::background::Background;
use crate::credentials::{CredentialStore, Secret};
use crate::github_client::GitHubClient;
use crate::language;
use crate::settings_actions;
use crate::shared_settings::SharedSettings;
use crate::{
    AccountItem, AppWindow, DebugState, RegisteredRepositoryItem, RepositoryChoice,
    RepositoryListStatus, SettingsDialog, SettingsState, ToastKind, ToastState, UpdatePhase,
};

/// 開いているダイアログ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    UpdateToken,
    DeleteAccount,
    Repositories,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenDialog {
    kind: DialogKind,
    account_id: String,
}

#[derive(Default)]
struct ScreenState {
    dialog: Option<OpenDialog>,
    picker: Option<RepositoryPicker>,
    /// リポジトリの選択ダイアログを開いた回数。前に開いたときの結果を捨てるために使う
    picker_generation: u64,
    registering: bool,
    /// ダイアログの操作（PAT の更新）を GitHub で確かめている
    dialog_processing: bool,
    /// 開発版の Debug の画面で、長い名前のアカウントの見本を一覧に出しているか（保存しない）
    show_sample_accounts: bool,
}

/// 画面の状態の移り変わり（Slint に依存しないので、ここでテストする）。
impl ScreenState {
    fn open_dialog(&mut self, kind: DialogKind, account_id: String) {
        self.dialog = Some(OpenDialog { kind, account_id });
        self.dialog_processing = false;
        self.picker = None;
    }

    fn close_dialog(&mut self) {
        self.dialog = None;
        self.picker = None;
        self.dialog_processing = false;
    }

    /// 開いているダイアログのアカウント。種類が違えば `None`。
    fn dialog_account(&self, kind: DialogKind) -> Option<&str> {
        self.dialog
            .as_ref()
            .filter(|dialog| dialog.kind == kind)
            .map(|dialog| dialog.account_id.as_str())
    }

    /// リポジトリの選択ダイアログの状態を入れ替え、今回の番号を返す。
    fn open_picker(&mut self, picker: RepositoryPicker) -> u64 {
        self.picker = Some(picker);
        self.picker_generation += 1;
        self.picker_generation
    }

    /// `generation` の番号で問い合わせた結果が、今の選択ダイアログのものか（開き直す前の結果は捨てる）。
    fn is_current_picker(&self, generation: u64) -> bool {
        self.picker_generation == generation
    }

    /// 開いているダイアログのアカウントが設定から消えていたら閉じる。閉じたら `true`。
    fn close_if_account_gone(&mut self, github: &GithubSettings) -> bool {
        let gone = self
            .dialog
            .as_ref()
            .is_some_and(|dialog| github.find_account(&dialog.account_id).is_none());
        if gone {
            self.close_dialog();
        }
        gone
    }

    /// `account_id` の PAT の更新が終わった。そのダイアログが開いたままなら処理中を戻し、成功したときだけ
    /// 閉じる（失敗したら、入れ直せるように開いたまま）。閉じたら `true`。
    fn finish_update_token(&mut self, account_id: &str, succeeded: bool) -> bool {
        if self.dialog_account(DialogKind::UpdateToken) != Some(account_id) {
            return false;
        }
        self.dialog_processing = false;
        if succeeded {
            self.close_dialog();
        }
        succeeded
    }
}

/// 設定の画面の、Rust の側。
pub struct SettingsScreen {
    ui: slint::Weak<AppWindow>,
    shared: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    client: Option<GitHubClient>,
    background: Background,
    state: RefCell<ScreenState>,
    /// PAT の更新が成功したときに呼ぶ（PR の一覧を取り直す）
    token_updated: Box<dyn Fn()>,
}

thread_local! {
    // 別スレッドの処理の結果を、画面のスレッドで受け取るため（Rc はスレッドをまたげない）
    static SCREEN: RefCell<Weak<SettingsScreen>> = const { RefCell::new(Weak::new()) };
}

/// 別スレッドの処理が終わったあと、画面のスレッドで設定の画面に結果を渡す。
fn with_screen(job: impl FnOnce(&SettingsScreen)) {
    if let Some(screen) = SCREEN.with(|screen| screen.borrow().upgrade()) {
        job(&screen);
    }
}

/// 設定の画面を Rust につなぐ。返した値は、アプリの終わりまで持っておく。
///
/// `token_updated` は PAT の更新が成功したときに呼ぶ（PR の一覧を取り直す）。
pub fn install(
    ui: &AppWindow,
    shared: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    background: Background,
    token_updated: impl Fn() + 'static,
) -> Rc<SettingsScreen> {
    let client = GitHubClient::new()
        .inspect_err(|error| tracing::error!("Failed to create the GitHub client: {error:?}"))
        .ok();
    let screen = Rc::new(SettingsScreen {
        ui: ui.as_weak(),
        shared,
        credentials,
        client,
        background,
        state: RefCell::new(ScreenState::default()),
        token_updated: Box::new(token_updated),
    });
    SCREEN.with(|current| *current.borrow_mut() = Rc::downgrade(&screen));

    let weak = Rc::downgrade(&screen);
    screen.shared.subscribe(move |settings| {
        if let Some(screen) = weak.upgrade() {
            screen.sync_settings(settings);
        }
    });
    screen.sync_settings(&screen.shared.get());
    connect(ui, &screen);
    screen
}

/// `SettingsState` のコールバックをつなぐ。
fn connect(ui: &AppWindow, screen: &Rc<SettingsScreen>) {
    let state = ui.global::<SettingsState>();
    macro_rules! on {
        ($setter:ident, |$screen:ident $(, $arg:ident)*| $body:expr) => {{
            let weak = Rc::downgrade(screen);
            state.$setter(move |$($arg),*| {
                if let Some($screen) = weak.upgrade() {
                    $body
                }
            });
        }};
    }
    on!(on_select_reload_interval, |screen, index| screen
        .select_reload_interval(index));
    on!(on_register_account, |screen, token| screen
        .register_account(&token));
    on!(on_open_update_token, |screen, id| screen
        .open_dialog(DialogKind::UpdateToken, &id));
    on!(on_open_delete_account, |screen, id| screen
        .open_dialog(DialogKind::DeleteAccount, &id));
    on!(on_open_repositories, |screen, id| screen
        .open_dialog(DialogKind::Repositories, &id));
    on!(on_close_dialog, |screen| screen.close_dialog());
    on!(on_update_token, |screen, token| screen.update_token(&token));
    on!(on_delete_account, |screen| screen.delete_account());
    on!(on_remove_repository, |screen, account_id, owner, name| {
        if let Err(notice) =
            settings_actions::remove_repository(&screen.shared, &account_id, &owner, &name)
        {
            screen.notify(&notice);
        }
    });
    on!(on_select_owner, |screen, index| screen.select_owner(index));
    on!(on_filter_repositories, |screen, keyword| screen
        .filter_repositories(&keyword));
    on!(on_toggle_repository, |screen, name| screen
        .toggle_repository(&name));
    // 更新の確認と再起動（check-update / install-update）は updater.rs でつなぐ
}

impl SettingsScreen {
    fn select_reload_interval(&self, index: i32) {
        let Some(interval) = usize::try_from(index)
            .ok()
            .and_then(ReloadInterval::from_index)
        else {
            return;
        };
        let updated = self
            .shared
            .update(|settings| settings.pull_requests.reload_interval = interval);
        if let Err(notice) = settings_actions::check_saved(&updated.save) {
            self.notify(&notice);
        }
    }

    fn register_account(&self, input: &str) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.state.borrow().registering {
            return;
        }
        let Some(token) = normalize_token(input) else {
            ui.global::<SettingsState>()
                .set_register_token_missing(true);
            return;
        };
        let Some(client) = self.client.clone() else {
            self.notify(&client_unavailable());
            return;
        };
        self.state.borrow_mut().registering = true;
        ui.global::<SettingsState>().set_registering(true);
        let token = Secret::new(token);
        self.background
            .run(fetch_account(client, token), move |result| {
                with_screen(|screen| screen.finish_register(result))
            });
    }

    fn finish_register(&self, result: Result<FetchedAccount, GitHubError>) {
        self.state.borrow_mut().registering = false;
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state = ui.global::<SettingsState>();
        state.set_registering(false);
        let result = result.map_err(SettingsNotice::from).and_then(|fetched| {
            settings_actions::register_account(
                &self.shared,
                self.credentials.as_ref(),
                &uuid::Uuid::new_v4().to_string(),
                &fetched.token,
                fetched.account,
                fetched.expired_at,
            )
        });
        match result {
            Ok(notice) => {
                state.set_register_serial(state.get_register_serial().wrapping_add(1));
                self.notify(&notice);
            }
            Err(notice) => self.notify(&notice),
        }
    }

    fn open_dialog(&self, kind: DialogKind, account_id: &str) {
        let account = match self
            .shared
            .read(|settings| account_dialog_target(&settings.github, account_id))
        {
            AccountDialogTarget::Account(account) => account,
            // 見本のアカウントの行の操作は、本物の設定も外部も変えない（何もしない）
            AccountDialogTarget::Sample => return,
            AccountDialogTarget::NotFound => {
                self.notify(&SettingsNotice::AccountNotFound {
                    id: account_id.to_owned(),
                });
                return;
            }
        };
        self.state
            .borrow_mut()
            .open_dialog(kind, account.id.clone());
        if let Some(ui) = self.ui.upgrade() {
            let state = ui.global::<SettingsState>();
            state.set_dialog_login(account.login.clone().into());
            state.set_dialog_token_missing(false);
        }
        if kind == DialogKind::Repositories {
            self.open_picker(&account);
        }
        self.sync_dialog();
    }

    fn close_dialog(&self) {
        self.state.borrow_mut().close_dialog();
        self.sync_dialog();
    }

    /// 開いているダイアログのアカウント。種類が違えば `None`。
    fn dialog_account(&self, kind: DialogKind) -> Option<String> {
        self.state.borrow().dialog_account(kind).map(str::to_owned)
    }

    fn update_token(&self, input: &str) {
        let Some(account_id) = self.dialog_account(DialogKind::UpdateToken) else {
            return;
        };
        if self.state.borrow().dialog_processing {
            return;
        }
        let Some(token) = normalize_token(input) else {
            if let Some(ui) = self.ui.upgrade() {
                ui.global::<SettingsState>().set_dialog_token_missing(true);
            }
            return;
        };
        let Some(client) = self.client.clone() else {
            self.notify(&client_unavailable());
            return;
        };
        self.state.borrow_mut().dialog_processing = true;
        self.sync_dialog();
        let token = Secret::new(token);
        self.background
            .run(fetch_account(client, token), move |result| {
                with_screen(|screen| screen.finish_update_token(&account_id, result));
            });
    }

    fn finish_update_token(&self, account_id: &str, result: Result<FetchedAccount, GitHubError>) {
        let result = apply_token_update(
            &self.shared,
            self.credentials.as_ref(),
            account_id,
            result,
            &*self.token_updated,
        );
        self.state
            .borrow_mut()
            .finish_update_token(account_id, result.is_ok());
        match result {
            Ok(notice) | Err(notice) => self.notify(&notice),
        }
        self.sync_dialog();
    }

    fn delete_account(&self) {
        let Some(account_id) = self.dialog_account(DialogKind::DeleteAccount) else {
            return;
        };
        let result =
            settings_actions::delete_account(&self.shared, self.credentials.as_ref(), &account_id);
        match result {
            Ok(notice) => {
                self.notify(&notice);
                self.close_dialog();
            }
            Err(notice) => self.notify(&notice),
        }
    }

    fn open_picker(&self, account: &Account) {
        let picker = RepositoryPicker::open(account);
        let request = picker.owners_request();
        let generation = self.state.borrow_mut().open_picker(picker);
        self.sync_picker();
        let Some(client) = self.client.clone() else {
            self.notify(&client_unavailable());
            return;
        };
        let token = match settings_actions::token_of(self.credentials.as_ref(), &account.id) {
            Ok(token) => token,
            Err(notice) => {
                self.notify(&notice);
                return;
            }
        };
        self.background.run(
            async move { client.get_owners(&token).await },
            move |result| {
                with_screen(|screen| screen.finish_owners(generation, request, result));
            },
        );
    }

    fn finish_owners(
        &self,
        generation: u64,
        request: u64,
        result: Result<Vec<github::Owner>, GitHubError>,
    ) {
        if !self.state.borrow().is_current_picker(generation) {
            return;
        }
        match result {
            Ok(owners) => {
                let changed = self
                    .state
                    .borrow_mut()
                    .picker
                    .as_mut()
                    .is_some_and(|picker| picker.set_organizations(request, owners));
                if changed {
                    self.sync_picker();
                }
            }
            Err(error) => self.notify(&SettingsNotice::GitHub(error)),
        }
    }

    fn select_owner(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let (request, account_id, generation) = {
            let mut state = self.state.borrow_mut();
            let generation = state.picker_generation;
            let Some(picker) = state.picker.as_mut() else {
                return;
            };
            let Some(request) = picker.select_owner(index) else {
                return;
            };
            (request, picker.account_id().to_owned(), generation)
        };
        self.sync_picker();
        let token = match settings_actions::token_of(self.credentials.as_ref(), &account_id) {
            Ok(token) => token,
            Err(notice) => {
                self.finish_repositories(generation, request.request, Err(None));
                self.notify(&notice);
                return;
            }
        };
        let Some(client) = self.client.clone() else {
            self.finish_repositories(generation, request.request, Err(None));
            self.notify(&client_unavailable());
            return;
        };
        let id = request.request;
        self.background.run(
            async move {
                match request.source {
                    RepositorySource::User => client.get_user_repositories(&token).await,
                    RepositorySource::Organization { login } => {
                        client.get_repositories(&token, &login).await
                    }
                }
            },
            move |result| {
                with_screen(|screen| {
                    screen.finish_repositories(generation, id, result.map_err(Some));
                });
            },
        );
    }

    /// リポジトリの一覧が届いた。`Err(None)` は、問い合わせる前に失敗したとき（知らせは呼び出し側）。
    fn finish_repositories(
        &self,
        generation: u64,
        request: u64,
        result: Result<Vec<github::Repository>, Option<GitHubError>>,
    ) {
        if !self.state.borrow().is_current_picker(generation) {
            return;
        }
        let error = result.as_ref().err().cloned().flatten();
        let changed = self
            .state
            .borrow_mut()
            .picker
            .as_mut()
            .is_some_and(|picker| picker.set_repositories(request, result));
        if changed {
            if let Some(error) = error {
                self.notify(&SettingsNotice::GitHub(error));
            }
            self.sync_picker();
        }
    }

    fn filter_repositories(&self, keyword: &str) {
        if let Some(picker) = self.state.borrow_mut().picker.as_mut() {
            picker.set_keyword(keyword);
        }
        self.sync_picker();
    }

    fn toggle_repository(&self, name: &str) {
        let toggle = {
            let state = self.state.borrow();
            let Some(picker) = state.picker.as_ref() else {
                return;
            };
            self.shared
                .read(|settings| picker.toggle(&settings.github, name))
                .map(|toggle| (picker.account_id().to_owned(), toggle))
        };
        let Some((account_id, toggle)) = toggle else {
            return;
        };
        let result = match toggle {
            PickerToggle::Add { owner, repository } => {
                settings_actions::add_repository(&self.shared, &account_id, owner, repository)
            }
            PickerToggle::Remove {
                owner_login,
                repository_name,
            } => settings_actions::remove_repository(
                &self.shared,
                &account_id,
                &owner_login,
                &repository_name,
            ),
        };
        if let Err(notice) = result {
            self.notify(&notice);
        }
    }

    /// 設定が変わった（または起動した）ので、画面に入れ直す。
    fn sync_settings(&self, settings: &Settings) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state = ui.global::<SettingsState>();
        state.set_reload_interval_index(
            i32::try_from(settings.pull_requests.reload_interval.index()).unwrap_or(2),
        );
        // 有効期限の書式は言語に合わせる（言語を変えると、ここが呼ばれて入れ直す）
        let show_samples = self.state.borrow().show_sample_accounts;
        state.set_accounts(ModelRc::new(VecModel::from(account_items(
            settings,
            show_samples,
            local_utc_offset,
            language::current(settings),
        ))));
        // 開いているダイアログのアカウントが消えたら閉じる
        let closed = self
            .state
            .borrow_mut()
            .close_if_account_gone(&settings.github);
        if closed {
            self.sync_dialog();
        } else {
            self.sync_picker();
        }
    }

    /// 開発版の Debug の画面の「長い名前のアカウントの見本を出す」。見本は一覧の表示だけで、設定にも
    /// 資格情報の保存場所にも書き込まない。切ると見本が消え、もとの一覧に戻る。
    pub fn show_sample_accounts(&self, enabled: bool) {
        self.state.borrow_mut().show_sample_accounts = enabled;
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<DebugState>().set_sample_accounts_shown(enabled);
        }
        self.sync_settings(&self.shared.get());
    }

    fn sync_dialog(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state = self.state.borrow();
        let settings_state = ui.global::<SettingsState>();
        settings_state.set_dialog(match state.dialog.as_ref().map(|dialog| dialog.kind) {
            None => SettingsDialog::None,
            Some(DialogKind::UpdateToken) => SettingsDialog::UpdateToken,
            Some(DialogKind::DeleteAccount) => SettingsDialog::DeleteAccount,
            Some(DialogKind::Repositories) => SettingsDialog::Repositories,
        });
        settings_state.set_dialog_processing(state.dialog_processing);
    }

    fn sync_picker(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state = self.state.borrow();
        let settings_state = ui.global::<SettingsState>();
        let Some(picker) = state.picker.as_ref() else {
            settings_state.set_owners(ModelRc::default());
            settings_state.set_repositories(ModelRc::default());
            settings_state.set_repository_status(RepositoryListStatus::SelectOwner);
            return;
        };
        let owners: Vec<SharedString> = picker
            .owner_logins()
            .into_iter()
            .map(SharedString::from)
            .collect();
        settings_state.set_owners(ModelRc::new(VecModel::from(owners)));
        settings_state.set_repository_status(match picker.status() {
            PickerStatus::SelectOwner => RepositoryListStatus::SelectOwner,
            PickerStatus::Loading => RepositoryListStatus::Loading,
            PickerStatus::Empty => RepositoryListStatus::Empty,
            PickerStatus::List => RepositoryListStatus::List,
        });
        let rows: Vec<RepositoryChoice> = self
            .shared
            .read(|settings| picker.rows(&settings.github))
            .into_iter()
            .map(|row| RepositoryChoice {
                name: row.name.into(),
                html_url: row.html_url.into(),
                registered: row.registered,
            })
            .collect();
        settings_state.set_repositories(ModelRc::new(VecModel::from(rows)));
    }

    fn notify(&self, notice: &SettingsNotice) {
        if let Some(ui) = self.ui.upgrade() {
            show_notice(&ui, notice);
        }
    }
}

/// 知らせる内容をトーストで出す（エラーはログにも残す）。PR の一覧の画面からも使う。
pub fn show_notice(ui: &AppWindow, notice: &SettingsNotice) {
    if !notice.is_success() {
        tracing::warn!("Settings: {notice:?}");
    }
    let (kind, value, detail) = toast_of(notice, format_local_time);
    ui.global::<ToastState>()
        .invoke_show_with_detail(kind, value.into(), detail.into());
}

/// PAT で GitHub の API から取った値。
pub struct FetchedAccount {
    pub token: Secret,
    pub account: github::Account,
    pub expired_at: Option<String>,
}

/// PAT の更新を保存する（[`settings_actions::update_token`]）。成功したときだけ `token_updated` を
/// 呼ぶ（PR の一覧を取り直す）。GitHub で確かめられなかった・別のアカウントの PAT・保存できない
/// ときは呼ばない。設定の画面と、PR の一覧のトークンの更新のダイアログの両方から使う。
pub fn apply_token_update(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    account_id: &str,
    fetched: Result<FetchedAccount, GitHubError>,
    token_updated: impl FnOnce(),
) -> Result<SettingsNotice, SettingsNotice> {
    let result = fetched.map_err(SettingsNotice::from).and_then(|fetched| {
        settings_actions::update_token(
            shared,
            credentials,
            account_id,
            &fetched.token,
            &fetched.account.login,
            fetched.expired_at,
        )
    });
    if result.is_ok() {
        token_updated();
    }
    result
}

/// PAT の持ち主と有効期限を取る（Electron 版の `addGitHubAccount` / `updateGitHubAccountToken`）。
/// PR の一覧のトークンの更新のダイアログからも使う。
pub async fn fetch_account(
    client: GitHubClient,
    token: Secret,
) -> Result<FetchedAccount, GitHubError> {
    let account = client.get_account(&token).await?;
    let expired_at = client.get_token_expiration(&token).await;
    Ok(FetchedAccount {
        token,
        account,
        expired_at,
    })
}

pub fn client_unavailable() -> SettingsNotice {
    SettingsNotice::GitHub(GitHubError::Other(github::OtherError::Network {
        detail: "the HTTP client is not available".to_owned(),
    }))
}

/// その時刻の、ローカルのタイムゾーンの UTC からの差（秒）。
fn local_utc_offset(timestamp: Timestamp) -> i32 {
    Local
        .timestamp_millis_opt(timestamp)
        .single()
        .map_or(0, |time| time.offset().local_minus_utc())
}

/// UNIX 時間（秒）を、ローカルの時刻の `HH:MM` にする（レート制限が解ける時刻）。
fn format_local_time(seconds: i64) -> Option<String> {
    Local
        .timestamp_opt(seconds, 0)
        .single()
        .map(|time| time.format("%H:%M").to_string())
}

/// アカウントの一覧の行。
///
/// `show_samples` なら、登録してあるアカウントの後ろに見本のアカウントを足す（Debug の画面）。
fn account_items(
    settings: &Settings,
    show_samples: bool,
    utc_offset_of: impl Fn(Timestamp) -> i32 + Copy,
    language: Language,
) -> Vec<AccountItem> {
    listed_accounts(&settings.github, show_samples)
        .iter()
        .map(|account| {
            let repositories: Vec<RegisteredRepositoryItem> = account
                .owners
                .iter()
                .flat_map(|owner| {
                    owner
                        .repositories
                        .iter()
                        .map(|repository| RegisteredRepositoryItem {
                            owner_login: owner.login.clone().into(),
                            name: repository.name.clone().into(),
                            html_url: repository.html_url.clone().into(),
                        })
                })
                .collect();
            AccountItem {
                id: account.id.clone().into(),
                login: account.login.clone().into(),
                name: account.name.clone().unwrap_or_default().into(),
                html_url: account.html_url.clone().into(),
                avatar_url: account.avatar_url.clone().unwrap_or_default().into(),
                expires: format_expiration(account.expired_at.as_deref(), utc_offset_of, language)
                    .unwrap_or_default()
                    .into(),
                repositories: ModelRc::new(VecModel::from(repositories)),
            }
        })
        .collect()
}

/// AI の API の失敗を、トーストに添える短い説明にする（キーは含まない）。
fn ai_key_error_detail(error: &AiKeyError) -> String {
    match error {
        AiKeyError::InvalidKey => "HTTP 401".to_owned(),
        AiKeyError::PermissionDenied => "HTTP 403".to_owned(),
        AiKeyError::RateLimited => "HTTP 429".to_owned(),
        AiKeyError::Server { status } | AiKeyError::Http { status } => format!("HTTP {status}"),
        AiKeyError::Network { detail } => detail.clone(),
    }
}

/// 知らせる内容を、トーストの種類と値にする。
fn toast_of(
    notice: &SettingsNotice,
    format_time: impl Fn(i64) -> Option<String>,
) -> (ToastKind, String, String) {
    let none = String::new;
    match notice {
        SettingsNotice::AccountRegistered { login, name } => (
            ToastKind::AccountRegistered,
            login.clone(),
            name.clone().unwrap_or_default(),
        ),
        SettingsNotice::TokenUpdated { login } => (ToastKind::TokenUpdated, login.clone(), none()),
        SettingsNotice::AccountDeleted { login } => {
            (ToastKind::AccountDeleted, login.clone(), none())
        }
        SettingsNotice::AccountAlreadyRegistered { login } => {
            (ToastKind::AccountAlreadyRegistered, login.clone(), none())
        }
        SettingsNotice::TokenBelongsToDifferentAccount { expected, actual } => (
            ToastKind::TokenDifferentAccount,
            actual.clone(),
            expected.clone(),
        ),
        SettingsNotice::AccountNotFound { id } => (ToastKind::AccountNotFound, id.clone(), none()),
        SettingsNotice::CredentialFailed { detail } => {
            (ToastKind::CredentialFailed, detail.clone(), none())
        }
        SettingsNotice::SettingsNotSaved { detail } => {
            (ToastKind::SettingsNotSaved, detail.clone(), none())
        }
        SettingsNotice::AiKeySaved { provider } => {
            (ToastKind::AiKeySaved, provider.name().to_owned(), none())
        }
        SettingsNotice::AiKeySavedUnverified { provider, error } => {
            let detail = ai_key_error_detail(error);
            (
                ToastKind::AiKeySavedUnverified,
                provider.name().to_owned(),
                detail,
            )
        }
        SettingsNotice::AiKeyDeleted { provider } => {
            (ToastKind::AiKeyDeleted, provider.name().to_owned(), none())
        }
        SettingsNotice::AiKeyRejected { provider, error } => {
            let name = provider.name().to_owned();
            match error {
                AiKeyError::InvalidKey => (ToastKind::AiKeyInvalid, name, none()),
                AiKeyError::PermissionDenied => (ToastKind::AiKeyPermissionDenied, name, none()),
                AiKeyError::RateLimited => (ToastKind::AiRateLimited, name, none()),
                AiKeyError::Server { status } => (ToastKind::AiServer, name, status.to_string()),
                AiKeyError::Http { status } => {
                    (ToastKind::AiFailed, name, format!("HTTP {status}"))
                }
                AiKeyError::Network { detail } => (ToastKind::AiFailed, name, detail.clone()),
            }
        }
        SettingsNotice::AiAssessmentFailed { provider, error } => {
            let detail = match error {
                AssessmentError::Api(error) => ai_key_error_detail(error),
                AssessmentError::Refused => "refusal".to_owned(),
                AssessmentError::Truncated => "max tokens".to_owned(),
                AssessmentError::InvalidResponse { detail } => {
                    format!("invalid response: {detail}")
                }
            };
            (
                ToastKind::AiAssessmentFailed,
                provider.name().to_owned(),
                detail,
            )
        }
        SettingsNotice::GitHub(error) => match error {
            GitHubError::Unauthorized => (ToastKind::GithubUnauthorized, none(), none()),
            GitHubError::RateLimited { reset_at } => (
                ToastKind::GithubRateLimited,
                reset_at.and_then(&format_time).unwrap_or_default(),
                none(),
            ),
            GitHubError::PermissionDenied { message } => {
                (ToastKind::GithubPermissionDenied, message.clone(), none())
            }
            GitHubError::NotFound => (ToastKind::GithubNotFound, none(), none()),
            GitHubError::Server { .. } => (ToastKind::GithubServer, none(), none()),
            GitHubError::Other(other) => {
                (ToastKind::GithubFailed, other_error_detail(other), none())
            }
        },
    }
}

/// アップデートのカードに、今の更新の状態を入れる（ストアが状態を入れ直すたびに呼ぶ）。
pub fn sync_update_card(ui: &AppWindow, status: &UpdateStatus) {
    let state = ui.global::<SettingsState>();
    let (phase, version, percent, error) = update_card_of(status);
    state.set_update_phase(phase);
    state.set_update_version(version.into());
    state.set_update_percent(percent);
    state.set_update_error(error.into());
    state.set_can_check_update(should_check(status));
    state
        .set_release_notes_version(release_notes_version(status, env!("CARGO_PKG_VERSION")).into());
}

fn update_card_of(status: &UpdateStatus) -> (UpdatePhase, String, f32, String) {
    let none = String::new;
    match status {
        UpdateStatus::Unsupported { reason } => (
            match reason {
                UnsupportedReason::Development => UpdatePhase::UnsupportedDevelopment,
                UnsupportedReason::Mas => UpdatePhase::UnsupportedMas,
                UnsupportedReason::NotInstalled => UpdatePhase::UnsupportedNotInstalled,
            },
            none(),
            0.0,
            none(),
        ),
        UpdateStatus::Idle => (UpdatePhase::Idle, none(), 0.0, none()),
        UpdateStatus::Checking => (UpdatePhase::Checking, none(), 0.0, none()),
        UpdateStatus::UpToDate => (UpdatePhase::UpToDate, none(), 0.0, none()),
        #[allow(clippy::cast_possible_truncation)]
        UpdateStatus::Downloading { version, percent } => (
            UpdatePhase::Downloading,
            version.clone(),
            *percent as f32,
            none(),
        ),
        UpdateStatus::Ready { version } => (UpdatePhase::Ready, version.clone(), 0.0, none()),
        UpdateStatus::Error { message } => (UpdatePhase::Error, none(), 0.0, message.clone()),
    }
}

#[cfg(test)]
mod tests {
    use slint::Model;
    use tell_core::settings::{NewAccount, OwnerInfo, Repository};
    use tell_core::settings_screen::is_sample_account;

    use super::*;

    fn no_time(_: i64) -> Option<String> {
        None
    }

    fn github_with(ids: &[&str]) -> GithubSettings {
        let mut github = GithubSettings::default();
        for id in ids {
            github
                .add_account(
                    *id,
                    NewAccount {
                        login: format!("login-{id}"),
                        name: None,
                        html_url: format!("https://github.com/login-{id}"),
                        avatar_url: None,
                        expired_at: None,
                    },
                )
                .unwrap();
        }
        github
    }

    fn picker_of(github: &GithubSettings, id: &str) -> RepositoryPicker {
        RepositoryPicker::open(github.find_account(id).unwrap())
    }

    #[test]
    fn reopening_the_picker_discards_earlier_results() {
        let github = github_with(&["a"]);
        let mut state = ScreenState::default();
        state.open_dialog(DialogKind::Repositories, "a".into());
        let first = state.open_picker(picker_of(&github, "a"));
        assert!(state.is_current_picker(first));

        // 閉じて開き直すと、前に開いたときの結果は今のものではない
        state.close_dialog();
        state.open_dialog(DialogKind::Repositories, "a".into());
        let second = state.open_picker(picker_of(&github, "a"));
        assert_ne!(first, second);
        assert!(!state.is_current_picker(first));
        assert!(state.is_current_picker(second));
    }

    #[test]
    fn closes_the_dialog_when_its_account_is_gone() {
        let mut state = ScreenState::default();
        state.open_dialog(DialogKind::Repositories, "a".into());
        state.open_picker(picker_of(&github_with(&["a"]), "a"));

        // アカウントが残っていれば閉じない
        assert!(!state.close_if_account_gone(&github_with(&["a", "b"])));
        assert!(state.dialog.is_some());
        assert!(state.picker.is_some());

        // 消えたら閉じ、選択ダイアログの状態も捨てる
        assert!(state.close_if_account_gone(&github_with(&["b"])));
        assert_eq!(state.dialog, None);
        assert!(state.picker.is_none());

        // ダイアログが無ければ何もしない
        assert!(!state.close_if_account_gone(&github_with(&[])));
    }

    #[test]
    fn token_update_closes_the_dialog_only_on_success() {
        let mut state = ScreenState::default();
        state.open_dialog(DialogKind::UpdateToken, "a".into());
        state.dialog_processing = true;

        // 失敗したら開いたまま、処理中を戻す（入れ直せる）
        assert!(!state.finish_update_token("a", false));
        assert_eq!(state.dialog_account(DialogKind::UpdateToken), Some("a"));
        assert!(!state.dialog_processing);

        // 成功したら閉じる
        state.dialog_processing = true;
        assert!(state.finish_update_token("a", true));
        assert_eq!(state.dialog, None);
        assert!(!state.dialog_processing);
    }

    fn fetched(login: &str, expired_at: Option<&str>) -> Result<FetchedAccount, GitHubError> {
        Ok(FetchedAccount {
            token: Secret::new(format!("ghp_{login}_new")),
            account: github::Account {
                login: login.into(),
                name: None,
                html_url: format!("https://github.com/{login}"),
                avatar_url: String::new(),
            },
            expired_at: expired_at.map(str::to_owned),
        })
    }

    /// `apply_token_update` を呼び、取り直しを呼んだ回数と結果を返す。
    fn apply_counting(
        shared: &SharedSettings,
        credentials: &crate::credentials::MemoryStore,
        fetched: Result<FetchedAccount, GitHubError>,
    ) -> (u32, Result<SettingsNotice, SettingsNotice>) {
        let calls = std::cell::Cell::new(0);
        let result = apply_token_update(shared, credentials, "a", fetched, || {
            calls.set(calls.get() + 1);
        });
        (calls.get(), result)
    }

    fn settings_with_account_a() -> Settings {
        Settings {
            github: github_with(&["a"]),
            ..Settings::default()
        }
    }

    #[test]
    fn token_update_refetches_only_on_success() {
        use crate::credentials::{GITHUB_SERVICE, MemoryStore};
        use crate::settings_store::SettingsStore;

        let dir = tempfile::tempdir().unwrap();
        let shared = SharedSettings::new(
            settings_with_account_a(),
            Some(SettingsStore::new(dir.path())),
        );
        let credentials = MemoryStore::default();

        // 成功したら取り直す
        let (calls, result) = apply_counting(
            &shared,
            &credentials,
            fetched("login-a", Some("2027-01-01T00:00:00.000Z")),
        );
        assert_eq!(calls, 1);
        assert!(result.is_ok(), "{result:?}");
        // ログイン名と有効期限が前と同じ（設定が変わらない）ときも取り直す
        let (calls, result) = apply_counting(
            &shared,
            &credentials,
            fetched("login-a", Some("2027-01-01T00:00:00.000Z")),
        );
        assert_eq!(calls, 1);
        assert!(result.is_ok(), "{result:?}");

        // GitHub で確かめられなかったら取り直さない
        let (calls, result) = apply_counting(&shared, &credentials, Err(GitHubError::Unauthorized));
        assert_eq!(calls, 0);
        assert!(result.is_err());

        // 別のアカウントの PAT なら取り直さない（PAT も置かない）
        let (calls, result) = apply_counting(&shared, &credentials, fetched("someone", None));
        assert_eq!(calls, 0);
        assert!(result.is_err());
        assert_eq!(
            credentials
                .get(GITHUB_SERVICE, "a")
                .unwrap()
                .map(|secret| secret.expose().to_owned()),
            Some("ghp_login-a_new".to_owned())
        );
    }

    #[test]
    fn token_update_does_not_refetch_when_the_settings_are_not_saved() {
        use crate::credentials::MemoryStore;

        // 設定フォルダが分からず、保存しない
        let shared = SharedSettings::new(settings_with_account_a(), None);
        let (calls, result) = apply_counting(
            &shared,
            &MemoryStore::default(),
            fetched("login-a", Some("2027-01-01T00:00:00.000Z")),
        );
        assert_eq!(calls, 0);
        assert!(
            matches!(result, Err(SettingsNotice::SettingsNotSaved { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn token_update_for_another_dialog_leaves_it_alone() {
        let mut state = ScreenState::default();
        // 確かめている間に、別のアカウントのダイアログを開き直した
        state.open_dialog(DialogKind::UpdateToken, "b".into());
        state.dialog_processing = true;
        assert!(!state.finish_update_token("a", true));
        assert_eq!(state.dialog_account(DialogKind::UpdateToken), Some("b"));
        assert!(state.dialog_processing);

        // 種類の違うダイアログも閉じない
        state.open_dialog(DialogKind::DeleteAccount, "a".into());
        assert!(!state.finish_update_token("a", true));
        assert_eq!(state.dialog_account(DialogKind::DeleteAccount), Some("a"));
    }

    #[test]
    fn settings_not_saved_toast() {
        assert_eq!(
            toast_of(
                &SettingsNotice::SettingsNotSaved {
                    detail: "disk full".into()
                },
                no_time
            ),
            (
                ToastKind::SettingsNotSaved,
                "disk full".into(),
                String::new()
            )
        );
    }

    #[test]
    fn toasts_for_successes_and_errors() {
        let (kind, value, detail) = toast_of(
            &SettingsNotice::AccountRegistered {
                login: "alice".into(),
                name: None,
            },
            no_time,
        );
        assert_eq!(kind, ToastKind::AccountRegistered);
        assert_eq!(value, "alice");
        // 名前が無ければ空（画面が「No name」にする）
        assert_eq!(detail, "");

        let (kind, value, detail) = toast_of(
            &SettingsNotice::TokenBelongsToDifferentAccount {
                expected: "alice".into(),
                actual: "bob".into(),
            },
            no_time,
        );
        assert_eq!(kind, ToastKind::TokenDifferentAccount);
        // 文言は「'{actual}'. Expected '{expected}'」の順
        assert_eq!((value.as_str(), detail.as_str()), ("bob", "alice"));

        assert_eq!(
            toast_of(&SettingsNotice::GitHub(GitHubError::Unauthorized), no_time).0,
            ToastKind::GithubUnauthorized
        );
        assert_eq!(
            toast_of(
                &SettingsNotice::GitHub(GitHubError::Server { status: 502 }),
                no_time
            )
            .0,
            ToastKind::GithubServer
        );
    }

    #[test]
    fn ai_toasts_have_the_provider_and_detail() {
        use tell_core::ai::AiProvider;

        let rejected = |error| SettingsNotice::AiKeyRejected {
            provider: AiProvider::Anthropic,
            error,
        };
        let anthropic = || "Anthropic".to_owned();
        assert_eq!(
            toast_of(
                &SettingsNotice::AiKeySaved {
                    provider: AiProvider::OpenAi
                },
                no_time
            ),
            (ToastKind::AiKeySaved, "OpenAI".into(), String::new())
        );
        assert_eq!(
            toast_of(
                &SettingsNotice::AiKeyDeleted {
                    provider: AiProvider::Anthropic
                },
                no_time
            ),
            (ToastKind::AiKeyDeleted, anthropic(), String::new())
        );
        assert_eq!(
            toast_of(&rejected(AiKeyError::InvalidKey), no_time),
            (ToastKind::AiKeyInvalid, anthropic(), String::new())
        );
        assert_eq!(
            toast_of(&rejected(AiKeyError::PermissionDenied), no_time).0,
            ToastKind::AiKeyPermissionDenied
        );
        assert_eq!(
            toast_of(&rejected(AiKeyError::RateLimited), no_time).0,
            ToastKind::AiRateLimited
        );
        assert_eq!(
            toast_of(&rejected(AiKeyError::Server { status: 529 }), no_time),
            (ToastKind::AiServer, anthropic(), "529".into())
        );
        assert_eq!(
            toast_of(&rejected(AiKeyError::Http { status: 404 }), no_time),
            (ToastKind::AiFailed, anthropic(), "HTTP 404".into())
        );
        assert_eq!(
            toast_of(
                &rejected(AiKeyError::Network {
                    detail: "timed out".into()
                }),
                no_time
            ),
            (ToastKind::AiFailed, anthropic(), "timed out".into())
        );

        // 保存したが確かめられなかった
        let unverified = |error| SettingsNotice::AiKeySavedUnverified {
            provider: AiProvider::OpenAi,
            error,
        };
        assert_eq!(
            toast_of(&unverified(AiKeyError::RateLimited), no_time),
            (
                ToastKind::AiKeySavedUnverified,
                "OpenAI".into(),
                "HTTP 429".into()
            )
        );
        assert_eq!(
            toast_of(&unverified(AiKeyError::Server { status: 503 }), no_time).2,
            "HTTP 503"
        );
        assert_eq!(
            toast_of(
                &unverified(AiKeyError::Network {
                    detail: "offline".into()
                }),
                no_time
            )
            .2,
            "offline"
        );
    }

    #[test]
    fn assessment_failures_are_warnings_with_a_short_detail() {
        let no_time = |_: i64| None;
        let failed = |error| SettingsNotice::AiAssessmentFailed {
            provider: tell_core::ai::AiProvider::Anthropic,
            error,
        };
        for (error, detail) in [
            (AssessmentError::Api(AiKeyError::InvalidKey), "HTTP 401"),
            (AssessmentError::Api(AiKeyError::RateLimited), "HTTP 429"),
            (
                AssessmentError::Api(AiKeyError::Server { status: 529 }),
                "HTTP 529",
            ),
            (
                AssessmentError::Api(AiKeyError::Network {
                    detail: "offline".into(),
                }),
                "offline",
            ),
            (AssessmentError::Refused, "refusal"),
            (AssessmentError::Truncated, "max tokens"),
            (
                AssessmentError::InvalidResponse {
                    detail: "no text block".into(),
                },
                "invalid response: no text block",
            ),
        ] {
            assert_eq!(
                toast_of(&failed(error), no_time),
                (
                    ToastKind::AiAssessmentFailed,
                    "Anthropic".into(),
                    detail.into()
                )
            );
        }
        assert!(!failed(AssessmentError::Refused).is_success());
    }

    #[test]
    fn rate_limit_toast_has_the_reset_time_when_known() {
        let limited = |reset_at| SettingsNotice::GitHub(GitHubError::RateLimited { reset_at });
        let format = |seconds: i64| Some(format!("t{seconds}"));
        assert_eq!(
            toast_of(&limited(Some(60)), format),
            (ToastKind::GithubRateLimited, "t60".into(), String::new())
        );
        assert_eq!(
            toast_of(&limited(None), format),
            (ToastKind::GithubRateLimited, String::new(), String::new())
        );
    }

    #[test]
    fn account_items_have_repositories_and_expiration() {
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
                    expired_at: Some("2027-01-01T00:00:00.000Z".into()),
                },
            )
            .unwrap();
        for (owner, name) in [("org", "app"), ("alice", "blog"), ("org", "api")] {
            settings
                .github
                .add_repository(
                    "id-alice",
                    OwnerInfo {
                        login: owner.into(),
                        html_url: format!("https://github.com/{owner}"),
                        avatar_url: None,
                    },
                    Repository {
                        name: name.into(),
                        html_url: format!("https://github.com/{owner}/{name}"),
                    },
                )
                .unwrap();
        }
        let items = account_items(&settings, false, |_| 0, Language::Japanese);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.login, "alice");
        assert_eq!(item.name, "");
        assert_eq!(item.avatar_url, "");
        assert_eq!(item.expires, "2027/01/01 00:00:00");
        // 有効期限の書式は言語に合わせる
        assert_eq!(
            account_items(&settings, false, |_| 0, Language::English)[0].expires,
            "Jan 1, 2027 00:00:00"
        );
        let repositories: Vec<_> = item
            .repositories
            .iter()
            .map(|r| format!("{}/{}", r.owner_login, r.name))
            .collect();
        // オーナーの登録順、オーナーの中はリポジトリの登録順
        assert_eq!(repositories, ["org/app", "org/api", "alice/blog"]);
    }

    #[test]
    fn account_items_add_samples_only_when_shown() {
        let settings = settings_with_account_a();
        let logins = |show_samples: bool| -> Vec<String> {
            account_items(&settings, show_samples, |_| 0, Language::Japanese)
                .iter()
                .map(|item| item.login.to_string())
                .collect()
        };
        assert_eq!(logins(false), ["login-a"]);
        let shown = account_items(&settings, true, |_| 0, Language::Japanese);
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[0].login, "login-a");
        for sample in &shown[1..] {
            assert!(is_sample_account(&sample.id));
            // リンクは外部を開かない（URL が空）。有効期限に日付と時刻が出る
            assert_eq!(sample.html_url, "");
            assert_eq!(sample.expires, "2026/01/31 03:00:00");
            assert_eq!(sample.repositories.row_count(), 0);
        }
    }

    #[test]
    fn update_card_reflects_each_status() {
        assert_eq!(
            update_card_of(&UpdateStatus::Unsupported {
                reason: UnsupportedReason::NotInstalled
            })
            .0,
            UpdatePhase::UnsupportedNotInstalled
        );
        // Mac App Store 版: 「Updates are delivered through the Mac App Store.」を出す
        assert_eq!(
            update_card_of(&UpdateStatus::Unsupported {
                reason: UnsupportedReason::Mas
            }),
            (
                UpdatePhase::UnsupportedMas,
                String::new(),
                0.0,
                String::new()
            )
        );
        assert!(!should_check(&UpdateStatus::Unsupported {
            reason: UnsupportedReason::Mas
        }));
        assert_eq!(
            update_card_of(&UpdateStatus::Downloading {
                version: "0.3.0".into(),
                percent: 42.5
            }),
            (
                UpdatePhase::Downloading,
                "0.3.0".into(),
                42.5,
                String::new()
            )
        );
        assert_eq!(
            update_card_of(&UpdateStatus::Error {
                message: "offline".into()
            }),
            (UpdatePhase::Error, String::new(), 0.0, "offline".into())
        );
    }
}
