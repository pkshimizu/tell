//! メインウィンドウの位置・サイズ・最大化・フルスクリーンの保存と復元。
//!
//! 復元の決め方（ディスプレイが変わったときに位置を移す、画面外なら中央に置く）は
//! `tell_core::window_state` にある。ここでは winit からディスプレイの一覧を取り、Slint のウィンドウに
//! 当てはめる。値はすべて物理ピクセル（winit のディスプレイの座標と、Slint の `Window::position` /
//! `size` が物理ピクセルのため）。
//!
//! 保存先は、`settings.json` の読み書き（#216）ができるまでの間、設定フォルダの
//! `window-state.json` にする。#216 で `settings.json` の `window` に移し、このファイルは読まなくする。

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use tell_core::window_state::{
    Display, MIN_VALID_HEIGHT, MIN_VALID_WIDTH, Rect, SavedDisplay, WindowState,
    adjust_for_displays, is_window_state_valid,
};

use crate::AppWindow;

/// 保存するファイルの名前（設定フォルダの中）。
pub const FILE_NAME: &str = "window-state.json";

/// ウィンドウの状態を保存するファイル。
pub struct WindowStateFile {
    path: PathBuf,
}

impl WindowStateFile {
    pub fn new(config_dir: &Path) -> Self {
        Self {
            path: config_dir.join(FILE_NAME),
        }
    }

    /// 読み込む。ファイルが無い・壊れているときは `None`（既定の位置に開く）。
    pub fn load(&self) -> Option<WindowState> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                eprintln!(
                    "ウィンドウの状態を読めません: {}: {error}",
                    self.path.display()
                );
                return None;
            }
        };
        match serde_json::from_str(&text) {
            Ok(state) => Some(state),
            Err(error) => {
                eprintln!(
                    "ウィンドウの状態のファイルが壊れています: {}: {error}",
                    self.path.display()
                );
                None
            }
        }
    }

    /// 保存する。書きかけのファイルを残さないよう、一時ファイルに書いてから置き換える。
    pub fn save(&self, state: &WindowState) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
        let temp = self.path.with_extension("json.tmp");
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, &self.path)
    }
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

fn monitor_bounds(monitor: &winit::monitor::MonitorHandle) -> Rect {
    let position = monitor.position();
    let size = monitor.size();
    Rect::new(
        position.x,
        position.y,
        to_i32(size.width),
        to_i32(size.height),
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
        let position = window.position();
        let size = window.size();
        self.normal.set(Some(Rect::new(
            position.x,
            position.y,
            to_i32(size.width),
            to_i32(size.height),
        )));
    }

    /// 保存する状態。
    pub fn snapshot(&self, ui: &AppWindow) -> WindowState {
        let window = ui.window();
        let maximized = window.is_maximized();
        let full_screen = window.is_fullscreen();
        if !maximized && !full_screen {
            self.record(window);
        }
        let normal = self.normal.get().unwrap_or_else(|| {
            let position = window.position();
            let size = window.size();
            Rect::new(
                position.x,
                position.y,
                to_i32(size.width),
                to_i32(size.height),
            )
        });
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
    window.set_size(PhysicalSize::new(
        saved.width.unsigned_abs(),
        saved.height.unsigned_abs(),
    ));
    if let (Some(x), Some(y)) = (saved.x, saved.y) {
        window.set_position(PhysicalPosition::new(x, y));
    }
}

/// winit のウィンドウができたあとに呼ぶ。今のディスプレイで見える位置に直し、最大化・フルスクリーンを
/// 戻す。
pub fn finish_restore(ui: &AppWindow, saved: Option<&WindowState>, tracker: &WindowTracker) {
    let window = ui.window();
    let size = window.size();
    let plan = plan_restore(
        saved,
        &displays(ui),
        (to_i32(size.width), to_i32(size.height)),
    );
    window.set_size(PhysicalSize::new(
        plan.width.unsigned_abs(),
        plan.height.unsigned_abs(),
    ));
    if let (Some(x), Some(y)) = (plan.x, plan.y) {
        window.set_position(PhysicalPosition::new(x, y));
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

/// 今の状態をファイルに保存する。
pub fn save(ui: &AppWindow, tracker: &WindowTracker, file: &WindowStateFile) {
    let state = tracker.snapshot(ui);
    if let Err(error) = file.save(&state) {
        eprintln!("ウィンドウの状態を保存できません: {error}");
    }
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

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tell-window-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saves_and_loads_the_state() {
        let dir = temp_dir("roundtrip");
        let file = WindowStateFile::new(&dir);
        assert_eq!(file.load(), None);
        let state = saved_on(&external(), 3000, 100);
        file.save(&state).unwrap();
        assert_eq!(file.load(), Some(state.clone()));
        // 上書きできる
        let moved = WindowState {
            is_maximized: true,
            ..state
        };
        file.save(&moved).unwrap();
        assert_eq!(file.load(), Some(moved));
        assert!(!dir.join("window-state.json.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignores_a_broken_file() {
        let dir = temp_dir("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE_NAME), "{ not json").unwrap();
        assert_eq!(WindowStateFile::new(&dir).load(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
