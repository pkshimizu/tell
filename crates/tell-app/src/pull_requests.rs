//! PR の一覧の画面（ui/screens/home-screen.slint）と、取得・自動更新・トークンの更新のつなぎ込み。
//!
//! 状態と遷移は tell-core の [`PullRequestScreen`]、画面に並べる行は `pull_request_list::view` に
//! あり、ここでは次のことをする。
//!
//! - 1 秒ごとのタイマーで自動更新を数え、画面（global の `PullRequests`）に値を入れ直す
//! - PR の取得とトークンの確かめを、別スレッド（[`Background`]）で行う
//! - 取得できた PR を、スナップショットとして保存する（[`SnapshotWriter`]。#160）
//! - 並べ替えの変更を共有の設定（[`SharedSettings`]）に保存し、設定の変更（アカウント・リポジトリ・
//!   更新の間隔。設定の画面での変更を含む）を [`SharedSettings::subscribe`] で受けて一覧に反映する
//! - トークンの更新は設定の画面と同じ処理（`settings_screen::fetch_account` で確かめ、
//!   `settings_screen::apply_token_update` で保存）を使う。成功したら（設定の画面での更新も
//!   [`refetch_after_token_update`] で受けて）すぐに取り直す
//! - エラーは設定の画面と同じトースト（`settings_screen::show_notice`）で、認証エラーはトークンの
//!   更新のダイアログで知らせる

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
    Timestamp, UpdateTimeColor,
};
use tell_core::settings::{Settings, SortKey, SortOrder};
use tell_core::settings_screen::{SettingsNotice, normalize_token};

use crate::avatar;
use crate::background::Background;
use crate::credentials::{CredentialStore, Secret};
use crate::github_client::{AccountPullRequestsRequest, GitHubClient};
use crate::settings_actions;
use crate::settings_screen::{
    FetchedAccount, apply_token_update, client_unavailable, fetch_account, show_notice,
};
use crate::shared_settings::SharedSettings;
use crate::snapshot_store::SnapshotWriter;
use crate::{
    AppWindow, CheckData, CheckIconKind, ListContent, ListRowData, PullRequests, RelativeKind,
    RelativeTimeData, ReviewStatusKind, ReviewerData, UpdateColor, UserData,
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
    settings: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    /// 作れなかったときは `None`（取得しようとするとエラーを出す）
    client: Option<GitHubClient>,
    background: Background,
    /// 取得した PR のスナップショットの保存（#160）
    snapshots: SnapshotWriter,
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
    settings: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    background: Background,
    snapshots: SnapshotWriter,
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
        snapshots,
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

    // 設定の画面での変更（アカウント・リポジトリ・更新の間隔）も、ここで受けてすぐ反映する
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

/// PAT を更新した（設定の画面から呼ぶ）。リポジトリがあれば、一覧をすぐに取り直す。
///
/// PAT は `settings.json` に無く、ログイン名と有効期限が変わらなければ設定の変更の知らせ
/// （[`SharedSettings::subscribe`]）も届かないため、はっきり呼んでもらう。
pub fn refetch_after_token_update() {
    with_view(|view| view.token_updated());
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
        let updated = self.settings.update(|settings| {
            settings.pull_requests.sort_by = sort_by;
            settings.pull_requests.sort_order = sort_order;
        });
        if let Err(notice) = settings_actions::check_saved(&updated.save) {
            self.notify(&notice);
        }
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
        self.run_fetch(ticket);
    }

    /// PAT を更新した。リポジトリがあれば、手動の更新と同じく取り直す（自動更新も数え直す）。
    fn token_updated(self: &Rc<Self>) {
        let ticket = self.screen.borrow_mut().start_fetch_after_token_update();
        if let Some(ticket) = ticket {
            self.run_fetch(ticket);
        }
        self.render();
    }

    /// `ticket` の取得を、別スレッドで行う。
    fn run_fetch(self: &Rc<Self>, ticket: FetchTicket) {
        let accounts = self.settings.read(accounts_to_fetch);
        let Some(client) = self.client.clone() else {
            let error = GitHubError::Other(OtherError::Network {
                detail: "the HTTP client is unavailable".to_owned(),
            });
            let results = accounts.into_iter().map(|(id, _)| (id, Err(error.clone())));
            self.finish_fetch(ticket, results.collect());
            return;
        };
        let credentials = Arc::clone(&self.credentials);
        let snapshots = self.snapshots.clone();
        self.background.run(
            async move {
                let requests: Vec<_> = accounts
                    .into_iter()
                    .map(|(account_id, repositories)| {
                        // 読めないとき（PAT が無い・資格情報の保存場所を使えない）は認証エラーにする
                        let token =
                            settings_actions::token_of(credentials.as_ref(), &account_id).ok();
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
                // 取れたアカウントの PR のスナップショットを保存する（待たない。失敗はログだけ）
                let fetched_pull_requests: Vec<_> = ordered
                    .iter()
                    .filter_map(|(_, result)| result.as_ref().ok())
                    .flatten()
                    .cloned()
                    .collect();
                if !fetched_pull_requests.is_empty() {
                    snapshots.save(fetched_pull_requests, clock().0);
                }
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
        let (now, _) = clock();
        let notice = self.screen.borrow_mut().finish_fetch(ticket, results, now);
        match notice {
            Some(FetchNotice::AuthFailed { accounts }) => self.open_token_dialog(&accounts),
            Some(FetchNotice::Error(error)) => self.notify(&SettingsNotice::GitHub(error)),
            None => {}
        }
        self.render();
    }

    fn open_token_dialog(&self, failed_accounts: &[String]) {
        let accounts: Vec<(String, SharedString)> = self.settings.read(|settings| {
            settings
                .github
                .accounts
                .iter()
                .map(|account| (account.id.clone(), account.login.as_str().into()))
                .collect()
        });
        let mut dialog = self.dialog.borrow_mut();
        if dialog.open {
            return;
        }
        dialog.account_ids = accounts.iter().map(|(id, _)| id.clone()).collect();
        dialog.selected = initial_account(&dialog.account_ids, failed_accounts);
        dialog.processing = false;
        dialog.open = true;
        drop(dialog);
        if let Some(ui) = self.ui.upgrade() {
            let logins: Vec<SharedString> = accounts.into_iter().map(|(_, login)| login).collect();
            ui.global::<PullRequests>()
                .set_token_accounts(ModelRc::new(VecModel::from(logins)));
        }
    }

    fn submit_token(self: &Rc<Self>, account_index: i32, input: &str) {
        let Some(token) = normalize_token(input) else {
            return;
        };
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
            self.notify(&client_unavailable());
            self.render();
            return;
        };
        self.background
            .run(fetch_account(client, Secret::new(token)), move |result| {
                with_view(|view| view.finish_token(&account_id, result));
            });
        self.render();
    }

    /// PAT の持ち主と有効期限が届いた。設定の画面と同じ処理で保存し、成功したら取り直す。
    fn finish_token(
        self: &Rc<Self>,
        account_id: &str,
        fetched: Result<FetchedAccount, GitHubError>,
    ) {
        self.dialog.borrow_mut().processing = false;
        let result = apply_token_update(
            &self.settings,
            self.credentials.as_ref(),
            account_id,
            fetched,
            || self.token_updated(),
        );
        match result {
            Ok(notice) => {
                self.notify(&notice);
                self.dialog.borrow_mut().open = false;
            }
            Err(notice) => self.notify(&notice),
        }
        self.render();
    }

    fn notify(&self, notice: &SettingsNotice) {
        if let Some(ui) = self.ui.upgrade() {
            show_notice(&ui, notice);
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
            is_draft: card.is_draft,
            ..ListRowData::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use tell_core::settings::{NewAccount, OwnerInfo, Repository};

    use super::*;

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

    #[test]
    fn draft_flag_is_passed_to_the_screen() {
        let row = |is_draft: bool| {
            let mut pull_request = tell_core::github::PullRequest {
                id: "PR_1".into(),
                number: 1,
                owner: tell_core::github::Owner {
                    login: "org".into(),
                    html_url: String::new(),
                    avatar_url: None,
                },
                repository: tell_core::github::Repository {
                    name: "app".into(),
                    html_url: String::new(),
                },
                author: tell_core::github::PullRequestUser {
                    name: "alice".into(),
                    html_url: String::new(),
                    avatar_url: String::new(),
                },
                assignees: Vec::new(),
                reviewers: Vec::new(),
                title: "title".into(),
                html_url: String::new(),
                created_at: String::new(),
                updated_at: String::new(),
                source_branch: "feature".into(),
                target_branch: "main".into(),
                status_checks: None,
                is_draft: false,
            };
            pull_request.is_draft = is_draft;
            to_ui_row(&ListRow::PullRequest(Box::new(
                tell_core::pull_request_list::view::pull_request_card(&pull_request, 0, 0),
            )))
        };
        assert!(row(true).is_draft);
        assert!(!row(false).is_draft);
    }
}
