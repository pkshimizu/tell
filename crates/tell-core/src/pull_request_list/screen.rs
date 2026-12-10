//! PR の一覧の画面の状態と遷移（自動更新の残り時間、取得中の表示、取得の結果の扱い、何を出すか）。
//!
//! Electron 版の `pull-requests-panel.tsx` と `src/renderer/hooks/pull-requests.ts` を移したもの。
//! tell-app がこの状態を画面のスレッドで持ち、1 秒ごとの [`PullRequestScreen::tick`]、取得の開始と
//! 結果、設定の変更を伝える。通信はしない。

use std::collections::HashMap;

use crate::github::{GitHubError, PullRequest};
use crate::pull_request_list::fetch::{AuthFailed, merge_account_results};
use crate::pull_request_list::list::{OwnerGroup, build_pull_request_list};
use crate::pull_request_list::time::Timestamp;
use crate::pull_request_priority::Assessment;
use crate::settings::{ReloadInterval, Settings, SortKey, SortOrder};

/// 自動更新の数え方（Electron 版の `elapsedSeconds` と `reloadInterval`）。
///
/// 1 秒ごとに [`AutoReload::tick`] を呼び、設定の間隔に達したら取得する。手動で取得したら数え直す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoReload {
    elapsed_seconds: u32,
    interval: ReloadInterval,
}

impl AutoReload {
    pub fn new(interval: ReloadInterval) -> Self {
        Self {
            elapsed_seconds: 0,
            interval,
        }
    }

    /// 1 秒たった。取得する時刻になったら `true` を返し、数え直す。
    pub fn tick(&mut self) -> bool {
        self.elapsed_seconds += 1;
        if self.elapsed_seconds >= self.interval_seconds() {
            self.elapsed_seconds = 0;
            true
        } else {
            false
        }
    }

    /// 数え直す（手動で取得したとき）。
    pub fn reset(&mut self) {
        self.elapsed_seconds = 0;
    }

    /// 間隔を変える。それまでに数えた時間はそのまま残す（短くして過ぎていれば、次の tick で取得する）。
    pub fn set_interval(&mut self, interval: ReloadInterval) {
        self.interval = interval;
    }

    pub fn interval(&self) -> ReloadInterval {
        self.interval
    }

    pub fn elapsed_seconds(&self) -> u32 {
        self.elapsed_seconds
    }

    fn interval_seconds(&self) -> u32 {
        self.interval.minutes() * 60
    }

    /// 次の自動更新までの残りの割合（1.0 で満タン、0.0 で取得の直前）。残り時間のバーに使う。
    pub fn remaining_fraction(&self) -> f32 {
        let interval = self.interval_seconds() as f32;
        (1.0 - self.elapsed_seconds as f32 / interval).clamp(0.0, 1.0)
    }
}

/// 一覧の場所に出すもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// リポジトリが未登録。登録の案内を出す
    NoRepositories,
    /// 初めての取得の途中で、まだ PR が無い
    Loading,
    /// 出す PR が無い（「No pull requests」）
    Empty,
    /// PR の一覧
    List,
}

/// 取得の番号。結果を返すときに渡す（古い取得の結果を捨てるため）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchTicket(u64);

/// 取得の結果で、画面で知らせること。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchNotice<K> {
    /// 認証エラーのアカウントがある。トークンの更新のダイアログを出す（一覧は前のまま）
    AuthFailed { accounts: Vec<K> },
    /// 取得できなかったアカウントがある。エラーのトーストを出す（最初のエラー）
    Error(GitHubError),
}

/// 監視するリポジトリ（アカウントの ID・オーナー・リポジトリ）。変わったら取り直す。
type RepositoryKey = (String, String, String);

/// PR の一覧の画面の状態。
#[derive(Debug, Clone, PartialEq)]
pub struct PullRequestScreen {
    pull_requests: Vec<PullRequest>,
    /// 取得した時刻。まだ取得できていなければ `None`
    last_fetched_at: Option<Timestamp>,
    /// 今の取得の番号（取得中でなければ `None`）
    in_flight: Option<u64>,
    /// 取得中の取得が、初めての取得か（`Loading` を出すか）
    initial_fetch: bool,
    /// 一度でも取得を終えたか（失敗しても終えたことにする）。リポジトリが無くなったら戻す
    fetched_once: bool,
    next_ticket: u64,
    /// 「Only my PRs」。保存しない（起動のたびに ON）
    only_mine: bool,
    sort_by: SortKey,
    sort_order: SortOrder,
    my_logins: Vec<String>,
    repositories: Vec<RepositoryKey>,
    reload: AutoReload,
    /// 前の取得で知らせたエラー。同じエラーが続くあいだは、トーストを出し直さない
    last_error: Option<GitHubError>,
    /// AI の判定（#161。PR の node ID ごと）。AI を使わないときは空
    assessments: HashMap<String, Assessment>,
}

impl PullRequestScreen {
    /// 設定から作る。「Only my PRs」は ON にする。
    pub fn new(settings: &Settings) -> Self {
        let mut screen = Self {
            pull_requests: Vec::new(),
            last_fetched_at: None,
            in_flight: None,
            initial_fetch: false,
            fetched_once: false,
            next_ticket: 0,
            only_mine: true,
            sort_by: settings.pull_requests.sort_by,
            sort_order: settings.pull_requests.sort_order,
            my_logins: Vec::new(),
            repositories: Vec::new(),
            reload: AutoReload::new(settings.pull_requests.reload_interval),
            last_error: None,
            assessments: HashMap::new(),
        };
        screen.apply_settings(settings);
        screen
    }

    /// 設定（アカウント・リポジトリ・更新の間隔・並べ替え）の変更を反映する。
    ///
    /// 監視するリポジトリが変わり、1 つ以上あるなら `true` を返す（呼び出し側が取り直す）。
    /// リポジトリが無くなったら、取得した PR を消し、取得中の取得の結果も捨てる。
    pub fn apply_settings(&mut self, settings: &Settings) -> bool {
        self.sort_by = settings.pull_requests.sort_by;
        self.sort_order = settings.pull_requests.sort_order;
        self.reload
            .set_interval(settings.pull_requests.reload_interval);
        self.my_logins = settings
            .github
            .accounts
            .iter()
            .map(|account| account.login.clone())
            .collect();
        let repositories: Vec<RepositoryKey> = settings
            .github
            .all_repositories()
            .into_iter()
            .map(|registered| {
                (
                    registered.account.id.clone(),
                    registered.owner.login.clone(),
                    registered.repository.name.clone(),
                )
            })
            .collect();
        if repositories == self.repositories {
            return false;
        }
        self.repositories = repositories;
        if self.repositories.is_empty() {
            self.pull_requests.clear();
            self.last_fetched_at = None;
            self.fetched_once = false;
            // あとから届いた前の取得の結果で、外したリポジトリの PR を戻さない
            self.in_flight = None;
            self.initial_fetch = false;
            return false;
        }
        true
    }

    /// リポジトリが登録してあるか（取得するか）。
    pub fn has_repositories(&self) -> bool {
        !self.repositories.is_empty()
    }

    /// 取得を始める。取得中でも始めてよい（あとから始めた取得の結果だけを使う）。
    pub fn start_fetch(&mut self) -> FetchTicket {
        self.next_ticket += 1;
        self.in_flight = Some(self.next_ticket);
        self.initial_fetch = !self.fetched_once;
        FetchTicket(self.next_ticket)
    }

    /// 手動で取得を始める（更新のボタン・トークンの更新のあと）。自動更新を数え直す。
    pub fn start_manual_fetch(&mut self) -> FetchTicket {
        self.reload.reset();
        self.start_fetch()
    }

    /// PAT を更新した（設定の画面・トークンの更新のダイアログ）。古い PAT による認証エラーを次の
    /// 自動更新まで残さないよう、リポジトリがあれば手動の取得を始めて番号を返す（呼び出し側が取りに
    /// いく）。リポジトリが無ければ取りにいかない（`None`）。
    pub fn start_fetch_after_token_update(&mut self) -> Option<FetchTicket> {
        self.has_repositories().then(|| self.start_manual_fetch())
    }

    /// 1 秒たった。自動で取得する時刻になり、リポジトリがあれば `true` を返す。
    pub fn tick(&mut self) -> bool {
        self.reload.tick() && self.has_repositories()
    }

    /// 取得の結果（アカウントごと）を反映する。
    ///
    /// - 古い取得の結果（あとから別の取得を始めた）は捨てる
    /// - 認証エラーのアカウントがあれば、一覧は前のままにして [`FetchNotice::AuthFailed`] を返す
    ///   （Electron 版と同じ）
    /// - それ以外のエラーは、取得できたアカウントの PR を出し、最初のエラーを
    ///   [`FetchNotice::Error`] で返す。どのアカウントも取得できなければ、一覧は前のままにする
    /// - 前の取得と同じエラーなら知らせない（Electron 版も、エラーの文言が変わったときだけトーストを
    ///   出す）。エラーの無い取得のあとは、また知らせる
    pub fn finish_fetch<K>(
        &mut self,
        ticket: FetchTicket,
        results: Vec<(K, Result<Vec<PullRequest>, GitHubError>)>,
        now: Timestamp,
    ) -> Option<FetchNotice<K>> {
        if self.in_flight != Some(ticket.0) {
            return None;
        }
        self.in_flight = None;
        self.initial_fetch = false;
        self.fetched_once = true;

        let first_error = results.iter().find_map(|(_, result)| match result {
            Err(GitHubError::Unauthorized) | Ok(_) => None,
            Err(error) => Some(error.clone()),
        });
        let any_success = results.iter().any(|(_, result)| result.is_ok());
        match merge_account_results(results) {
            Err(AuthFailed { accounts }) => {
                self.last_error = None;
                Some(FetchNotice::AuthFailed { accounts })
            }
            Ok(pull_requests) => {
                if any_success || first_error.is_none() {
                    self.pull_requests = pull_requests;
                    // 一覧から消えた（閉じた）PR の判定は持たない
                    let open: std::collections::HashSet<&str> =
                        self.pull_requests.iter().map(|pr| pr.id.as_str()).collect();
                    self.assessments.retain(|id, _| open.contains(id.as_str()));
                    self.last_fetched_at = Some(now);
                }
                let repeated = first_error.is_some() && first_error == self.last_error;
                self.last_error = first_error.clone();
                if repeated {
                    None
                } else {
                    first_error.map(FetchNotice::Error)
                }
            }
        }
    }

    /// 取得中か（更新のボタンをスピナーにする）。
    pub fn is_fetching(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn last_fetched_at(&self) -> Option<Timestamp> {
        self.last_fetched_at
    }

    pub fn only_mine(&self) -> bool {
        self.only_mine
    }

    pub fn set_only_mine(&mut self, only_mine: bool) {
        self.only_mine = only_mine;
    }

    pub fn sort_by(&self) -> SortKey {
        self.sort_by
    }

    pub fn sort_order(&self) -> SortOrder {
        self.sort_order
    }

    /// 並べ替えを変える（保存は呼び出し側で行う）。
    pub fn set_sort(&mut self, sort_by: SortKey, sort_order: SortOrder) {
        self.sort_by = sort_by;
        self.sort_order = sort_order;
    }

    pub fn reload(&self) -> &AutoReload {
        &self.reload
    }

    /// 出す PR（絞り込み → 並べ替え → グループ化 → ツリー）。
    pub fn groups(&self) -> Vec<OwnerGroup> {
        build_pull_request_list(
            self.pull_requests.clone(),
            self.only_mine,
            &self.my_logins,
            self.sort_by,
            self.sort_order,
            &self.assessments,
        )
    }

    /// 取得した PR（絞り込みの前。AI に判定してもらう PR）。
    pub fn pull_requests(&self) -> &[PullRequest] {
        &self.pull_requests
    }

    /// AI の判定（PR の node ID ごと）。
    pub fn assessments(&self) -> &HashMap<String, Assessment> {
        &self.assessments
    }

    /// AI の判定を足す（同じ PR の判定は置き換える）。
    pub fn set_assessments(&mut self, assessments: impl IntoIterator<Item = (String, Assessment)>) {
        self.assessments.extend(assessments);
    }

    /// AI の判定を消す（AI を使わなくなった）。一覧は今までどおりの並びに戻る。
    pub fn clear_assessments(&mut self) {
        self.assessments.clear();
    }

    /// 一覧の場所に出すもの。`groups` は [`PullRequestScreen::groups`] の結果。
    pub fn content(&self, groups: &[OwnerGroup]) -> Content {
        if !self.has_repositories() {
            Content::NoRepositories
        } else if self.initial_fetch && self.in_flight.is_some() && self.pull_requests.is_empty() {
            Content::Loading
        } else if groups.is_empty() {
            Content::Empty
        } else {
            Content::List
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::OtherError;
    use crate::pull_request_list::test_support::{ids, pull_request, user};
    use crate::settings::{NewAccount, OwnerInfo, Repository};

    fn settings_with(repositories: &[&str]) -> Settings {
        let mut settings = Settings::default();
        settings
            .github
            .add_account(
                "id-me",
                NewAccount {
                    login: "me".into(),
                    name: None,
                    html_url: String::new(),
                    avatar_url: None,
                    expired_at: None,
                },
            )
            .unwrap();
        for name in repositories {
            settings
                .github
                .add_repository(
                    "id-me",
                    OwnerInfo {
                        login: "owner".into(),
                        html_url: String::new(),
                        avatar_url: None,
                    },
                    Repository {
                        name: (*name).to_owned(),
                        html_url: String::new(),
                    },
                )
                .unwrap();
        }
        settings
    }

    fn mine(id: &str) -> PullRequest {
        let mut pr = pull_request(id, &format!("branch-{id}"), "main", "repository");
        pr.author = user("me");
        pr
    }

    fn others(id: &str) -> PullRequest {
        pull_request(id, &format!("branch-{id}"), "main", "repository")
    }

    type Results = Vec<(&'static str, Result<Vec<PullRequest>, GitHubError>)>;

    fn screen_ids(screen: &PullRequestScreen) -> Vec<String> {
        screen
            .groups()
            .iter()
            .flat_map(|owner| &owner.repositories)
            .flat_map(|repository| &repository.pull_requests)
            .map(|node| node.pull_request.id.clone())
            .collect()
    }

    // --- 自動更新 ---

    #[test]
    fn auto_reload_fires_at_the_interval_and_starts_over() {
        let mut reload = AutoReload::new(ReloadInterval::One);
        for _ in 0..59 {
            assert!(!reload.tick());
        }
        assert_eq!(reload.elapsed_seconds(), 59);
        assert!(reload.tick());
        assert_eq!(reload.elapsed_seconds(), 0);
        assert!(!reload.tick());
    }

    #[test]
    fn auto_reload_remaining_fraction_decreases() {
        let mut reload = AutoReload::new(ReloadInterval::One);
        assert!((reload.remaining_fraction() - 1.0).abs() < 1e-6);
        for _ in 0..15 {
            reload.tick();
        }
        assert!((reload.remaining_fraction() - 0.75).abs() < 1e-6);
        reload.reset();
        assert!((reload.remaining_fraction() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn shorter_interval_fires_on_the_next_tick_when_already_past() {
        let mut reload = AutoReload::new(ReloadInterval::Five);
        for _ in 0..120 {
            assert!(!reload.tick());
        }
        reload.set_interval(ReloadInterval::One);
        assert_eq!(reload.remaining_fraction(), 0.0);
        assert!(reload.tick());
        assert_eq!(reload.elapsed_seconds(), 0);
    }

    #[test]
    fn longer_interval_keeps_the_elapsed_time() {
        let mut reload = AutoReload::new(ReloadInterval::One);
        for _ in 0..30 {
            reload.tick();
        }
        reload.set_interval(ReloadInterval::Three);
        assert_eq!(reload.elapsed_seconds(), 30);
        for _ in 0..149 {
            assert!(!reload.tick());
        }
        assert!(reload.tick());
    }

    #[test]
    fn screen_does_not_auto_reload_without_repositories() {
        let mut settings = settings_with(&[]);
        settings.pull_requests.reload_interval = ReloadInterval::One;
        let mut screen = PullRequestScreen::new(&settings);
        assert!((0..60).all(|_| !screen.tick()));

        let mut settings = settings_with(&["app"]);
        settings.pull_requests.reload_interval = ReloadInterval::One;
        let mut screen = PullRequestScreen::new(&settings);
        assert_eq!((0..60).filter(|_| screen.tick()).count(), 1);
    }

    #[test]
    fn manual_fetch_restarts_the_count() {
        let mut settings = settings_with(&["app"]);
        settings.pull_requests.reload_interval = ReloadInterval::One;
        let mut screen = PullRequestScreen::new(&settings);
        for _ in 0..50 {
            screen.tick();
        }
        screen.start_manual_fetch();
        assert_eq!(screen.reload().elapsed_seconds(), 0);
        assert!((0..59).all(|_| !screen.tick()));
        assert!(screen.tick());
    }

    #[test]
    fn token_update_fetches_again_and_restarts_the_count() {
        let mut settings = settings_with(&["app"]);
        settings.pull_requests.reload_interval = ReloadInterval::One;
        let mut screen = PullRequestScreen::new(&settings);
        for _ in 0..50 {
            screen.tick();
        }
        let ticket = screen.start_fetch_after_token_update();
        assert!(ticket.is_some());
        assert!(screen.is_fetching());
        assert_eq!(screen.reload().elapsed_seconds(), 0);
        // 始めた取得の結果を使う
        let results: Results = vec![("id-me", Ok(vec![mine("1")]))];
        assert_eq!(screen.finish_fetch(ticket.unwrap(), results, 1), None);
        assert_eq!(screen_ids(&screen), ["1"]);
    }

    #[test]
    fn token_update_does_not_fetch_without_repositories() {
        let mut settings = settings_with(&[]);
        settings.pull_requests.reload_interval = ReloadInterval::One;
        let mut screen = PullRequestScreen::new(&settings);
        for _ in 0..30 {
            screen.tick();
        }
        assert_eq!(screen.start_fetch_after_token_update(), None);
        assert!(!screen.is_fetching());
        // 取りにいかないので、数えも続ける
        assert_eq!(screen.reload().elapsed_seconds(), 30);
        assert_eq!(screen.content(&screen.groups()), Content::NoRepositories);
    }

    // --- 設定 ---

    #[test]
    fn starts_with_only_mine_and_the_saved_sort() {
        let mut settings = settings_with(&["app"]);
        settings.pull_requests.sort_by = SortKey::Author;
        settings.pull_requests.sort_order = SortOrder::Asc;
        let screen = PullRequestScreen::new(&settings);
        assert!(screen.only_mine());
        assert_eq!(screen.sort_by(), SortKey::Author);
        assert_eq!(screen.sort_order(), SortOrder::Asc);
        assert!(screen.has_repositories());
    }

    #[test]
    fn asks_to_fetch_only_when_repositories_change() {
        let mut screen = PullRequestScreen::new(&settings_with(&[]));
        assert!(!screen.has_repositories());
        // 同じ設定（間隔だけ違う）では取り直さない
        let mut same = settings_with(&[]);
        same.pull_requests.reload_interval = ReloadInterval::Ten;
        assert!(!screen.apply_settings(&same));
        assert_eq!(screen.reload().interval(), ReloadInterval::Ten);

        assert!(screen.apply_settings(&settings_with(&["app"])));
        assert!(!screen.apply_settings(&settings_with(&["app"])));
        assert!(screen.apply_settings(&settings_with(&["app", "api"])));
    }

    #[test]
    fn removing_every_repository_clears_the_list() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![mine("1")]))], 10);
        assert_eq!(screen_ids(&screen), ["1"]);

        assert!(!screen.apply_settings(&settings_with(&[])));
        assert!(screen_ids(&screen).is_empty());
        assert_eq!(screen.last_fetched_at(), None);
        assert_eq!(screen.content(&screen.groups()), Content::NoRepositories);
    }

    // --- 取得 ---

    #[test]
    fn shows_loading_only_during_the_first_fetch() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
        let ticket = screen.start_fetch();
        assert!(screen.is_fetching());
        assert_eq!(screen.content(&screen.groups()), Content::Loading);

        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(Vec::new()))], 10);
        assert!(!screen.is_fetching());
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
        assert_eq!(screen.last_fetched_at(), Some(10));

        // 2 回目からは、PR が無くても読み込み中にしない（更新のボタンがスピナーになる）
        screen.start_fetch();
        assert!(screen.is_fetching());
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
    }

    #[test]
    fn shows_the_list_after_fetching() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        let notice =
            screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![mine("1"), others("2")]))], 5);
        assert_eq!(notice, None);
        // Only my PRs が既定で ON
        assert_eq!(screen_ids(&screen), ["1"]);
        assert_eq!(screen.content(&screen.groups()), Content::List);
        screen.set_only_mine(false);
        assert_eq!(screen_ids(&screen), ["1", "2"]);
    }

    #[test]
    fn only_mine_with_nothing_of_mine_is_empty() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![others("2")]))], 5);
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
    }

    #[test]
    fn sorts_by_the_selected_key() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        screen.set_only_mine(false);
        let mut a = others("a");
        a.author = user("bob");
        let mut b = others("b");
        b.author = user("alice");
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![a, b]))], 5);
        screen.set_sort(SortKey::Author, SortOrder::Asc);
        assert_eq!(screen_ids(&screen), ["b", "a"]);
        screen.set_sort(SortKey::Author, SortOrder::Desc);
        assert_eq!(screen_ids(&screen), ["a", "b"]);
    }

    #[test]
    fn assessments_reorder_the_list_until_cleared() {
        use crate::pull_request_priority::{Priority, Urgency};
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        screen.set_only_mine(false);
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(
            ticket,
            vec![("me", Ok(vec![others("a"), others("b"), others("c")]))],
            5,
        );
        assert_eq!(screen_ids(&screen), ["a", "b", "c"]);
        let urgent = Assessment {
            urgency: Urgency::Urgent,
            priority: Priority::Medium,
            reason: "Hotfix".to_owned(),
        };
        screen.set_assessments([("c".to_owned(), urgent.clone())]);
        assert_eq!(screen_ids(&screen), ["c", "a", "b"]);
        assert_eq!(screen.assessments().get("c"), Some(&urgent));

        // 一覧から消えた PR の判定は持たない
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![others("a")]))], 6);
        assert!(screen.assessments().is_empty());

        // AI を使わなくなったら、今までどおりの並びに戻る
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![others("a"), others("c")]))], 7);
        screen.set_assessments([("c".to_owned(), urgent)]);
        assert_eq!(screen_ids(&screen), ["c", "a"]);
        screen.clear_assessments();
        assert_eq!(screen_ids(&screen), ["a", "c"]);
    }

    #[test]
    fn failed_fetch_keeps_the_assessments() {
        use crate::pull_request_priority::{Priority, Urgency};
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![mine("a")]))], 5);
        screen.set_assessments([(
            "a".to_owned(),
            Assessment {
                urgency: Urgency::Normal,
                priority: Priority::Low,
                reason: "Draft".to_owned(),
            },
        )]);
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(
            ticket,
            vec![(
                "me",
                Err(GitHubError::Other(OtherError::Network {
                    detail: "offline".into(),
                })),
            )],
            6,
        );
        assert_eq!(screen.assessments().len(), 1);
    }

    #[test]
    fn ignores_results_of_an_older_fetch() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let old = screen.start_fetch();
        let new = screen.start_fetch();
        assert_eq!(
            screen.finish_fetch(old, vec![("me", Err(GitHubError::Unauthorized))], 1),
            None
        );
        assert!(screen.is_fetching());
        screen.finish_fetch::<&str>(new, vec![("me", Ok(vec![mine("2")]))], 2);
        assert!(!screen.is_fetching());
        assert_eq!(screen_ids(&screen), ["2"]);
        // 終わったあとに届いた古い結果も捨てる
        screen.finish_fetch::<&str>(old, vec![("me", Ok(vec![mine("1")]))], 3);
        assert_eq!(screen_ids(&screen), ["2"]);
        assert_eq!(screen.last_fetched_at(), Some(2));
    }

    #[test]
    fn auth_error_keeps_the_list_and_asks_for_a_token() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![mine("1")]))], 1);

        let ticket = screen.start_fetch();
        let results: Results = vec![
            ("a", Ok(vec![mine("2")])),
            ("b", Err(GitHubError::Unauthorized)),
            ("c", Err(GitHubError::NotFound)),
            ("d", Err(GitHubError::Unauthorized)),
        ];
        assert_eq!(
            screen.finish_fetch(ticket, results, 2),
            Some(FetchNotice::AuthFailed {
                accounts: vec!["b", "d"]
            })
        );
        assert_eq!(screen_ids(&screen), ["1"]);
        assert_eq!(screen.last_fetched_at(), Some(1));
        assert!(!screen.is_fetching());
    }

    #[test]
    fn other_errors_show_the_rest_and_report_the_first_error() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        let results: Results = vec![
            ("a", Err(GitHubError::RateLimited { reset_at: Some(9) })),
            ("b", Ok(vec![mine("1")])),
            ("c", Err(GitHubError::NotFound)),
        ];
        assert_eq!(
            screen.finish_fetch(ticket, results, 7),
            Some(FetchNotice::Error(GitHubError::RateLimited {
                reset_at: Some(9)
            }))
        );
        assert_eq!(ids(&screen.pull_requests), ["1"]);
        assert_eq!(screen.last_fetched_at(), Some(7));
    }

    #[test]
    fn the_same_error_is_reported_only_once_in_a_row() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let fetch = |screen: &mut PullRequestScreen, result| {
            let ticket = screen.start_fetch();
            screen.finish_fetch(ticket, vec![("me", result)], 1)
        };
        let not_found = Some(FetchNotice::Error(GitHubError::NotFound));
        assert_eq!(fetch(&mut screen, Err(GitHubError::NotFound)), not_found);
        assert_eq!(fetch(&mut screen, Err(GitHubError::NotFound)), None);
        // 違うエラーは知らせる
        assert_eq!(
            fetch(&mut screen, Err(GitHubError::Server { status: 502 })),
            Some(FetchNotice::Error(GitHubError::Server { status: 502 }))
        );
        // エラーの無い取得をはさめば、同じエラーをまた知らせる
        assert_eq!(fetch(&mut screen, Ok(Vec::new())), None);
        assert_eq!(fetch(&mut screen, Err(GitHubError::NotFound)), not_found);
        // 認証エラーをはさんでも、また知らせる
        assert!(matches!(
            fetch(&mut screen, Err(GitHubError::Unauthorized)),
            Some(FetchNotice::AuthFailed { .. })
        ));
        assert_eq!(fetch(&mut screen, Err(GitHubError::NotFound)), not_found);
    }

    #[test]
    fn failure_of_every_account_keeps_the_previous_list() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch::<&str>(ticket, vec![("me", Ok(vec![mine("1")]))], 1);

        let ticket = screen.start_fetch();
        let network = GitHubError::Other(OtherError::Network {
            detail: "offline".into(),
        });
        assert_eq!(
            screen.finish_fetch(ticket, vec![("me", Err(network.clone()))], 2),
            Some(FetchNotice::Error(network))
        );
        assert_eq!(screen_ids(&screen), ["1"]);
        assert_eq!(screen.last_fetched_at(), Some(1));
    }

    #[test]
    fn first_fetch_failure_ends_loading() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch(ticket, vec![("me", Err(GitHubError::NotFound))], 2);
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
        assert_eq!(screen.last_fetched_at(), None);
    }

    #[test]
    fn loading_is_not_shown_again_after_a_failed_first_fetch() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        screen.finish_fetch(ticket, vec![("me", Err(GitHubError::NotFound))], 2);
        // 最初の取得が失敗しても、次の取得で Loading に戻さない
        screen.start_fetch();
        assert!(screen.is_fetching());
        assert_eq!(screen.content(&screen.groups()), Content::Empty);
    }

    #[test]
    fn results_arriving_after_removing_every_repository_are_discarded() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let old = screen.start_fetch();
        assert!(!screen.apply_settings(&settings_with(&[])));
        assert!(!screen.is_fetching());
        // 外す前に始めた取得の結果は捨てる
        assert_eq!(
            screen.finish_fetch::<&str>(old, vec![("me", Ok(vec![mine("1")]))], 5),
            None
        );
        assert_eq!(screen.last_fetched_at(), None);

        // 登録し直したら、最初の取得として Loading を出す（古い PR を出さない）
        assert!(screen.apply_settings(&settings_with(&["app"])));
        screen.start_fetch();
        assert!(screen_ids(&screen).is_empty());
        assert_eq!(screen.content(&screen.groups()), Content::Loading);
    }

    #[test]
    fn no_accounts_fetched_is_an_empty_success() {
        let mut screen = PullRequestScreen::new(&settings_with(&["app"]));
        let ticket = screen.start_fetch();
        assert_eq!(screen.finish_fetch::<&str>(ticket, Vec::new(), 3), None);
        assert_eq!(screen.last_fetched_at(), Some(3));
    }
}
