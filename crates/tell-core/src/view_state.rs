//! 画面の状態（どの画面を出しているか、テーマ、更新の準備）と、その遷移。
//!
//! tell-app のストアがこの状態を持ち、画面からの操作や OS からの知らせを [`ViewEvent`] にして
//! [`ViewState::apply`] に通す。画面（Slint）には、ここで決めた値を渡す。

use crate::settings::ThemeMode;
use crate::update::{UpdateEvent, UpdateStatus, reduce_update, should_prompt_restart};

/// サイドバーで切り替える画面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// PR の一覧
    Home,
    Settings,
    /// 開発ビルドだけで出す画面
    Debug,
}

/// 画面の状態を変える出来事。
#[derive(Debug, Clone, PartialEq)]
pub enum ViewEvent {
    /// サイドバーなどで画面を選んだ
    Navigate(Screen),
    /// テーマを選んだ（設定の読み込みも含む）
    SelectTheme(ThemeMode),
    /// OS の外観（ダークかどうか）が分かった、または変わった。
    ///
    /// テーマを Light / Dark に固定している間は、ウィンドウの外観も固定した値になり OS の外観を
    /// 読めないため、System のときだけ反映する。System に戻したら、呼び出し側が読み直して送る。
    SystemAppearance { dark: bool },
    /// アプリ内アップデートの出来事
    Update(UpdateEvent),
    /// 再起動のダイアログで Later を選んだ。その版では再び聞かない（終了するときに適用する）
    PostponeRestart { version: String },
    /// 開発ビルドの Debug の画面で、更新の準備ができた状態にする（`Some` に版）、またはやめる（`None`）。
    /// 開発ビルドでなければ無視する
    SimulateUpdateReady { version: Option<String> },
    /// 更新の準備ができた状態にしているときに、再起動のダイアログの Restart now を押した。
    /// 再起動・インストールはせず、ダイアログを閉じるだけ
    CloseSimulatedRestart,
}

/// 再起動のダイアログの Restart now ですること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartAction {
    /// 準備できた更新を適用して再起動する
    Apply,
    /// Debug の画面で更新の準備ができた状態にしているだけなので、ダイアログを閉じるだけ
    /// （[`ViewEvent::CloseSimulatedRestart`]）
    CloseSimulatedPrompt,
}

/// Debug の画面で、更新の準備ができた状態にしているとき（開発ビルドだけ）。
#[derive(Debug, Clone, PartialEq)]
struct SimulatedUpdate {
    /// ダイアログとサイドバーに出す版
    version: String,
    /// 再起動のダイアログを閉じた（Later / Restart now）
    prompt_closed: bool,
}

/// 画面の状態。
#[derive(Debug, Clone, PartialEq)]
pub struct ViewState {
    screen: Screen,
    debug_enabled: bool,
    theme: ThemeMode,
    /// OS の外観。まだ分からなければ `None`
    system_dark: Option<bool>,
    update: UpdateStatus,
    /// 再起動のダイアログで Later を選んだ版
    postponed_version: Option<String>,
    /// Debug の画面で、更新の準備ができた状態にしているか
    simulated_update: Option<SimulatedUpdate>,
}

impl ViewState {
    /// 起動したときの状態。`debug_enabled` は開発ビルドかどうか（Debug の画面を出すか）。
    pub fn new(debug_enabled: bool, theme: ThemeMode, update: UpdateStatus) -> Self {
        Self {
            screen: Screen::Home,
            debug_enabled,
            theme,
            system_dark: None,
            update,
            postponed_version: None,
            simulated_update: None,
        }
    }

    /// 出来事を反映する。画面に渡す値が変わったら `true` を返す。
    pub fn apply(&mut self, event: ViewEvent) -> bool {
        let before = self.clone();
        match event {
            ViewEvent::Navigate(screen) => {
                if self.is_available(screen) {
                    self.screen = screen;
                }
            }
            ViewEvent::SelectTheme(theme) => self.theme = theme,
            ViewEvent::SystemAppearance { dark } => {
                if self.theme == ThemeMode::System {
                    self.system_dark = Some(dark);
                }
            }
            ViewEvent::Update(event) => {
                self.update = reduce_update(self.update.clone(), event);
            }
            ViewEvent::PostponeRestart { version } => match &mut self.simulated_update {
                // 本当の更新の Later として覚えない（切り替えを入れ直すと、またダイアログを出す）
                Some(simulated) => simulated.prompt_closed = true,
                None => self.postponed_version = Some(version),
            },
            ViewEvent::SimulateUpdateReady { version } => {
                if self.debug_enabled {
                    self.simulated_update = version.map(|version| SimulatedUpdate {
                        version,
                        prompt_closed: false,
                    });
                }
            }
            ViewEvent::CloseSimulatedRestart => {
                if let Some(simulated) = &mut self.simulated_update {
                    simulated.prompt_closed = true;
                }
            }
        }
        *self != before
    }

    /// 今出している画面。
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// その画面に切り替えられるか（Debug は開発ビルドだけ）。
    pub fn is_available(&self, screen: Screen) -> bool {
        screen != Screen::Debug || self.debug_enabled
    }

    /// サイドバーに並べる画面（上から順に）。
    pub fn screens(&self) -> Vec<Screen> {
        [Screen::Home, Screen::Settings, Screen::Debug]
            .into_iter()
            .filter(|screen| self.is_available(*screen))
            .collect()
    }

    pub fn debug_enabled(&self) -> bool {
        self.debug_enabled
    }

    /// 選んでいるテーマ。
    pub fn theme(&self) -> ThemeMode {
        self.theme
    }

    /// 選んでいるテーマと OS の外観から、ダークの配色で描くかを決める。
    pub fn is_dark(&self) -> bool {
        resolve_dark(self.theme, self.system_dark)
    }

    pub fn update(&self) -> &UpdateStatus {
        &self.update
    }

    /// サイドバーに Update のボタンを出すか（再起動すれば更新できるとき。Debug の画面で更新の準備が
    /// できた状態にしているときも）。
    pub fn shows_update_button(&self) -> bool {
        self.simulated_update.is_some() || matches!(self.update, UpdateStatus::Ready { .. })
    }

    /// 再起動のダイアログ（Restart now / Later）を出すか。準備できた版について、まだ Later を
    /// 選んでいなければ出す。
    pub fn prompts_restart(&self) -> bool {
        match &self.simulated_update {
            Some(simulated) => !simulated.prompt_closed,
            None => should_prompt_restart(&self.update, self.postponed_version.as_deref()),
        }
    }

    /// 再起動すれば入る版（ダイアログに出す）。準備できていなければ `None`。
    pub fn ready_version(&self) -> Option<&str> {
        match (&self.simulated_update, &self.update) {
            (Some(simulated), _) => Some(&simulated.version),
            (None, UpdateStatus::Ready { version }) => Some(version),
            _ => None,
        }
    }

    /// Debug の画面で、更新の準備ができた状態にしているか。
    pub fn simulates_update_ready(&self) -> bool {
        self.simulated_update.is_some()
    }

    /// 再起動のダイアログの Restart now ですること。
    pub fn restart_action(&self) -> RestartAction {
        if self.simulated_update.is_some() {
            RestartAction::CloseSimulatedPrompt
        } else {
            RestartAction::Apply
        }
    }
}

/// テーマと OS の外観から、ダークの配色で描くかを決める。
///
/// System のときは OS の外観に従う。OS の外観が分からなければライトにする（MUI の
/// `prefers-color-scheme` が取れないときと同じ）。
pub fn resolve_dark(theme: ThemeMode, system_dark: Option<bool>) -> bool {
    match theme {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_dark.unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(debug_enabled: bool) -> ViewState {
        ViewState::new(debug_enabled, ThemeMode::System, UpdateStatus::Idle)
    }

    #[test]
    fn starts_on_home() {
        assert_eq!(state(false).screen(), Screen::Home);
        assert_eq!(state(true).screen(), Screen::Home);
    }

    #[test]
    fn navigates_between_home_and_settings() {
        let mut view = state(false);
        assert!(view.apply(ViewEvent::Navigate(Screen::Settings)));
        assert_eq!(view.screen(), Screen::Settings);
        assert!(view.apply(ViewEvent::Navigate(Screen::Home)));
        assert_eq!(view.screen(), Screen::Home);
    }

    #[test]
    fn navigating_to_the_current_screen_changes_nothing() {
        let mut view = state(false);
        assert!(!view.apply(ViewEvent::Navigate(Screen::Home)));
        assert_eq!(view.screen(), Screen::Home);
    }

    #[test]
    fn debug_screen_is_only_in_development_builds() {
        let mut release = state(false);
        assert!(!release.apply(ViewEvent::Navigate(Screen::Debug)));
        assert_eq!(release.screen(), Screen::Home);
        assert_eq!(release.screens(), vec![Screen::Home, Screen::Settings]);

        let mut development = state(true);
        assert!(development.apply(ViewEvent::Navigate(Screen::Debug)));
        assert_eq!(development.screen(), Screen::Debug);
        assert_eq!(
            development.screens(),
            vec![Screen::Home, Screen::Settings, Screen::Debug]
        );
    }

    #[test]
    fn resolves_dark_from_theme_and_system_appearance() {
        assert!(!resolve_dark(ThemeMode::Light, Some(true)));
        assert!(!resolve_dark(ThemeMode::Light, None));
        assert!(resolve_dark(ThemeMode::Dark, Some(false)));
        assert!(resolve_dark(ThemeMode::Dark, None));
        assert!(resolve_dark(ThemeMode::System, Some(true)));
        assert!(!resolve_dark(ThemeMode::System, Some(false)));
        // OS の外観が分からなければライト
        assert!(!resolve_dark(ThemeMode::System, None));
    }

    #[test]
    fn system_theme_follows_changes_of_the_system_appearance() {
        let mut view = state(false);
        assert!(!view.is_dark());
        assert!(view.apply(ViewEvent::SystemAppearance { dark: true }));
        assert!(view.is_dark());
        assert!(view.apply(ViewEvent::SystemAppearance { dark: false }));
        assert!(!view.is_dark());
        // 同じ外観がもう一度届いても変わらない
        assert!(!view.apply(ViewEvent::SystemAppearance { dark: false }));
    }

    #[test]
    fn fixed_theme_ignores_the_window_appearance() {
        let mut view = state(false);
        view.apply(ViewEvent::SystemAppearance { dark: false });
        view.apply(ViewEvent::SelectTheme(ThemeMode::Dark));
        assert!(view.is_dark());
        // Dark に固定するとウィンドウの外観も Dark になり、その知らせが届くが、OS の外観ではない
        assert!(!view.apply(ViewEvent::SystemAppearance { dark: true }));
        assert_eq!(view.theme(), ThemeMode::Dark);

        // System に戻したら、読み直した OS の外観が届くまでは前に分かっていた外観を使う
        view.apply(ViewEvent::SelectTheme(ThemeMode::System));
        assert!(!view.is_dark());
        view.apply(ViewEvent::SystemAppearance { dark: true });
        assert!(view.is_dark());

        view.apply(ViewEvent::SelectTheme(ThemeMode::Light));
        view.apply(ViewEvent::SystemAppearance { dark: true });
        assert!(!view.is_dark());
    }

    #[test]
    fn shows_update_button_only_when_an_update_is_ready() {
        let mut view = state(false);
        assert!(!view.shows_update_button());
        view.apply(ViewEvent::Update(UpdateEvent::CheckStarted));
        view.apply(ViewEvent::Update(UpdateEvent::UpdateAvailable {
            version: "0.3.0".to_owned(),
        }));
        assert!(!view.shows_update_button());
        assert!(view.apply(ViewEvent::Update(UpdateEvent::UpdateDownloaded {
            version: "0.3.0".to_owned(),
        })));
        assert!(view.shows_update_button());
        assert_eq!(
            view.update(),
            &UpdateStatus::Ready {
                version: "0.3.0".to_owned()
            }
        );
    }

    fn ready_view(version: &str) -> ViewState {
        let mut view = state(false);
        view.apply(ViewEvent::Update(UpdateEvent::CheckStarted));
        view.apply(ViewEvent::Update(UpdateEvent::UpdateAvailable {
            version: version.to_owned(),
        }));
        view.apply(ViewEvent::Update(UpdateEvent::UpdateDownloaded {
            version: version.to_owned(),
        }));
        view
    }

    #[test]
    fn prompts_restart_once_an_update_is_ready() {
        let mut view = state(false);
        assert!(!view.prompts_restart());
        view.apply(ViewEvent::Update(UpdateEvent::CheckStarted));
        view.apply(ViewEvent::Update(UpdateEvent::UpdateAvailable {
            version: "0.3.0".to_owned(),
        }));
        assert!(!view.prompts_restart());
        assert!(ready_view("0.3.0").prompts_restart());
    }

    #[test]
    fn later_stops_prompting_for_the_same_version_but_keeps_the_button() {
        let mut view = ready_view("0.3.0");
        assert!(view.apply(ViewEvent::PostponeRestart {
            version: "0.3.0".to_owned(),
        }));
        assert!(!view.prompts_restart());
        // サイドバーの Update と、設定の Restart to update からは更新できる
        assert!(view.shows_update_button());
        // 同じ版を選び直しても変わらない
        assert!(!view.apply(ViewEvent::PostponeRestart {
            version: "0.3.0".to_owned(),
        }));
    }

    #[test]
    fn prompts_again_for_another_version() {
        let mut view = ready_view("0.3.0");
        view.apply(ViewEvent::PostponeRestart {
            version: "0.3.0".to_owned(),
        });
        view.apply(ViewEvent::Update(UpdateEvent::UpdateDownloaded {
            version: "0.3.1".to_owned(),
        }));
        assert!(view.prompts_restart());
    }

    #[test]
    fn unsupported_update_never_shows_the_button() {
        let mut view = ViewState::new(
            true,
            ThemeMode::System,
            UpdateStatus::Unsupported {
                reason: crate::update::UnsupportedReason::Development,
            },
        );
        assert!(
            !view.apply(ViewEvent::Update(UpdateEvent::UpdateDownloaded {
                version: "0.3.0".to_owned(),
            }))
        );
        assert!(!view.shows_update_button());
    }

    #[test]
    fn ready_version_is_only_set_when_an_update_is_ready() {
        assert_eq!(ready_view("0.3.0").ready_version(), Some("0.3.0"));
        let mut downloading = state(false);
        downloading.apply(ViewEvent::Update(UpdateEvent::CheckStarted));
        downloading.apply(ViewEvent::Update(UpdateEvent::UpdateAvailable {
            version: "0.3.0".to_owned(),
        }));
        assert_eq!(downloading.ready_version(), None);
        assert_eq!(state(false).ready_version(), None);
    }

    fn simulate(view: &mut ViewState, version: Option<&str>) -> bool {
        view.apply(ViewEvent::SimulateUpdateReady {
            version: version.map(str::to_owned),
        })
    }

    #[test]
    fn simulating_an_update_shows_the_button_and_the_dialog_in_development_builds() {
        let mut view = ViewState::new(
            true,
            ThemeMode::System,
            UpdateStatus::Unsupported {
                reason: crate::update::UnsupportedReason::Development,
            },
        );
        assert!(simulate(&mut view, Some("0.4.0")));
        assert!(view.simulates_update_ready());
        assert!(view.shows_update_button());
        assert!(view.prompts_restart());
        assert_eq!(view.ready_version(), Some("0.4.0"));
        assert_eq!(view.restart_action(), RestartAction::CloseSimulatedPrompt);
        // 設定の画面のアップデートのカードに出す、本当の状態は変えない
        assert!(matches!(view.update(), UpdateStatus::Unsupported { .. }));

        // 切ると、もとの状態に戻る
        assert!(simulate(&mut view, None));
        assert!(!view.simulates_update_ready());
        assert!(!view.shows_update_button());
        assert!(!view.prompts_restart());
        assert_eq!(view.ready_version(), None);
        assert_eq!(view.restart_action(), RestartAction::Apply);
    }

    #[test]
    fn release_builds_ignore_simulating_an_update() {
        let mut view = state(false);
        assert!(!simulate(&mut view, Some("0.4.0")));
        assert!(!view.simulates_update_ready());
        assert!(!view.shows_update_button());
        assert!(!view.prompts_restart());
        assert_eq!(view.restart_action(), RestartAction::Apply);
        // 本当に準備ができた更新は、今までどおり適用する
        let ready = ready_view("0.3.0");
        assert_eq!(ready.restart_action(), RestartAction::Apply);
        assert_eq!(ready.ready_version(), Some("0.3.0"));
    }

    #[test]
    fn restart_now_only_closes_the_simulated_dialog() {
        let mut view = state(true);
        simulate(&mut view, Some("0.4.0"));
        assert!(view.apply(ViewEvent::CloseSimulatedRestart));
        assert!(!view.prompts_restart());
        // Update のボタンは残る
        assert!(view.shows_update_button());
        // 入れ直すと、またダイアログを出す
        simulate(&mut view, None);
        simulate(&mut view, Some("0.4.0"));
        assert!(view.prompts_restart());
    }

    #[test]
    fn closing_the_simulated_dialog_does_nothing_without_simulation() {
        let mut view = ready_view("0.3.0");
        assert!(!view.apply(ViewEvent::CloseSimulatedRestart));
        assert!(view.prompts_restart());
    }

    #[test]
    fn later_on_the_simulated_dialog_is_not_remembered_for_real_updates() {
        let mut view = state(true);
        simulate(&mut view, Some("0.4.0"));
        assert!(view.apply(ViewEvent::PostponeRestart {
            version: "0.4.0".to_owned(),
        }));
        assert!(!view.prompts_restart());
        assert!(view.shows_update_button());
        // 入れ直すと、またダイアログを出す
        simulate(&mut view, None);
        simulate(&mut view, Some("0.4.0"));
        assert!(view.prompts_restart());
    }
}
