//! アプリ内アップデート（Velopack）。Electron 版の `update-service.ts` を移したもの。
//!
//! - 確認は起動の 10 秒後、6 時間ごと、設定の画面の Check for updates。新しい版があれば続けて
//!   ダウンロードし（進捗を出す）、準備ができたら再起動のダイアログ（Restart now / Later）を出す
//! - Restart now は適用して再起動する。Later を選んだとき（とダイアログを使わずに終了したとき）は、
//!   アプリの終了後に適用する
//! - 確認中・ダウンロード中のまま止まったら、監視時間（[`watchdog_timeout`]）で失敗とみなす。
//!   打ち切った回の処理が戻るまでは、新しい回を始めない（[`UpdateRuns`]）
//! - 終了のときの適用は、`ui.run()` から戻ったあと（メニューの Quit、ウィンドウを閉じたとき）と、
//!   winit の exiting（macOS の Dock の終了・ログアウトなど、`ui.run()` から戻らずに終わるとき）の
//!   両方から呼ぶ。先に呼んだ方だけが適用する（[`should_apply_update`]）
//!
//! 状態は tell-core の状態遷移（[`reduce_update`](tell_core::update::reduce_update)）で決め、ストアに
//! 通してサイドバーの Update、設定のアップデートのカード、再起動のダイアログに流す。
//!
//! Velopack を使うのはこのファイルの `backend` だけにする。`mas` のフィーチャー（#180）のときと、
//! `velopack` のフィーチャーを外したときは、何もしない実装になる。開発ビルドと、Velopack で
//! インストールされていないときも更新しない（理由は設定の画面に出す）。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use slint::{ComponentHandle, Timer, TimerMode};
use tell_core::update::{
    CHECK_INTERVAL, CheckSource, INITIAL_CHECK_DELAY, RunId, UpdateEnvironment, UpdateEvent,
    UpdateRuns, UpdateStatus, resolve_unsupported_reason, should_apply_update, watchdog_timeout,
};
use tell_core::view_state::{RestartAction, ViewEvent};

use crate::store::Store;
use crate::system::show_toast;
use crate::{AppState, AppWindow, SettingsState, ToastKind};

pub use backend::Backend;

/// 起動のときに、更新するかどうかを決める。更新するなら、Velopack の窓口も返す。
pub fn prepare() -> (UpdateStatus, Option<Arc<Backend>>) {
    resolve(cfg!(debug_assertions), cfg!(feature = "mas"), Backend::new)
}

/// [`prepare`] の中身。`new_backend` は Velopack の窓口を作る（テストで差し替える）。
fn resolve(
    is_dev: bool,
    is_mas: bool,
    new_backend: impl FnOnce() -> Result<Backend, String>,
) -> (UpdateStatus, Option<Arc<Backend>>) {
    // 開発ビルドと MAS 版では、Velopack を呼ばない
    let backend = if is_dev || is_mas {
        None
    } else {
        new_backend()
            .inspect_err(|error| tracing::info!("Velopack is not available: {error}"))
            .ok()
    };
    let environment = UpdateEnvironment {
        is_dev,
        is_mas,
        is_installed: backend.is_some(),
    };
    match resolve_unsupported_reason(environment) {
        Some(reason) => {
            tracing::info!("Updates are disabled: {reason:?}");
            (UpdateStatus::Unsupported { reason }, None)
        }
        None => (UpdateStatus::Idle, backend.map(Arc::new)),
    }
}

/// アプリ内アップデートの、画面のスレッドの側。
pub struct Updater {
    ui: slint::Weak<AppWindow>,
    store: Weak<Store>,
    backend: Option<Arc<Backend>>,
    runs: RefCell<UpdateRuns>,
    /// 適用を始めた（Restart now、または終了のときの適用。重ねて適用しない）
    applying: Cell<bool>,
    watchdog: Timer,
    first_check: Timer,
    periodic_check: Timer,
    /// ウィンドウの状態を保存してアプリを終える（メニューの Quit と同じ）
    quit: Rc<dyn Fn()>,
}

thread_local! {
    // 別スレッドの処理の結果を、画面のスレッドで受け取るため（Rc はスレッドをまたげない）
    static UPDATER: RefCell<Weak<Updater>> = const { RefCell::new(Weak::new()) };
}

fn with_updater(job: impl FnOnce(&Updater)) {
    if let Some(updater) = UPDATER.with(|updater| updater.borrow().upgrade()) {
        job(&updater);
    }
}

/// アプリ内アップデートを始め、画面の操作をつなぐ。返した値は、アプリの終わりまで持っておく。
pub fn install(
    ui: &AppWindow,
    store: &Rc<Store>,
    backend: Option<Arc<Backend>>,
    quit: Rc<dyn Fn()>,
) -> Rc<Updater> {
    let updater = Rc::new(Updater {
        ui: ui.as_weak(),
        store: Rc::downgrade(store),
        backend,
        runs: RefCell::new(UpdateRuns::default()),
        applying: Cell::new(false),
        watchdog: Timer::default(),
        first_check: Timer::default(),
        periodic_check: Timer::default(),
        quit,
    });
    UPDATER.with(|current| *current.borrow_mut() = Rc::downgrade(&updater));

    let settings = ui.global::<SettingsState>();
    settings.on_check_update(|| with_updater(|updater| updater.check(CheckSource::Manual)));
    settings.on_install_update(|| with_updater(Updater::restart_to_update));
    let app = ui.global::<AppState>();
    app.on_restart_to_update(|| with_updater(Updater::restart_to_update));
    app.on_postpone_restart(|version| {
        with_updater(|updater| updater.postpone_restart(version.into()));
    });

    if updater.backend.is_some() {
        let automatic = || with_updater(|updater| updater.check(CheckSource::Automatic));
        updater
            .first_check
            .start(TimerMode::SingleShot, INITIAL_CHECK_DELAY, automatic);
        updater
            .periodic_check
            .start(TimerMode::Repeated, CHECK_INTERVAL, automatic);
    }
    updater
}

impl Updater {
    /// 更新を確認する。確認してよい状態でなければ何もしない（[`UpdateRuns::start`]）。
    fn check(&self, source: CheckSource) {
        let (Some(backend), Some(store)) = (&self.backend, self.store.upgrade()) else {
            return;
        };
        let started = self
            .runs
            .borrow_mut()
            .start(&store.state().update().clone(), source);
        let Some(run) = started else {
            return;
        };
        tracing::info!("Checking for updates ({source:?})");
        self.dispatch(UpdateEvent::CheckStarted);

        let backend = Arc::clone(backend);
        let spawned = std::thread::Builder::new()
            .name("tell-updater".to_owned())
            .spawn(move || check_and_download(&backend, run));
        if let Err(error) = spawned {
            self.runs.borrow_mut().finish(run);
            self.receive(
                run,
                UpdateEvent::Error {
                    message: error.to_string(),
                    quiet: false,
                },
            );
        }
    }

    /// 別スレッドの処理から届いた出来事を反映する。打ち切った回の出来事は捨てる。
    fn receive(&self, run: RunId, event: UpdateEvent) {
        let accepted = self.runs.borrow().accept(run, event);
        if let Some(event) = accepted {
            self.dispatch(event);
        }
    }

    fn dispatch(&self, event: UpdateEvent) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        if let UpdateEvent::Error { message, .. } = &event {
            tracing::warn!("Update failed: {message}");
        }
        let before = store.state().update().clone();
        store.dispatch(ViewEvent::Update(event));
        let after = store.state().update().clone();
        if before != after {
            if let UpdateStatus::Ready { version } = &after {
                tracing::info!("Update {version} is ready");
            }
            self.reset_watchdog(&after);
        }
    }

    /// 状態が変わるたびに、監視時間を数え直す（ダウンロード中は、進捗が止まった時間を見る）。
    fn reset_watchdog(&self, status: &UpdateStatus) {
        self.watchdog.stop();
        if let Some(timeout) = watchdog_timeout(status) {
            self.watchdog.start(TimerMode::SingleShot, timeout, || {
                with_updater(Updater::time_out);
            });
        }
    }

    fn time_out(&self) {
        let event = self.runs.borrow_mut().time_out();
        self.dispatch(event);
    }

    /// 準備できた更新を、まだ適用していなければ適用してよいか。
    fn can_apply(&self) -> bool {
        self.store
            .upgrade()
            .is_some_and(|store| should_apply_update(store.state().update(), self.applying.get()))
    }

    /// Restart now / Restart to update: 準備できた更新を適用して再起動する。
    fn restart_to_update(&self) {
        // Debug の画面で更新の準備ができた状態にしているだけなら、ダイアログを閉じるだけにする
        // （開発ビルドだけ。配布版では ViewState が切り替えを無視するので、常に Apply になる）
        if let Some(store) = self.store.upgrade()
            && store.state().restart_action() == RestartAction::CloseSimulatedPrompt
        {
            store.dispatch(ViewEvent::CloseSimulatedRestart);
            return;
        }
        let Some(backend) = &self.backend else {
            return;
        };
        if !self.can_apply() {
            return;
        }
        // Velopack の更新の処理は、このアプリが終わるのを待ってから入れ替えて起動する
        match backend.apply_after_exit(true) {
            Ok(()) => {
                tracing::info!("Restarting to apply the update");
                self.applying.set(true);
                (self.quit)();
            }
            Err(error) => {
                tracing::error!("Failed to start applying the update: {error}");
                if let Some(ui) = self.ui.upgrade() {
                    show_toast(&ui, ToastKind::UpdateInstallFailed, &error);
                }
            }
        }
    }

    /// 再起動のダイアログで Later を選んだ。同じ版では再び聞かず、終了するときに適用する。
    fn postpone_restart(&self, version: String) {
        if let Some(store) = self.store.upgrade() {
            store.dispatch(ViewEvent::PostponeRestart { version });
        }
    }

    /// アプリを終えるときに呼ぶ。準備できた更新があれば、終了後に適用する（再起動はしない）。
    /// 適用を始めていれば（Restart now、または先に呼んだ終了の処理）何もしない。
    pub fn apply_on_exit(&self) {
        let Some(backend) = &self.backend else {
            return;
        };
        if !self.can_apply() {
            return;
        }
        match backend.apply_after_exit(false) {
            Ok(()) => {
                tracing::info!("The update will be applied after tell exits");
                self.applying.set(true);
            }
            Err(error) => tracing::error!("Failed to apply the update on exit: {error}"),
        }
    }

    /// 回 `run` の処理が戻った。以後、新しい回を始められる。
    fn finish(&self, run: RunId) {
        self.runs.borrow_mut().finish(run);
    }
}

/// winit の exiting から呼ぶ。macOS の Dock の終了・ログアウトなど（NSApp の terminate:）では
/// `ui.run()` から戻らずにプロセスが終わるため、ここで終了のときの適用を行う。
pub fn apply_on_exit_from_event_loop() {
    with_updater(Updater::apply_on_exit);
}

/// 別スレッドの処理が戻ったこと（途中のエラーやパニックでも）を、画面のスレッドに知らせる。
struct FinishOnDrop(RunId);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        let run = self.0;
        if let Err(error) = slint::invoke_from_event_loop(move || {
            with_updater(|updater| updater.finish(run));
        }) {
            tracing::debug!("The update run end was not delivered (exiting): {error}");
        }
    }
}

/// 別スレッドで、確認と（新しい版があれば）ダウンロードを行い、出来事を画面のスレッドに送る。
fn check_and_download(backend: &Backend, run: RunId) {
    // 戻るまで Velopack のロックを持つので、戻ったら知らせる（打ち切った回でも）
    let _finish = FinishOnDrop(run);
    let send = move |event: UpdateEvent| {
        if let Err(error) = slint::invoke_from_event_loop(move || {
            with_updater(|updater| updater.receive(run, event));
        }) {
            tracing::debug!("The update result was not delivered (exiting): {error}");
        }
    };
    let error = |message: String| UpdateEvent::Error {
        message,
        quiet: false,
    };

    let available = match backend.check() {
        Ok(Some(available)) => available,
        Ok(None) => return send(UpdateEvent::UpdateNotAvailable),
        Err(message) => return send(error(message)),
    };
    let version = available.version();
    tracing::info!("Update {version} is available");
    send(UpdateEvent::UpdateAvailable {
        version: version.clone(),
    });

    let mut last = None;
    let result = backend.download(&available, |percent| {
        // 同じ値が続けて届くことがあるので、変わったときだけ送る
        if last != Some(percent) {
            last = Some(percent);
            send(UpdateEvent::DownloadProgress {
                percent: f64::from(percent),
            });
        }
    });
    send(match result {
        Ok(()) => UpdateEvent::UpdateDownloaded { version },
        Err(message) => error(message),
    });
}

/// Velopack を呼ぶ部分。
#[cfg(all(feature = "velopack", not(feature = "mas")))]
mod backend {
    use std::sync::Mutex;
    use std::sync::mpsc;

    use tell_core::update::update_feed_url;
    use velopack::sources::HttpSource;
    use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset};

    /// Velopack の `UpdateManager` と、ダウンロードを終えた版。
    pub struct Backend {
        manager: UpdateManager,
        downloaded: Mutex<Option<VelopackAsset>>,
    }

    /// 取得元にある新しい版。
    pub struct Available(Box<UpdateInfo>);

    impl Available {
        pub fn version(&self) -> String {
            self.0.TargetFullRelease.Version.clone()
        }
    }

    impl Backend {
        /// Velopack でインストールされていなければ（`cargo run` やビルドしたものを直接動かしたとき）
        /// エラーになる。取得元は `TELL_UPDATE_REPO`（ビルドのときの環境変数）で替えられる。
        pub fn new() -> Result<Self, String> {
            let url = update_feed_url(option_env!("TELL_UPDATE_REPO"))?;
            let manager = UpdateManager::new(HttpSource::new(&url), None, None)
                .map_err(|error| error.to_string())?;
            tracing::info!(
                "Velopack: version {}, updates from {url}",
                manager.get_current_version_as_string()
            );
            Ok(Self {
                manager,
                downloaded: Mutex::new(None),
            })
        }

        /// 新しい版があれば返す。
        pub fn check(&self) -> Result<Option<Available>, String> {
            match self.manager.check_for_updates() {
                Ok(UpdateCheck::UpdateAvailable(info)) => Ok(Some(Available(info))),
                Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty) => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }

        /// 新しい版をダウンロードする。進み具合（0〜100）を `progress` に渡す。
        pub fn download(
            &self,
            available: &Available,
            mut progress: impl FnMut(i16) + Send,
        ) -> Result<(), String> {
            let (sender, receiver) = mpsc::channel::<i16>();
            // sender は download_updates が戻ると捨てられ、受け取る側のループが終わる
            let result = std::thread::scope(|scope| {
                scope.spawn(|| receiver.into_iter().for_each(&mut progress));
                self.manager.download_updates(&available.0, Some(sender))
            });
            result.map_err(|error| error.to_string())?;
            *self.lock_downloaded() = Some(available.0.TargetFullRelease.clone());
            Ok(())
        }

        /// ダウンロードした版を、このアプリが終わったあとに適用する（`restart` なら起動し直す）。
        /// 呼んだあとは、すぐにアプリを終える（Velopack は 60 秒までしか待たない）。
        pub fn apply_after_exit(&self, restart: bool) -> Result<(), String> {
            let asset = self
                .lock_downloaded()
                .clone()
                .ok_or_else(|| "No downloaded update".to_owned())?;
            self.manager
                .wait_exit_then_apply_updates(&asset, false, restart, Vec::<String>::new())
                .map_err(|error| error.to_string())
        }

        fn lock_downloaded(&self) -> std::sync::MutexGuard<'_, Option<VelopackAsset>> {
            self.downloaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }
}

/// Velopack を入れないとき（`mas` のフィーチャー、または `velopack` のフィーチャーを外したとき）の、
/// 何もしない実装。値を作れないので、更新は始まらない。
#[cfg(not(all(feature = "velopack", not(feature = "mas"))))]
mod backend {
    /// 作れない型（[`Backend::new`] は常にエラー）。
    pub enum Backend {}

    pub enum Available {}

    impl Available {
        pub fn version(&self) -> String {
            match *self {}
        }
    }

    impl Backend {
        pub fn new() -> Result<Self, String> {
            Err("tell was built without Velopack".to_owned())
        }

        pub fn check(&self) -> Result<Option<Available>, String> {
            match *self {}
        }

        pub fn download(
            &self,
            _available: &Available,
            _progress: impl FnMut(i16) + Send,
        ) -> Result<(), String> {
            match *self {}
        }

        pub fn apply_after_exit(&self, _restart: bool) -> Result<(), String> {
            match *self {}
        }
    }
}

#[cfg(test)]
mod tests {
    use tell_core::update::UnsupportedReason;

    use super::*;

    fn must_not_call_velopack() -> Result<Backend, String> {
        panic!("Velopack must not be called")
    }

    #[test]
    fn the_mas_build_leaves_updates_to_the_app_store() {
        // リリースのビルドでも、MAS 版は Velopack を呼ばず、アップデートのカードに App Store を案内する
        let (status, backend) = resolve(false, true, must_not_call_velopack);
        assert_eq!(
            status,
            UpdateStatus::Unsupported {
                reason: UnsupportedReason::Mas
            }
        );
        assert!(backend.is_none());
    }

    #[test]
    fn development_builds_do_not_call_velopack() {
        let (status, backend) = resolve(true, false, must_not_call_velopack);
        assert_eq!(
            status,
            UpdateStatus::Unsupported {
                reason: UnsupportedReason::Development
            }
        );
        assert!(backend.is_none());
    }

    #[test]
    fn a_release_build_without_velopack_does_not_update() {
        let (status, backend) = resolve(false, false, || Err("not installed".to_owned()));
        assert_eq!(
            status,
            UpdateStatus::Unsupported {
                reason: UnsupportedReason::NotInstalled
            }
        );
        assert!(backend.is_none());
    }

    /// `mas` のフィーチャーでは Velopack が入らず、窓口を作れない。
    #[test]
    #[cfg(feature = "mas")]
    fn the_mas_build_has_no_velopack_backend() {
        assert!(Backend::new().is_err());
        assert!(prepare().1.is_none());
    }
}
