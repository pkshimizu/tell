//! メインウィンドウの位置・サイズ・最大化・フルスクリーンの保存と復元。
//!
//! 復元の決め方（ディスプレイが変わったときに位置を移す、画面外なら中央に置く）は
//! `tell_core::window_state` にある。ここでは winit からディスプレイの一覧を取り、Slint のウィンドウに
//! 当てはめる。
//!
//! 保存と比較は、OS のデスクトップ全体で 1 つにそろった座標で行う（[`UNITS`]）。winit と Slint は
//! 物理ピクセルを返すが、macOS の物理ピクセルはディスプレイごとに自分の倍率を掛けた値で、倍率の違う
//! ディスプレイを並べると範囲が重なる。そのため macOS では倍率で割った論理ピクセル（ポイント）に直して
//! 扱い、`LogicalPosition` / `LogicalSize` で入れる。Windows の物理ピクセルはデスクトップ全体で
//! そろっているので、そのまま使う。
//!
//! 保存先は `settings.json` の `window`（`tell_core::settings::Settings::window`）。設定のほかの項目を
//! 消したり古い値に戻したりしないよう、[`SharedSettings`] を通して保存する。保存を止めているとき
//! （`SettingsStore::can_save` が偽）や設定フォルダが分からないときは保存しない。

use std::cell::Cell;

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use tell_core::window_state::{
    Display, MIN_VALID_HEIGHT, MIN_VALID_WIDTH, Rect, SavedDisplay, WindowState,
    adjust_for_displays, is_window_state_valid,
};

use crate::AppWindow;
use crate::shared_settings::{SaveOutcome, SharedSettings};

/// 設定に保存したウィンドウの状態。無ければ `None`（既定の位置に開く）。
pub fn saved_state(settings: &SharedSettings) -> Option<WindowState> {
    settings.read(|settings| settings.window.clone())
}

/// ウィンドウの状態を `settings.json` の `window` に入れて保存する。ほかの項目は今の値のまま。
pub fn store_state(settings: &SharedSettings, state: WindowState) -> SaveOutcome {
    let save = settings
        .update(|settings| settings.window = Some(state))
        .save;
    match &save {
        SaveOutcome::Skipped => {
            tracing::warn!("Did not save the window state (saving settings is disabled)");
        }
        // 失敗は SharedSettings がログに残す
        SaveOutcome::Unchanged | SaveOutcome::Saved | SaveOutcome::Failed(_) => {}
    }
    save
}

/// 開くときの状態を決める。
///
/// - 保存した状態が今のディスプレイで見えるなら、それを使う（ディスプレイが変わっていれば移す）
/// - 保存したサイズは使えるが位置が画面外なら（ディスプレイを外したなど）、そのサイズで主ディスプレイの
///   中央に置く。最大化・フルスクリーンは保つ
/// - 保存した状態が無い・小さすぎるなら、今の大きさ（`current`）で主ディスプレイの中央に置く
pub fn plan_restore(
    saved: Option<&WindowState>,
    displays: &[Display],
    current: (i32, i32),
) -> WindowState {
    if let Some(saved) = saved
        && saved.width >= MIN_VALID_WIDTH
        && saved.height >= MIN_VALID_HEIGHT
    {
        let adjusted = adjust_for_displays(saved, displays);
        // 最大化・フルスクリーンでも、戻したときの位置が見えるかで判断する
        let normal = WindowState {
            is_maximized: false,
            is_full_screen: false,
            ..adjusted.clone()
        };
        if is_window_state_valid(&normal, displays) {
            return adjusted;
        }
        return WindowState {
            is_maximized: saved.is_maximized,
            is_full_screen: saved.is_full_screen,
            ..centered(saved.width, saved.height, displays)
        };
    }
    centered(current.0, current.1, displays)
}

/// 主ディスプレイ（無ければ最初のディスプレイ）の作業領域の中央に置いた状態。作業領域より大きければ
/// 縮める。ディスプレイが 1 つも無ければ、位置を決めない。
fn centered(width: i32, height: i32, displays: &[Display]) -> WindowState {
    let Some(display) = displays
        .iter()
        .find(|display| display.is_primary)
        .or_else(|| displays.first())
    else {
        return WindowState {
            width,
            height,
            ..WindowState::default()
        };
    };
    let area = display.work_area;
    let width = width.min(area.width);
    let height = height.min(area.height);
    WindowState {
        x: Some(area.x + (area.width - width) / 2),
        y: Some(area.y + (area.height - height) / 2),
        width,
        height,
        display: Some(SavedDisplay {
            id: display.id.clone(),
            bounds: display.bounds,
        }),
        ..WindowState::default()
    }
}

fn to_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// 保存と比較に使う座標の単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    /// 倍率で割った論理ピクセル（macOS のポイント）
    Logical,
    /// 物理ピクセル
    Physical,
}

/// この OS で使う単位。macOS のデスクトップの座標はポイントでそろっており、Windows（Per-Monitor DPI）は
/// 物理ピクセルでそろっている。
pub const UNITS: Units = if cfg!(target_os = "macos") {
    Units::Logical
} else {
    Units::Physical
};

/// 物理ピクセルの値を、保存と比較の単位に直す。`scale_factor` はその値を持つディスプレイ（ウィンドウなら
/// 今あるディスプレイ）の倍率。
// 倍率は 1 以上（分からなければ 1 とみなす）なので、割った値は i32 に収まる
#[allow(clippy::cast_possible_truncation)]
pub fn to_saved_units(value: i32, scale_factor: f64, units: Units) -> i32 {
    match units {
        Units::Logical if scale_factor > 0.0 => (f64::from(value) / scale_factor).round() as i32,
        Units::Logical | Units::Physical => value,
    }
}

/// 物理ピクセルの矩形を、保存と比較の単位に直す。
pub fn rect_to_saved_units(physical: Rect, scale_factor: f64, units: Units) -> Rect {
    Rect::new(
        to_saved_units(physical.x, scale_factor, units),
        to_saved_units(physical.y, scale_factor, units),
        to_saved_units(physical.width, scale_factor, units),
        to_saved_units(physical.height, scale_factor, units),
    )
}

/// 保存と比較の単位の位置をウィンドウに入れる。
fn set_position(window: &slint::Window, x: i32, y: i32) {
    match UNITS {
        #[allow(clippy::cast_precision_loss)]
        Units::Logical => window.set_position(LogicalPosition::new(x as f32, y as f32)),
        Units::Physical => window.set_position(PhysicalPosition::new(x, y)),
    }
}

/// 保存と比較の単位の大きさをウィンドウに入れる。
fn set_size(window: &slint::Window, width: i32, height: i32) {
    match UNITS {
        #[allow(clippy::cast_precision_loss)]
        Units::Logical => window.set_size(LogicalSize::new(width as f32, height as f32)),
        Units::Physical => window.set_size(PhysicalSize::new(
            width.unsigned_abs(),
            height.unsigned_abs(),
        )),
    }
}

/// ウィンドウの今の位置とサイズ（保存と比較の単位）。
fn window_rect(window: &slint::Window) -> Rect {
    let position = window.position();
    let size = window.size();
    rect_to_saved_units(
        Rect::new(
            position.x,
            position.y,
            to_i32(size.width),
            to_i32(size.height),
        ),
        f64::from(window.scale_factor()),
        UNITS,
    )
}

/// ディスプレイの範囲（保存と比較の単位）。winit の macOS のディスプレイの位置と大きさは、そのディスプレイ
/// 自身の倍率を掛けた物理ピクセルなので、その倍率で割る。
fn monitor_bounds(monitor: &winit::monitor::MonitorHandle) -> Rect {
    let position = monitor.position();
    let size = monitor.size();
    rect_to_saved_units(
        Rect::new(
            position.x,
            position.y,
            to_i32(size.width),
            to_i32(size.height),
        ),
        monitor.scale_factor(),
        UNITS,
    )
}

/// ディスプレイを見分ける値。winit の名前（macOS では `Monitor #41038` のような番号）を使い、
/// 無ければ位置と大きさにする。
fn monitor_id(monitor: &winit::monitor::MonitorHandle) -> String {
    monitor.name().unwrap_or_else(|| {
        let bounds = monitor_bounds(monitor);
        format!(
            "{},{} {}x{}",
            bounds.x, bounds.y, bounds.width, bounds.height
        )
    })
}

/// 今つながっているディスプレイ。winit のウィンドウがまだ無ければ空。
///
/// winit 0.30 はメニューバーやタスクバーを除いた作業領域を返さないため、作業領域はディスプレイ全体に
/// する。
fn displays(ui: &AppWindow) -> Vec<Display> {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| {
            let primary = window.primary_monitor();
            window
                .available_monitors()
                .map(|monitor| {
                    let bounds = monitor_bounds(&monitor);
                    Display {
                        id: monitor_id(&monitor),
                        bounds,
                        work_area: bounds,
                        is_primary: primary.as_ref() == Some(&monitor),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn current_display(ui: &AppWindow) -> Option<SavedDisplay> {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| {
            window.current_monitor().map(|monitor| SavedDisplay {
                id: monitor_id(&monitor),
                bounds: monitor_bounds(&monitor),
            })
        })
        .flatten()
}

/// 最大化・フルスクリーンでないときの位置とサイズを覚える。
///
/// Slint は、最大化している間は最大化した大きさを返し、元の大きさを返さないため、自分で覚えておき、
/// それを保存する。
#[derive(Default)]
pub struct WindowTracker {
    normal: Cell<Option<Rect>>,
}

impl WindowTracker {
    /// 今の位置とサイズを、最大化・フルスクリーンでなければ覚える。ウィンドウが動いたり大きさが
    /// 変わったりしたときに呼ぶ。
    pub fn record(&self, window: &slint::Window) {
        if window.is_maximized() || window.is_fullscreen() || window.is_minimized() {
            return;
        }
        self.normal.set(Some(window_rect(window)));
    }

    /// 保存する状態。
    pub fn snapshot(&self, ui: &AppWindow) -> WindowState {
        let window = ui.window();
        let maximized = window.is_maximized();
        let full_screen = window.is_fullscreen();
        if !maximized && !full_screen {
            self.record(window);
        }
        let normal = self.normal.get().unwrap_or_else(|| window_rect(window));
        WindowState {
            x: Some(normal.x),
            y: Some(normal.y),
            width: normal.width,
            height: normal.height,
            is_maximized: maximized,
            is_full_screen: full_screen,
            display: current_display(ui),
        }
    }
}

/// 表示の前に、保存した位置とサイズを入れる（表示してから動かすと、ちらつくため）。
/// 画面内かどうかの確認は、ディスプレイの一覧が取れる表示のあと（[`finish_restore`]）で行う。
pub fn restore_before_show(ui: &AppWindow, saved: Option<&WindowState>) {
    let Some(saved) = saved else {
        return;
    };
    if saved.width < MIN_VALID_WIDTH || saved.height < MIN_VALID_HEIGHT {
        return;
    }
    let window = ui.window();
    set_size(window, saved.width, saved.height);
    if let (Some(x), Some(y)) = (saved.x, saved.y) {
        set_position(window, x, y);
    }
}

/// winit のウィンドウができたあとに呼ぶ。今のディスプレイで見える位置に直し、最大化・フルスクリーンを
/// 戻す。
pub fn finish_restore(ui: &AppWindow, saved: Option<&WindowState>, tracker: &WindowTracker) {
    let window = ui.window();
    let current = window_rect(window);
    let plan = plan_restore(saved, &displays(ui), (current.width, current.height));
    set_size(window, plan.width, plan.height);
    if let (Some(x), Some(y)) = (plan.x, plan.y) {
        set_position(window, x, y);
        tracker
            .normal
            .set(Some(Rect::new(x, y, plan.width, plan.height)));
    }
    if plan.is_maximized {
        window.set_maximized(true);
    }
    if plan.is_full_screen {
        window.set_fullscreen(true);
    }
}

/// 今の状態を `settings.json` の `window` に保存する。
pub fn save(ui: &AppWindow, tracker: &WindowTracker, settings: &SharedSettings) {
    store_state(settings, tracker.snapshot(ui));
}

/// ウィンドウの移動・大きさの変更を見て、[`WindowTracker`] に覚えさせる。
pub fn handle_event(
    tracker: &WindowTracker,
    window: &slint::Window,
    event: &winit::event::WindowEvent,
) {
    if matches!(
        event,
        winit::event::WindowEvent::Moved(_) | winit::event::WindowEvent::Resized(_)
    ) {
        tracker.record(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(id: &str, bounds: Rect, is_primary: bool) -> Display {
        Display {
            id: id.to_owned(),
            bounds,
            work_area: bounds,
            is_primary,
        }
    }

    fn laptop() -> Display {
        display("built-in", Rect::new(0, 0, 2880, 1800), true)
    }

    fn external() -> Display {
        display("external", Rect::new(2880, 0, 3840, 2160), false)
    }

    fn saved_on(display: &Display, x: i32, y: i32) -> WindowState {
        WindowState {
            x: Some(x),
            y: Some(y),
            width: 2048,
            height: 1560,
            display: Some(SavedDisplay {
                id: display.id.clone(),
                bounds: display.bounds,
            }),
            ..WindowState::default()
        }
    }

    #[test]
    fn restores_the_saved_state_when_it_is_visible() {
        let saved = saved_on(&external(), 3000, 100);
        let plan = plan_restore(Some(&saved), &[laptop(), external()], (1800, 1560));
        assert_eq!(plan, saved);
    }

    #[test]
    fn centers_the_current_size_when_nothing_is_saved() {
        let plan = plan_restore(None, &[external(), laptop()], (1800, 1560));
        assert_eq!((plan.width, plan.height), (1800, 1560));
        assert_eq!(plan.x, Some((2880 - 1800) / 2));
        assert_eq!(plan.y, Some((1800 - 1560) / 2));
        assert!(!plan.is_maximized);
        assert!(!plan.is_full_screen);
    }

    #[test]
    fn moves_into_the_remaining_display_when_the_saved_one_is_removed() {
        // 外部ディスプレイに置いたまま終了し、外部ディスプレイを外して起動した
        let saved = saved_on(&external(), 2880 + 1000, 200);
        let plan = plan_restore(Some(&saved), &[laptop()], (1800, 1560));
        let laptop = laptop().bounds;
        let x = plan.x.unwrap();
        let y = plan.y.unwrap();
        assert!(x >= laptop.x && x + plan.width <= laptop.x + laptop.width);
        assert!(y >= laptop.y && y + plan.height <= laptop.y + laptop.height);
        assert_eq!((plan.width, plan.height), (2048, 1560));
    }

    #[test]
    fn centers_a_saved_window_without_display_that_is_off_screen() {
        // 保存したディスプレイが分からず、位置がどのディスプレイにも無い
        let saved = WindowState {
            x: Some(10_000),
            y: Some(10_000),
            width: 1800,
            height: 1560,
            is_maximized: true,
            ..WindowState::default()
        };
        let plan = plan_restore(Some(&saved), &[laptop()], (100, 100));
        assert_eq!(plan.x, Some((2880 - 1800) / 2));
        assert_eq!(plan.y, Some((1800 - 1560) / 2));
        assert_eq!((plan.width, plan.height), (1800, 1560));
        // 最大化は保つ
        assert!(plan.is_maximized);
    }

    #[test]
    fn checks_the_normal_position_even_when_maximized() {
        let saved = WindowState {
            x: Some(-20_000),
            y: Some(0),
            width: 1800,
            height: 1560,
            is_full_screen: true,
            ..WindowState::default()
        };
        let plan = plan_restore(Some(&saved), &[laptop()], (100, 100));
        assert_eq!(plan.x, Some((2880 - 1800) / 2));
        assert!(plan.is_full_screen);
    }

    #[test]
    fn ignores_a_saved_state_that_is_too_small() {
        let saved = WindowState {
            x: Some(0),
            y: Some(0),
            width: 100,
            height: 100,
            is_maximized: true,
            ..WindowState::default()
        };
        let plan = plan_restore(Some(&saved), &[laptop()], (1800, 1560));
        assert_eq!((plan.width, plan.height), (1800, 1560));
        assert!(!plan.is_maximized);
    }

    #[test]
    fn shrinks_to_the_work_area_when_centering() {
        let small = display("small", Rect::new(0, 0, 1280, 800), true);
        let plan = plan_restore(None, &[small], (1800, 1560));
        assert_eq!(
            plan,
            centered(
                1280,
                800,
                &[display("small", Rect::new(0, 0, 1280, 800), true)]
            )
        );
        assert_eq!((plan.x, plan.y), (Some(0), Some(0)));
        assert_eq!((plan.width, plan.height), (1280, 800));
    }

    #[test]
    fn leaves_the_position_to_the_os_without_displays() {
        let plan = plan_restore(None, &[], (1800, 1560));
        assert_eq!((plan.x, plan.y), (None, None));
        assert_eq!((plan.width, plan.height), (1800, 1560));
    }

    #[test]
    fn converts_physical_pixels_to_logical_by_the_scale_factor() {
        assert_eq!(to_saved_units(2880, 2.0, Units::Logical), 1440);
        assert_eq!(to_saved_units(-200, 2.0, Units::Logical), -100);
        assert_eq!(to_saved_units(1801, 2.0, Units::Logical), 901);
        assert_eq!(to_saved_units(1500, 1.5, Units::Logical), 1000);
        assert_eq!(to_saved_units(1440, 1.0, Units::Logical), 1440);
        // 倍率が分からなければ、そのまま
        assert_eq!(to_saved_units(1440, 0.0, Units::Logical), 1440);
    }

    #[test]
    fn keeps_physical_pixels_when_the_os_uses_them() {
        let rect = Rect::new(-1920, 0, 3840, 2160);
        assert_eq!(rect_to_saved_units(rect, 2.0, Units::Physical), rect);
    }

    #[test]
    fn uses_logical_pixels_on_macos_and_physical_pixels_elsewhere() {
        let expected = if cfg!(target_os = "macos") {
            Units::Logical
        } else {
            Units::Physical
        };
        assert_eq!(UNITS, expected);
    }

    /// macOS で、Retina のノート（倍率 2、1440×900 ポイント）の右に倍率 1 の外部ディスプレイ
    /// （3840×2160）を並べたときに winit が返す物理ピクセル。外部ディスプレイの位置は 1440 ポイント
    /// × 倍率 1 で 1440 になり、ノートの物理の範囲（0〜2880）と重なる。
    fn mixed_scale_displays() -> Vec<Display> {
        let laptop = rect_to_saved_units(Rect::new(0, 0, 2880, 1800), 2.0, Units::Logical);
        let external = rect_to_saved_units(Rect::new(1440, 0, 3840, 2160), 1.0, Units::Logical);
        vec![
            display("built-in", laptop, true),
            display("external", external, false),
        ]
    }

    #[test]
    fn displays_with_different_scale_factors_do_not_overlap_in_logical_pixels() {
        let displays = mixed_scale_displays();
        assert_eq!(displays[0].bounds, Rect::new(0, 0, 1440, 900));
        assert_eq!(displays[1].bounds, Rect::new(1440, 0, 3840, 2160));
    }

    #[test]
    fn restores_a_window_on_the_external_display_with_a_different_scale_factor() {
        let displays = mixed_scale_displays();
        // 外部ディスプレイ（倍率 1）の x=2000 にあるウィンドウ。物理ピクセルも 2000
        let saved = WindowState {
            width: 1000,
            height: 800,
            ..saved_on(&displays[1], to_saved_units(2000, 1.0, Units::Logical), 100)
        };
        let plan = plan_restore(Some(&saved), &displays, (900, 780));
        assert_eq!(plan, saved);
    }

    #[test]
    fn compares_the_minimum_size_in_logical_pixels_on_a_retina_display() {
        let displays = mixed_scale_displays();
        // ノート（倍率 2）で物理 700×500 のウィンドウは論理 350×250 で、小さすぎるので使わない
        let saved = WindowState {
            width: to_saved_units(700, 2.0, Units::Logical),
            height: to_saved_units(500, 2.0, Units::Logical),
            ..saved_on(&displays[0], 0, 0)
        };
        let plan = plan_restore(Some(&saved), &displays, (900, 780));
        assert_eq!((plan.width, plan.height), (900, 780));
    }

    mod settings_file {
        use std::fs;
        use std::path::Path;

        use tell_core::settings::{ReloadInterval, Settings, SortKey, ThemeMode};

        use super::*;
        use crate::settings_store::{SETTINGS_FILE, SettingsStore};

        fn shared_in(dir: &Path) -> std::rc::Rc<SharedSettings> {
            let mut store = SettingsStore::new(dir);
            let (settings, _) = store.load();
            SharedSettings::new(settings, Some(store))
        }

        fn load(dir: &Path) -> Settings {
            SettingsStore::new(dir).load().0
        }

        /// ウィンドウ以外の項目を入れた settings.json を置く。
        fn write_other_items(dir: &Path) -> Settings {
            let mut settings = Settings {
                theme: ThemeMode::Dark,
                ..Settings::default()
            };
            settings.pull_requests.sort_by = SortKey::Author;
            settings.pull_requests.reload_interval = ReloadInterval::Ten;
            settings.electron_import = Some(tell_core::settings::ElectronImport {
                imported_at: "2026-12-02T00:00:00.000Z".into(),
            });
            settings
                .github
                .add_account(
                    "id-alice",
                    tell_core::settings::NewAccount {
                        login: "alice".into(),
                        name: None,
                        html_url: "https://github.com/alice".into(),
                        avatar_url: None,
                        expired_at: None,
                    },
                )
                .unwrap();
            SettingsStore::new(dir).save(&settings).unwrap();
            settings
        }

        #[test]
        fn stores_only_the_window_keeping_the_other_items() {
            let dir = tempfile::tempdir().unwrap();
            let others = write_other_items(dir.path());
            let shared = shared_in(dir.path());
            let state = saved_on(&external(), 3000, 100);

            assert_eq!(store_state(&shared, state.clone()), SaveOutcome::Saved);
            let saved = load(dir.path());
            assert_eq!(
                saved,
                Settings {
                    window: Some(state.clone()),
                    ..others.clone()
                }
            );
            // 次の起動で同じ値が戻る
            assert_eq!(saved_state(&shared_in(dir.path())), Some(state.clone()));

            // 動かしてもう一度保存しても、ほかの項目は変わらない
            let moved = WindowState {
                is_maximized: true,
                ..state
            };
            store_state(&shared, moved.clone());
            assert_eq!(
                load(dir.path()),
                Settings {
                    window: Some(moved),
                    ..others
                }
            );
        }

        #[test]
        fn keeps_items_changed_after_startup() {
            let dir = tempfile::tempdir().unwrap();
            write_other_items(dir.path());
            let shared = shared_in(dir.path());
            // 起動のあとに設定の画面でテーマを変えてから、ウィンドウを閉じた
            shared.update(|settings| settings.theme = ThemeMode::Light);
            store_state(&shared, saved_on(&laptop(), 0, 0));
            let saved = load(dir.path());
            assert_eq!(saved.theme, ThemeMode::Light);
            assert_eq!(saved.github.accounts.len(), 1);
        }

        #[test]
        fn opens_at_the_default_position_without_a_saved_window() {
            let dir = tempfile::tempdir().unwrap();
            write_other_items(dir.path());
            let shared = shared_in(dir.path());
            let saved = saved_state(&shared);
            assert_eq!(saved, None);
            assert_eq!(
                plan_restore(saved.as_ref(), &[laptop()], (1800, 1560)),
                plan_restore(None, &[laptop()], (1800, 1560))
            );
            // 初めての起動（settings.json が無い）も同じ
            let empty = tempfile::tempdir().unwrap();
            assert_eq!(saved_state(&shared_in(empty.path())), None);
        }

        #[test]
        fn does_not_overwrite_the_file_when_saving_is_disabled() {
            let dir = tempfile::tempdir().unwrap();
            // settings.json がフォルダだと読めず、保存が止まる
            fs::create_dir(dir.path().join(SETTINGS_FILE)).unwrap();
            let shared = shared_in(dir.path());
            assert_eq!(
                store_state(&shared, saved_on(&laptop(), 0, 0)),
                SaveOutcome::Skipped
            );
            assert!(dir.path().join(SETTINGS_FILE).is_dir());
        }

        #[test]
        fn does_not_save_without_a_settings_folder() {
            let shared = SharedSettings::new(Settings::default(), None);
            assert_eq!(
                store_state(&shared, saved_on(&laptop(), 0, 0)),
                SaveOutcome::Skipped
            );
        }
    }
}
