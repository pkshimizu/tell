//! PR の一覧の画面（ui/screens/home-screen.slint）と、取得・自動更新・トークンの更新のつなぎ込み。
//!
//! 状態と遷移は tell-core の [`PullRequestScreen`]、画面に並べる行は `pull_request_list::view` に
//! あり、ここでは次のことをする。
//!
//! - 1 秒ごとのタイマーで自動更新を数え、画面（global の `PullRequests`）に値を入れ直す
//! - PR の取得とトークンの確かめを、別スレッド（[`Background`]）で行う
//! - 並べ替えの変更を設定（[`AppSettings`]）に保存し、設定の変更（アカウント・リポジトリ・更新の
//!   間隔）を一覧に反映する
//! - エラーをトーストで、認証エラーをトークンの更新のダイアログで知らせる

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tell_core::github::query::RepositoryRef;
use tell_core::github::{GitHubError, OtherError, PullRequestState, PullRequestUser, ReviewStatus};
use tell_core::pull_request_list::view::{CheckIcon, ListRow, build_rows};
use tell_core::pull_request_list::{
    Content, FetchNotice, FetchTicket, PullRequestScreen, RelativeTime, RelativeTimeKind,
    Timestamp, UpdateTimeColor, format_hour_minute,
};
use tell_core::settings::{Settings, SettingsError, SortKey, SortOrder};

use crate::app_settings::AppSettings;
use crate::avatar;
use crate::background::Background;
use crate::credentials::{CredentialStore, GITHUB_SERVICE, Secret};
use crate::github_client::{AccountPullRequestsRequest, GitHubClient};
use crate::system::show_toast;
use crate::token_update::{TokenUpdateError, VerifiedToken, save_token, verify_token};
use crate::{
    AppWindow, CheckData, CheckIconKind, GitHubErrorKind, ListContent, ListRowData,
    PullRequestTexts, PullRequests, RelativeKind, RelativeTimeData, ReviewStatusKind, ReviewerData,
    ToastKind, UpdateColor, UserData,
};

/// トークンの更新のダイアログの状態。
#[derive(Debug, Default)]
struct TokenDialog {
    open: bool,
    /// 選べるアカウントの ID（画面の選択肢の順）
    account_ids: Vec<String>,
    /// 開いたときに選んでおくアカウントの位置
    selected: usize,
    processing: bool,
}

/// PR の一覧の画面。画面のスレッドで 1 つだけ持つ。
pub struct PullRequestsView {
    ui: slint::Weak<AppWindow>,
    screen: RefCell<PullRequestScreen>,
    settings: Rc<AppSettings>,
    credentials: Arc<dyn CredentialStore>,
    /// 作れなかったときは `None`（取得しようとするとエラーを出す）
    client: Option<GitHubClient>,
    background: Background,
    rows: Rc<VecModel<ListRowData>>,
    shown_rows: RefCell<Vec<ListRow>>,
    dialog: RefCell<TokenDialog>,
    timer: slint::Timer,
}

thread_local! {
    // 別スレッドの結果（Send の要る処理）から、画面のスレッドで画面を引くため
    static VIEW: RefCell<Option<Rc<PullRequestsView>>> = const { RefCell::new(None) };
}

fn with_view(action: impl FnOnce(&Rc<PullRequestsView>)) {
    let view = VIEW.with(|view| view.borrow().clone());
    if let Some(view) = view {
        action(&view);
    }
}

/// 画面をつなぎ、最初の取得を始める。
pub fn install(
    ui: &AppWindow,
    settings: Rc<AppSettings>,
    credentials: Arc<dyn CredentialStore>,
    background: Background,
) {
    let client = GitHubClient::new()
        .inspect_err(|error| tracing::error!("Failed to create the GitHub client: {error:?}"))
        .ok();
    let rows = Rc::new(VecModel::default());
    ui.global::<PullRequests>()
        .set_rows(ModelRc::from(Rc::clone(&rows)));
    let view = Rc::new(PullRequestsView {
        ui: ui.as_weak(),
        screen: RefCell::new(PullRequestScreen::new(&settings.get())),
        settings: Rc::clone(&settings),
        credentials,
        client,
        background,
        rows,
        shown_rows: RefCell::new(Vec::new()),
        dialog: RefCell::new(TokenDialog::default()),
        timer: slint::Timer::default(),
    });
    VIEW.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&view)));

    let state = ui.global::<PullRequests>();
    state.on_set_only_mine(|only_mine| {
        with_view(|view| {
            view.screen.borrow_mut().set_only_mine(only_mine);
            view.render();
        });
    });
    state.on_select_sort(|key_index, order_index| {
        with_view(|view| view.select_sort(key_index, order_index));
    });
    state.on_refresh(|| {
        with_view(|view| {
            avatar::forget_failures();
            view.fetch(true);
        });
    });
    state.on_submit_token(|account_index, token| {
        with_view(|view| view.submit_token(account_index, &token));
    });
    state.on_cancel_token(|| {
        with_view(|view| {
            view.dialog.borrow_mut().open = false;
            view.render();
        });
    });

    settings.subscribe(|settings| with_view(|view| view.settings_changed(settings)));

    view.timer
        .start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with_view(|view| view.tick());
        });

    if view.screen.borrow().has_repositories() {
        view.fetch(false);
    }
    view.render();
}

impl PullRequestsView {
    fn tick(self: &Rc<Self>) {
        let due = self.screen.borrow_mut().tick();
        if due {
            self.fetch(false);
        }
        self.render();
    }

    fn settings_changed(self: &Rc<Self>, settings: &Settings) {
        let refetch = self.screen.borrow_mut().apply_settings(settings);
        if refetch {
            self.fetch(true);
        }
        self.render();
    }

    fn select_sort(&self, key_index: i32, order_index: i32) {
        let (sort_by, sort_order) = (sort_key_of(key_index), sort_order_of(order_index));
        self.screen.borrow_mut().set_sort(sort_by, sort_order);
        // 並べ替えは保存する（設定の変更の知らせで render される）
        self.settings.update(|settings| {
            settings.pull_requests.sort_by = sort_by;
            settings.pull_requests.sort_order = sort_order;
        });
        self.render();
    }

    /// PR を取りにいく。`manual` なら自動更新を数え直す。
    fn fetch(self: &Rc<Self>, manual: bool) {
        let ticket = {
            let mut screen = self.screen.borrow_mut();
            if manual {
                screen.start_manual_fetch()
            } else {
                screen.start_fetch()
            }
        };
        let accounts = accounts_to_fetch(&self.settings.get());
        let Some(client) = self.client.clone() else {
            let error = GitHubError::Other(OtherError::Network {
                detail: "the HTTP client is unavailable".to_owned(),
            });
            let results = accounts.into_iter().map(|(id, _)| (id, Err(error.clone())));
            self.finish_fetch(ticket, results.collect());
            return;
        };
        let credentials = Arc::clone(&self.credentials);
        self.background.run(
            async move {
                let requests: Vec<_> = accounts
                    .into_iter()
                    .map(|(account_id, repositories)| {
                        let token = read_token(credentials.as_ref(), &account_id);
                        (account_id, token, repositories)
                    })
                    .collect();
                // PAT が無いアカウントは問い合わせず、認証エラーにする（トークンの更新を促す）
                let mut results = Vec::new();
                let mut with_token = Vec::new();
                for (account_id, token, repositories) in requests {
                    match token {
                        Some(token) => with_token.push(AccountPullRequestsRequest {
                            account_id,
                            token,
                            repositories,
                        }),
                        None => results.push((account_id, Err(GitHubError::Unauthorized))),
                    }
                }
                let fetched = client
                    .get_pull_requests_by_account(&with_token, PullRequestState::Open)
                    .await;
                let mut ordered: Vec<_> = fetched
                    .into_iter()
                    .map(|fetched| (fetched.account_id, fetched.result))
                    .collect();
                ordered.extend(results);
                ordered
            },
            move |results| with_view(|view| view.finish_fetch(ticket, results)),
        );
        self.render();
    }

    fn finish_fetch(
        self: &Rc<Self>,
        ticket: FetchTicket,
        results: Vec<(
            String,
            Result<Vec<tell_core::github::PullRequest>, GitHubError>,
        )>,
    ) {
        let (now, offset) = clock();
        let notice = self.screen.borrow_mut().finish_fetch(ticket, results, now);
        match notice {
            Some(FetchNotice::AuthFailed { accounts }) => self.open_token_dialog(&accounts),
            Some(FetchNotice::Error(error)) => self.show_github_error(&error, offset),
            None => {}
        }
        self.render();
    }

    fn open_token_dialog(&self, failed_accounts: &[String]) {
        let settings = self.settings.get();
        let mut dialog = self.dialog.borrow_mut();
        if dialog.open {
            return;
        }
        dialog.account_ids = settings
            .github
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        dialog.selected = initial_account(&dialog.account_ids, failed_accounts);
        dialog.processing = false;
        dialog.open = true;
        drop(dialog);
        if let Some(ui) = self.ui.upgrade() {
            let logins: Vec<SharedString> = settings
                .github
                .accounts
                .iter()
                .map(|account| account.login.as_str().into())
                .collect();
            ui.global::<PullRequests>()
                .set_token_accounts(ModelRc::new(VecModel::from(logins)));
        }
    }

    fn submit_token(self: &Rc<Self>, account_index: i32, token: &str) {
        let account_id = {
            let mut dialog = self.dialog.borrow_mut();
            if dialog.processing {
                return;
            }
            let Some(account_id) = usize::try_from(account_index)
                .ok()
                .and_then(|index| dialog.account_ids.get(index))
                .cloned()
            else {
                return;
            };
            dialog.processing = true;
            account_id
        };
        let Some(client) = self.client.clone() else {
            self.dialog.borrow_mut().processing = false;
            self.show_github_error(
                &GitHubError::Other(OtherError::Network {
                    detail: "the HTTP client is unavailable".to_owned(),
                }),
                0,
            );
            self.render();
            return;
        };
        let secret = Secret::new(token);
        self.background.run(
            {
                let secret = secret.clone();
                async move { verify_token(&client, &secret).await }
            },
            move |result| {
                with_view(|view| view.finish_token(&account_id, &secret, result));
            },
        );
        self.render();
    }

    fn finish_token(
        self: &Rc<Self>,
        account_id: &str,
        token: &Secret,
        verified: Result<VerifiedToken, GitHubError>,
    ) {
        self.dialog.borrow_mut().processing = false;
        let (_, offset) = clock();
        let verified = match verified {
            Ok(verified) => verified,
            Err(error) => {
                self.show_github_error(&error, offset);
                self.render();
                return;
            }
        };
        match save_token(
            &self.settings,
            self.credentials.as_ref(),
            account_id,
            token,
            &verified,
        ) {
            Ok(login) => {
                if let Some(ui) = self.ui.upgrade() {
                    let text = ui
                        .global::<PullRequestTexts>()
                        .invoke_token_updated(login.into());
                    show_toast(&ui, ToastKind::SuccessMessage, &text);
                }
                self.dialog.borrow_mut().open = false;
                self.fetch(true);
            }
            Err(error) => {
                tracing::error!("Failed to update the token of {account_id}: {error}");
                self.show_error_parts(token_error_parts(&error));
            }
        }
        self.render();
    }

    fn show_github_error(&self, error: &GitHubError, utc_offset_seconds: i32) {
        self.show_error_parts(github_error_parts(error, utc_offset_seconds));
    }

    fn show_error_parts(&self, (kind, value, expected): ErrorParts) {
        if let Some(ui) = self.ui.upgrade() {
            let text = ui.global::<PullRequestTexts>().invoke_github_error(
                kind,
                value.into(),
                expected.into(),
            );
            show_toast(&ui, ToastKind::ErrorMessage, &text);
        }
    }

    /// 今の状態を画面に入れる。
    fn render(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let (now, offset) = clock();
        let screen = self.screen.borrow();
        let groups = screen.groups();
        let content = screen.content(&groups);
        let rows = if content == Content::List {
            build_rows(&groups, now, offset)
        } else {
            Vec::new()
        };
        self.update_rows(rows);

        let state = ui.global::<PullRequests>();
        state.set_content(to_ui_content(content));
        state.set_only_mine(screen.only_mine());
        state.set_sort_key_index(sort_key_index(screen.sort_by()));
        state.set_sort_order_index(sort_order_index(screen.sort_order()));
        state.set_fetching(screen.is_fetching());
        state.set_remaining(screen.reload().remaining_fraction());
        state.set_last_fetched(to_ui_relative(screen.last_fetched_at().map(|fetched| {
            tell_core::pull_request_list::relative_time(fetched, now, offset)
        })));

        let dialog = self.dialog.borrow();
        state.set_token_account_index(i32::try_from(dialog.selected).unwrap_or(0));
        state.set_token_processing(dialog.processing);
        state.set_token_dialog_open(dialog.open);
    }

    /// 行を入れ替える。変わった行だけを入れ直す（相対時刻は 1 秒ごとに作り直すが、ほとんど変わらない）。
    fn update_rows(&self, rows: Vec<ListRow>) {
        let mut shown = self.shown_rows.borrow_mut();
        if *shown == rows {
            return;
        }
        if shown.len() == rows.len() {
            for (index, (old, new)) in shown.iter().zip(&rows).enumerate() {
                if old != new {
                    self.rows.set_row_data(index, to_ui_row(new));
                }
            }
        } else {
            self.rows
                .set_vec(rows.iter().map(to_ui_row).collect::<Vec<_>>());
        }
        debug_assert_eq!(self.rows.row_count(), rows.len());
        *shown = rows;
    }
}

/// 今の時刻（UNIX 時間のミリ秒）と、ローカルのタイムゾーンの UTC からの差（秒）。
fn clock() -> (Timestamp, i32) {
    let now = chrono::Local::now();
    (now.timestamp_millis(), now.offset().local_minus_utc())
}

/// アカウントごとの、PR を取るリポジトリ（アカウント・オーナー・リポジトリの登録順）。
pub fn accounts_to_fetch(settings: &Settings) -> Vec<(String, Vec<RepositoryRef>)> {
    settings
        .github
        .accounts
        .iter()
        .filter_map(|account| {
            let repositories: Vec<_> = account
                .owners
                .iter()
                .flat_map(|owner| {
                    owner
                        .repositories
                        .iter()
                        .map(|repository| RepositoryRef::new(&owner.login, &repository.name))
                })
                .collect();
            (!repositories.is_empty()).then(|| (account.id.clone(), repositories))
        })
        .collect()
}

/// アカウントの PAT を読む。無いとき・読めないときは `None`（認証エラーとして扱う）。
fn read_token(credentials: &dyn CredentialStore, account_id: &str) -> Option<Secret> {
    match credentials.get(GITHUB_SERVICE, account_id) {
        Ok(token) => token.filter(|token| !token.expose().is_empty()),
        Err(error) => {
            tracing::error!("Failed to read the token of {account_id}: {error}");
            None
        }
    }
}

/// ダイアログで最初に選んでおくアカウント（認証エラーになった最初のアカウント。無ければ先頭）。
fn initial_account(account_ids: &[String], failed_accounts: &[String]) -> usize {
    failed_accounts
        .iter()
        .find_map(|failed| account_ids.iter().position(|id| id == failed))
        .unwrap_or(0)
}

const SORT_KEYS: [SortKey; 3] = [SortKey::CreatedAt, SortKey::UpdatedAt, SortKey::Author];
const SORT_ORDERS: [SortOrder; 2] = [SortOrder::Desc, SortOrder::Asc];

fn sort_key_index(key: SortKey) -> i32 {
    SORT_KEYS.iter().position(|k| *k == key).unwrap_or(1) as i32
}

fn sort_key_of(index: i32) -> SortKey {
    usize::try_from(index)
        .ok()
        .and_then(|index| SORT_KEYS.get(index))
        .copied()
        .unwrap_or_default()
}

fn sort_order_index(order: SortOrder) -> i32 {
    SORT_ORDERS.iter().position(|o| *o == order).unwrap_or(0) as i32
}

fn sort_order_of(index: i32) -> SortOrder {
    usize::try_from(index)
        .ok()
        .and_then(|index| SORT_ORDERS.get(index))
        .copied()
        .unwrap_or_default()
}

/// エラーの文言の種類と値（`PullRequestTexts.github-error` の引数）。
type ErrorParts = (GitHubErrorKind, String, String);

fn github_error_parts(error: &GitHubError, utc_offset_seconds: i32) -> ErrorParts {
    let (kind, value) = match error {
        GitHubError::Unauthorized => (GitHubErrorKind::Unauthorized, String::new()),
        GitHubError::RateLimited { reset_at } => (
            GitHubErrorKind::RateLimited,
            reset_at.map_or_else(String::new, |reset| {
                format_hour_minute(reset * 1000, utc_offset_seconds)
            }),
        ),
        GitHubError::PermissionDenied { message } => {
            (GitHubErrorKind::PermissionDenied, message.clone())
        }
        GitHubError::NotFound => (GitHubErrorKind::NotFound, String::new()),
        GitHubError::Server { .. } => (GitHubErrorKind::Server, String::new()),
        GitHubError::Other(OtherError::Http { status, message }) => (
            GitHubErrorKind::Http,
            match message {
                Some(message) => format!("{status} {message}"),
                None => status.to_string(),
            },
        ),
        GitHubError::Other(OtherError::GraphQl { errors }) => {
            (GitHubErrorKind::Graphql, errors.clone())
        }
        GitHubError::Other(OtherError::InvalidResponse { detail }) => {
            (GitHubErrorKind::InvalidResponse, detail.clone())
        }
        GitHubError::Other(OtherError::Network { detail }) => {
            (GitHubErrorKind::Network, detail.clone())
        }
    };
    (kind, value, String::new())
}

fn token_error_parts(error: &TokenUpdateError) -> ErrorParts {
    match error {
        TokenUpdateError::Settings(SettingsError::TokenBelongsToDifferentAccount {
            expected,
            actual,
        }) => (
            GitHubErrorKind::DifferentAccount,
            actual.clone(),
            expected.clone(),
        ),
        TokenUpdateError::Settings(_) => (
            GitHubErrorKind::AccountNotFound,
            String::new(),
            String::new(),
        ),
        TokenUpdateError::Credential(error) => (
            GitHubErrorKind::Credential,
            error.detail.clone(),
            String::new(),
        ),
    }
}

fn to_ui_content(content: Content) -> ListContent {
    match content {
        Content::NoRepositories => ListContent::NoRepositories,
        Content::Loading => ListContent::Loading,
        Content::Empty => ListContent::Empty,
        Content::List => ListContent::List,
    }
}

fn to_ui_relative(time: Option<RelativeTime>) -> RelativeTimeData {
    let Some(time) = time else {
        return RelativeTimeData::default();
    };
    RelativeTimeData {
        known: true,
        kind: match time.kind {
            RelativeTimeKind::FewSeconds => RelativeKind::FewSeconds,
            RelativeTimeKind::Minute => RelativeKind::Minute,
            RelativeTimeKind::Minutes => RelativeKind::Minutes,
            RelativeTimeKind::Hour => RelativeKind::Hour,
            RelativeTimeKind::Hours => RelativeKind::Hours,
            RelativeTimeKind::Day => RelativeKind::Day,
            RelativeTimeKind::Days => RelativeKind::Days,
            RelativeTimeKind::Month => RelativeKind::Month,
            RelativeTimeKind::Months => RelativeKind::Months,
            RelativeTimeKind::Year => RelativeKind::Year,
            RelativeTimeKind::Years => RelativeKind::Years,
        },
        value: i32::try_from(time.value).unwrap_or(i32::MAX),
        future: time.future,
    }
}

fn to_ui_user(user: &PullRequestUser) -> UserData {
    UserData {
        name: user.name.as_str().into(),
        url: user.html_url.as_str().into(),
        avatar_url: user.avatar_url.as_str().into(),
    }
}

fn to_ui_row(row: &ListRow) -> ListRowData {
    match row {
        ListRow::Repository(heading) => ListRowData {
            is_heading: true,
            owner_login: heading.owner_login.as_str().into(),
            owner_avatar_url: heading.owner_avatar_url.as_str().into(),
            repository_name: heading.repository_name.as_str().into(),
            ..ListRowData::default()
        },
        ListRow::PullRequest(card) => ListRowData {
            is_heading: false,
            number: i32::try_from(card.number).unwrap_or(i32::MAX),
            title: card.title.as_str().into(),
            url: card.html_url.as_str().into(),
            source_branch: card.source_branch.as_str().into(),
            target_branch: card.target_branch.as_str().into(),
            checks: ModelRc::new(VecModel::from(
                card.checks
                    .iter()
                    .map(|check| CheckData {
                        name: check.name.as_str().into(),
                        icon: match check.icon {
                            CheckIcon::Running => CheckIconKind::Running,
                            CheckIcon::Success => CheckIconKind::Success,
                            CheckIcon::Failure => CheckIconKind::Failure,
                            CheckIcon::Skipped => CheckIconKind::Skipped,
                            CheckIcon::Pending => CheckIconKind::Pending,
                        },
                    })
                    .collect::<Vec<_>>(),
            )),
            created: to_ui_relative(card.created),
            updated: to_ui_relative(card.updated),
            update_color: match card.update_color {
                UpdateTimeColor::Success => UpdateColor::Success,
                UpdateTimeColor::Warning => UpdateColor::Warning,
                UpdateTimeColor::Error => UpdateColor::Error,
                UpdateTimeColor::Critical => UpdateColor::Critical,
            },
            author: to_ui_user(&card.author),
            assignees: ModelRc::new(VecModel::from(
                card.assignees.iter().map(to_ui_user).collect::<Vec<_>>(),
            )),
            reviewers: ModelRc::new(VecModel::from(
                card.reviewers
                    .iter()
                    .map(|reviewer| ReviewerData {
                        user: to_ui_user(&reviewer.user),
                        status: match reviewer.status {
                            ReviewStatus::Approved => ReviewStatusKind::Approved,
                            ReviewStatus::ChangesRequested => ReviewStatusKind::ChangesRequested,
                            ReviewStatus::Commented => ReviewStatusKind::Commented,
                            ReviewStatus::Pending => ReviewStatusKind::Pending,
                            ReviewStatus::Dismissed => ReviewStatusKind::Dismissed,
                        },
                        comments: i32::try_from(reviewer.comments).unwrap_or(i32::MAX),
                    })
                    .collect::<Vec<_>>(),
            )),
            indent: i32::try_from(card.indent).unwrap_or(0),
            connected_levels: i32::try_from(card.connected_levels).unwrap_or(0),
            ..ListRowData::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use tell_core::settings::{NewAccount, OwnerInfo, Repository};

    use super::*;
    use crate::credentials::MemoryStore;

    fn add_account(settings: &mut Settings, id: &str, login: &str) {
        settings
            .github
            .add_account(
                id,
                NewAccount {
                    login: login.into(),
                    name: None,
                    html_url: String::new(),
                    avatar_url: None,
                    expired_at: None,
                },
            )
            .unwrap();
    }

    fn add_repository(settings: &mut Settings, id: &str, owner: &str, name: &str) {
        settings
            .github
            .add_repository(
                id,
                OwnerInfo {
                    login: owner.into(),
                    html_url: String::new(),
                    avatar_url: None,
                },
                Repository {
                    name: name.into(),
                    html_url: String::new(),
                },
            )
            .unwrap();
    }

    #[test]
    fn fetches_per_account_with_registered_repositories() {
        let mut settings = Settings::default();
        add_account(&mut settings, "a", "alice");
        add_account(&mut settings, "b", "bob");
        add_account(&mut settings, "c", "carol");
        add_repository(&mut settings, "a", "org", "app");
        add_repository(&mut settings, "a", "alice", "dotfiles");
        add_repository(&mut settings, "a", "org", "api");
        add_repository(&mut settings, "c", "carol", "notes");
        assert_eq!(
            accounts_to_fetch(&settings),
            vec![
                (
                    "a".to_owned(),
                    vec![
                        RepositoryRef::new("org", "app"),
                        RepositoryRef::new("org", "api"),
                        RepositoryRef::new("alice", "dotfiles"),
                    ]
                ),
                // リポジトリの無いアカウント（b）は問い合わせない
                ("c".to_owned(), vec![RepositoryRef::new("carol", "notes")]),
            ]
        );
    }

    #[test]
    fn missing_or_empty_tokens_are_none() {
        let credentials = MemoryStore::default();
        credentials
            .set(GITHUB_SERVICE, "a", &Secret::new("ghp_a"))
            .unwrap();
        credentials
            .set(GITHUB_SERVICE, "empty", &Secret::new(""))
            .unwrap();
        assert_eq!(read_token(&credentials, "a"), Some(Secret::new("ghp_a")));
        assert_eq!(read_token(&credentials, "empty"), None);
        assert_eq!(read_token(&credentials, "missing"), None);
    }

    #[test]
    fn dialog_selects_the_first_failed_account() {
        let ids = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(initial_account(&ids, &["c".to_owned(), "b".to_owned()]), 2);
        assert_eq!(initial_account(&ids, &["x".to_owned(), "b".to_owned()]), 1);
        assert_eq!(initial_account(&ids, &[]), 0);
        assert_eq!(initial_account(&[], &["a".to_owned()]), 0);
    }

    #[test]
    fn sort_indexes_match_the_select_items() {
        // Created / Updated / Author、Desc / Asc の並び
        for (index, key) in SORT_KEYS.into_iter().enumerate() {
            assert_eq!(sort_key_index(key), index as i32);
            assert_eq!(sort_key_of(index as i32), key);
        }
        for (index, order) in SORT_ORDERS.into_iter().enumerate() {
            assert_eq!(sort_order_index(order), index as i32);
            assert_eq!(sort_order_of(index as i32), order);
        }
        assert_eq!(sort_key_index(SortKey::UpdatedAt), 1);
        assert_eq!(sort_order_index(SortOrder::Desc), 0);
        // 範囲外は既定の値
        assert_eq!(sort_key_of(-1), SortKey::UpdatedAt);
        assert_eq!(sort_order_of(5), SortOrder::Desc);
    }

    #[test]
    fn rate_limit_error_has_the_local_reset_time() {
        // 2026-01-01T00:05:00Z
        let reset = 1_767_225_900;
        assert_eq!(
            github_error_parts(
                &GitHubError::RateLimited {
                    reset_at: Some(reset)
                },
                9 * 3600
            ),
            (GitHubErrorKind::RateLimited, "09:05".into(), String::new())
        );
        assert_eq!(
            github_error_parts(&GitHubError::RateLimited { reset_at: None }, 0).1,
            ""
        );
    }

    #[test]
    fn error_parts_keep_the_details() {
        let parts = |error: GitHubError| github_error_parts(&error, 0);
        assert_eq!(
            parts(GitHubError::Unauthorized).0,
            GitHubErrorKind::Unauthorized
        );
        assert_eq!(
            parts(GitHubError::PermissionDenied {
                message: "denied".into()
            }),
            (
                GitHubErrorKind::PermissionDenied,
                "denied".into(),
                String::new()
            )
        );
        assert_eq!(parts(GitHubError::NotFound).0, GitHubErrorKind::NotFound);
        assert_eq!(
            parts(GitHubError::Server { status: 502 }).0,
            GitHubErrorKind::Server
        );
        assert_eq!(
            parts(GitHubError::Other(OtherError::Http {
                status: 422,
                message: Some("Validation Failed".into())
            }))
            .1,
            "422 Validation Failed"
        );
        assert_eq!(
            parts(GitHubError::Other(OtherError::Http {
                status: 418,
                message: None
            }))
            .1,
            "418"
        );
        assert_eq!(
            parts(GitHubError::Other(OtherError::GraphQl {
                errors: "[]".into()
            })),
            (GitHubErrorKind::Graphql, "[]".into(), String::new())
        );
        assert_eq!(
            parts(GitHubError::Other(OtherError::Network {
                detail: "offline".into()
            })),
            (GitHubErrorKind::Network, "offline".into(), String::new())
        );
        assert_eq!(
            parts(GitHubError::Other(OtherError::InvalidResponse {
                detail: "x".into()
            }))
            .0,
            GitHubErrorKind::InvalidResponse
        );
    }

    #[test]
    fn token_errors_name_both_accounts() {
        let error = TokenUpdateError::Settings(SettingsError::TokenBelongsToDifferentAccount {
            expected: "alice".into(),
            actual: "bob".into(),
        });
        assert_eq!(
            token_error_parts(&error),
            (
                GitHubErrorKind::DifferentAccount,
                "bob".into(),
                "alice".into()
            )
        );
        let missing = TokenUpdateError::Settings(SettingsError::AccountNotFound { id: "x".into() });
        assert_eq!(
            token_error_parts(&missing).0,
            GitHubErrorKind::AccountNotFound
        );
    }

    #[test]
    fn converts_rows_for_the_screen() {
        let heading = to_ui_row(&ListRow::Repository(
            tell_core::pull_request_list::view::RepositoryHeading {
                owner_login: "org".into(),
                owner_avatar_url: "https://avatars.example/org".into(),
                repository_name: "app".into(),
            },
        ));
        assert!(heading.is_heading);
        assert_eq!(heading.owner_login, "org");
        assert_eq!(heading.repository_name, "app");

        let time = RelativeTime {
            kind: RelativeTimeKind::Hours,
            value: 3,
            future: false,
        };
        let ui_time = to_ui_relative(Some(time));
        assert!(ui_time.known);
        assert_eq!(ui_time.kind, RelativeKind::Hours);
        assert_eq!(ui_time.value, 3);
        assert!(!to_ui_relative(None).known);
    }
}
