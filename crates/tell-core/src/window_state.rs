//! メインウィンドウの位置とサイズの復元。
//!
//! Electron 版の `src/main/services/window-state-service.ts` の復元の処理を移したもの。保存した状態と、
//! 今のディスプレイの構成から、開くときの位置とサイズを決める。
//!
//! - 保存したディスプレイが今もあれば（同じ ID か、同じサイズ）、そのディスプレイの中の同じ位置に戻す
//! - 無ければ、保存したディスプレイの中心に一番近いディスプレイへ、割合で位置を移して画面内に収める
//! - 移したあとも画面に十分に出ていなければ（小さすぎる・はみ出している）、主ディスプレイの中央に置く
//!
//! ディスプレイの一覧とウィンドウの状態は、呼び出し側（tell-app）が Slint / winit から取って渡す。
//!
//! 座標と大きさの単位は、OS のデスクトップ全体で 1 つにそろった座標（macOS は論理ピクセル＝ポイント、
//! Windows は物理ピクセル）。ディスプレイの一覧・保存する状態・しきい値（`MIN_VALID_WIDTH` など）は
//! すべてこの単位で扱う。変換は tell-app の `window_state` で行う。

use serde::{Deserialize, Serialize};

/// 状態が無いときのウィンドウの幅。
pub const DEFAULT_WIDTH: i32 = 1024;
/// 状態が無いときのウィンドウの高さ。
pub const DEFAULT_HEIGHT: i32 = 768;
/// これより小さいウィンドウの状態は使わない（幅）。
pub const MIN_VALID_WIDTH: i32 = 400;
/// これより小さいウィンドウの状態は使わない（高さ）。
pub const MIN_VALID_HEIGHT: i32 = 300;
/// ウィンドウがどれかのディスプレイと、縦横ともこれだけ重なっていれば画面内とみなす。
pub const MIN_VISIBLE_OVERLAP: i32 = 100;
/// 中央に置くとき、作業領域に対するウィンドウの大きさの上限の割合。
const CENTERED_MAX_RATIO: f64 = 0.8;

/// 画面上の矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn center(&self) -> (f64, f64) {
        (
            f64::from(self.x) + f64::from(self.width) / 2.0,
            f64::from(self.y) + f64::from(self.height) / 2.0,
        )
    }
}

/// 今つながっているディスプレイ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// ディスプレイを見分ける値（再起動しても変わらないもの。winit のモニターの名前など）
    pub id: String,
    /// ディスプレイ全体の範囲
    pub bounds: Rect,
    /// メニューバーやタスクバーを除いた、ウィンドウを置ける範囲
    pub work_area: Rect,
    /// 主ディスプレイか
    pub is_primary: bool,
}

/// 保存したときにウィンドウがあったディスプレイ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDisplay {
    pub id: String,
    pub bounds: Rect,
}

/// 保存するウィンドウの状態（`settings.json` の `window`）。
///
/// 位置と大きさの単位は、モジュールの説明のとおり macOS は論理ピクセル、Windows は物理ピクセル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    /// 位置。無いときは OS に任せる
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub is_maximized: bool,
    #[serde(default)]
    pub is_full_screen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<SavedDisplay>,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            is_maximized: false,
            is_full_screen: false,
            display: None,
        }
    }
}

/// 開くときのウィンドウの状態を決める。
///
/// 保存した状態が無い、または今のディスプレイの構成で画面に十分に出ないときは、主ディスプレイの中央に
/// 置く。
pub fn restore_window_state(saved: Option<&WindowState>, displays: &[Display]) -> WindowState {
    if let Some(saved) = saved {
        let adjusted = adjust_for_displays(saved, displays);
        if is_window_state_valid(&adjusted, displays) {
            return adjusted;
        }
    }
    centered_window_state(displays)
}

/// 主ディスプレイ（無ければ最初のディスプレイ）の作業領域の中央に置いた状態。
///
/// ディスプレイが 1 つも無いときは、位置を決めずに既定のサイズだけを返す。
pub fn centered_window_state(displays: &[Display]) -> WindowState {
    let Some(primary) = displays
        .iter()
        .find(|display| display.is_primary)
        .or_else(|| displays.first())
    else {
        return WindowState::default();
    };
    let work_area = primary.work_area;
    let width = scaled_min(DEFAULT_WIDTH, work_area.width);
    let height = scaled_min(DEFAULT_HEIGHT, work_area.height);
    WindowState {
        x: Some(round(
            f64::from(work_area.x) + f64::from(work_area.width - width) / 2.0,
        )),
        y: Some(round(
            f64::from(work_area.y) + f64::from(work_area.height - height) / 2.0,
        )),
        width,
        height,
        ..WindowState::default()
    }
}

/// 既定のサイズと、作業領域の 8 割の小さいほう。
fn scaled_min(default: i32, available: i32) -> i32 {
    let limit = round(f64::from(available) * CENTERED_MAX_RATIO);
    default.min(limit)
}

/// 保存した状態を、今のディスプレイの構成に合わせて移す。
///
/// 保存したディスプレイか位置が無いとき、ディスプレイが 1 つも無いときは、そのまま返す。
pub fn adjust_for_displays(saved: &WindowState, displays: &[Display]) -> WindowState {
    let (Some(saved_display), Some(x), Some(y)) = (&saved.display, saved.x, saved.y) else {
        return saved.clone();
    };
    let saved_bounds = saved_display.bounds;

    // 同じ ID のディスプレイ、無ければ同じサイズのディスプレイ
    let matching = displays
        .iter()
        .find(|display| display.id == saved_display.id)
        .or_else(|| {
            displays.iter().find(|display| {
                display.bounds.width == saved_bounds.width
                    && display.bounds.height == saved_bounds.height
            })
        });

    if let Some(display) = matching {
        // ディスプレイの中の位置をそのまま保つ
        return WindowState {
            x: Some(display.bounds.x + (x - saved_bounds.x)),
            y: Some(display.bounds.y + (y - saved_bounds.y)),
            display: Some(saved_display_of(display)),
            ..saved.clone()
        };
    }

    // 保存したディスプレイの中心に一番近いディスプレイへ移す
    let (saved_cx, saved_cy) = saved_bounds.center();
    let Some(closest) = displays.iter().min_by(|a, b| {
        let distance = |display: &Display| {
            let (cx, cy) = display.bounds.center();
            (cx - saved_cx).hypot(cy - saved_cy)
        };
        distance(a).total_cmp(&distance(b))
    }) else {
        return saved.clone();
    };
    let bounds = closest.bounds;

    // ディスプレイの中での位置を割合で移し、ウィンドウがはみ出さないように収める
    let relative_x = f64::from(x - saved_bounds.x) / f64::from(saved_bounds.width);
    let relative_y = f64::from(y - saved_bounds.y) / f64::from(saved_bounds.height);
    let new_x = f64::from(bounds.x) + relative_x * f64::from(bounds.width);
    let new_y = f64::from(bounds.y) + relative_y * f64::from(bounds.height);
    let max_x = f64::from(bounds.x + bounds.width - saved.width);
    let max_y = f64::from(bounds.y + bounds.height - saved.height);

    WindowState {
        x: Some(round(f64::from(bounds.x).max(new_x.min(max_x)))),
        y: Some(round(f64::from(bounds.y).max(new_y.min(max_y)))),
        display: Some(saved_display_of(closest)),
        ..saved.clone()
    }
}

/// ウィンドウの状態をそのまま使ってよいか。
///
/// 小さすぎるものは使わない。最大化・フルスクリーンなら位置は問わない。それ以外は、どれかの
/// ディスプレイと縦横とも [`MIN_VISIBLE_OVERLAP`] 以上重なっていれば使う。
pub fn is_window_state_valid(state: &WindowState, displays: &[Display]) -> bool {
    if state.width < MIN_VALID_WIDTH || state.height < MIN_VALID_HEIGHT {
        return false;
    }
    if state.is_maximized || state.is_full_screen {
        return true;
    }
    let (Some(x), Some(y)) = (state.x, state.y) else {
        return false;
    };
    let window = Rect::new(x, y, state.width, state.height);
    displays.iter().any(|display| {
        let (overlap_x, overlap_y) = overlap(&window, &display.bounds);
        overlap_x >= MIN_VISIBLE_OVERLAP && overlap_y >= MIN_VISIBLE_OVERLAP
    })
}

/// 2 つの矩形が重なる幅と高さ（重ならなければ 0 以下）。
fn overlap(a: &Rect, b: &Rect) -> (i32, i32) {
    let x = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let y = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    (x, y)
}

fn saved_display_of(display: &Display) -> SavedDisplay {
    SavedDisplay {
        id: display.id.clone(),
        bounds: display.bounds,
    }
}

/// JavaScript の `Math.round` と同じ丸め（.5 は正の方向へ）。
fn round(value: f64) -> i32 {
    // 画面の座標は i32 に収まる範囲なので、飽和する `as` の変換でよい
    (value + 0.5).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(id: &str, bounds: Rect, is_primary: bool) -> Display {
        Display {
            id: id.to_owned(),
            bounds,
            // メニューバーの分だけ上を空ける
            work_area: Rect::new(bounds.x, bounds.y + 25, bounds.width, bounds.height - 25),
            is_primary,
        }
    }

    fn laptop() -> Display {
        display("built-in", Rect::new(0, 0, 1440, 900), true)
    }

    fn external_right() -> Display {
        display("external", Rect::new(1440, 0, 2560, 1440), false)
    }

    fn saved_on(display: &Display, x: i32, y: i32) -> WindowState {
        WindowState {
            x: Some(x),
            y: Some(y),
            width: 1000,
            height: 700,
            display: Some(saved_display_of(display)),
            ..WindowState::default()
        }
    }

    #[test]
    fn centers_on_primary_work_area_when_nothing_is_saved() {
        let displays = [external_right(), laptop()];
        let state = restore_window_state(None, &displays);
        // 1440 * 0.8 = 1152 > 1024、875 * 0.8 = 700 < 768
        assert_eq!(state.width, 1024);
        assert_eq!(state.height, 700);
        assert_eq!(state.x, Some((1440 - 1024) / 2));
        // 25 + 175 / 2 = 112.5 は 113 に丸める
        assert_eq!(state.y, Some(113));
        assert!(!state.is_maximized);
        assert!(!state.is_full_screen);
        assert_eq!(state.display, None);
    }

    #[test]
    fn centers_on_first_display_when_none_is_primary() {
        let mut only = external_right();
        only.is_primary = false;
        let state = centered_window_state(&[only]);
        assert_eq!(state.width, 1024);
        assert_eq!(state.height, 768);
        assert_eq!(state.x, Some(1440 + (2560 - 1024) / 2));
        // 25 + 647 / 2 = 348.5 は 349 に丸める
        assert_eq!(state.y, Some(349));
    }

    #[test]
    fn returns_default_size_without_position_when_there_are_no_displays() {
        assert_eq!(restore_window_state(None, &[]), WindowState::default());
        let saved = saved_on(&laptop(), 100, 100);
        assert_eq!(
            restore_window_state(Some(&saved), &[]),
            WindowState::default()
        );
    }

    #[test]
    fn restores_the_same_position_on_the_same_display() {
        let displays = [laptop(), external_right()];
        let saved = saved_on(&external_right(), 1600, 200);
        assert_eq!(restore_window_state(Some(&saved), &displays), saved);
    }

    #[test]
    fn follows_the_display_when_it_moves_to_another_position() {
        // 外部ディスプレイを左側に並べ替えた
        let moved = display("external", Rect::new(-2560, 0, 2560, 1440), false);
        let displays = [laptop(), moved.clone()];
        let saved = saved_on(&external_right(), 1600, 200);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.x, Some(-2560 + 160));
        assert_eq!(state.y, Some(200));
        assert_eq!(state.display, Some(saved_display_of(&moved)));
        assert_eq!((state.width, state.height), (1000, 700));
    }

    #[test]
    fn matches_a_display_of_the_same_size_when_the_id_changed() {
        let renamed = display("external-2", Rect::new(0, -1440, 2560, 1440), false);
        let displays = [laptop(), renamed.clone()];
        let saved = saved_on(&external_right(), 1600, 200);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.x, Some(160));
        assert_eq!(state.y, Some(-1440 + 200));
        assert_eq!(state.display, Some(saved_display_of(&renamed)));
    }

    #[test]
    fn prefers_the_same_id_over_the_same_size() {
        let same_size = display("other", Rect::new(-2560, 0, 2560, 1440), false);
        let same_id = display("external", Rect::new(1440, 0, 2560, 1440), false);
        let displays = [laptop(), same_size, same_id.clone()];
        let saved = saved_on(&external_right(), 1600, 200);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.display, Some(saved_display_of(&same_id)));
        assert_eq!(state.x, Some(1600));
    }

    #[test]
    fn moves_to_the_closest_display_when_the_saved_one_is_gone() {
        // 外部ディスプレイを外し、別のサイズのディスプレイを右側につないだ
        let other = display("projector", Rect::new(1440, 0, 1920, 1080), false);
        let displays = [laptop(), other.clone()];
        // 外部ディスプレイの中の (25%, 25%) の位置
        let saved = saved_on(&external_right(), 1440 + 640, 360);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.display, Some(saved_display_of(&other)));
        assert_eq!(state.x, Some(1440 + 480));
        assert_eq!(state.y, Some(270));
        assert_eq!((state.width, state.height), (1000, 700));
    }

    #[test]
    fn keeps_the_window_inside_the_closest_display() {
        let other = display("projector", Rect::new(1440, 0, 1920, 1080), false);
        let displays = [laptop(), other];
        // 外部ディスプレイの右下の端
        let saved = saved_on(&external_right(), 1440 + 2400, 1300);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.x, Some(1440 + 1920 - 1000));
        assert_eq!(state.y, Some(1080 - 700));
    }

    #[test]
    fn moves_to_the_only_remaining_display() {
        let displays = [laptop()];
        let saved = saved_on(&external_right(), 1440 + 1280, 720);
        let state = restore_window_state(Some(&saved), &displays);
        assert_eq!(state.display, Some(saved_display_of(&laptop())));
        // 50% の位置（720, 450）から、はみ出さないように左上へ寄せる
        assert_eq!(state.x, Some(1440 - 1000));
        assert_eq!(state.y, Some(900 - 700));
    }

    #[test]
    fn keeps_a_state_without_display_as_saved_when_it_is_on_screen() {
        let saved = WindowState {
            display: None,
            ..saved_on(&laptop(), 100, 100)
        };
        assert_eq!(restore_window_state(Some(&saved), &[laptop()]), saved);
    }

    #[test]
    fn centers_a_state_without_display_that_is_off_screen() {
        let saved = WindowState {
            display: None,
            ..saved_on(&laptop(), 5000, 5000)
        };
        assert_eq!(
            restore_window_state(Some(&saved), &[laptop()]),
            centered_window_state(&[laptop()])
        );
    }

    #[test]
    fn centers_a_state_without_position() {
        let saved = WindowState {
            x: None,
            y: None,
            ..saved_on(&laptop(), 0, 0)
        };
        assert_eq!(
            restore_window_state(Some(&saved), &[laptop()]),
            centered_window_state(&[laptop()])
        );
    }

    #[test]
    fn centers_a_window_that_is_too_small() {
        for (width, height) in [(399, 700), (1000, 299)] {
            let saved = WindowState {
                width,
                height,
                ..saved_on(&laptop(), 100, 100)
            };
            assert_eq!(
                restore_window_state(Some(&saved), &[laptop()]),
                centered_window_state(&[laptop()]),
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn accepts_maximized_or_full_screen_without_position() {
        for (is_maximized, is_full_screen) in [(true, false), (false, true)] {
            let state = WindowState {
                x: None,
                y: None,
                is_maximized,
                is_full_screen,
                ..WindowState::default()
            };
            assert!(is_window_state_valid(&state, &[]));
        }
    }

    #[test]
    fn requires_100_pixels_visible_in_both_directions() {
        let displays = [laptop()];
        let at = |x: i32, y: i32| WindowState {
            x: Some(x),
            y: Some(y),
            width: 1000,
            height: 700,
            ..WindowState::default()
        };
        // 右に 100 px だけ出ている
        assert!(is_window_state_valid(&at(1340, 0), &displays));
        assert!(!is_window_state_valid(&at(1341, 0), &displays));
        // 下に 100 px だけ出ている
        assert!(is_window_state_valid(&at(0, 800), &displays));
        assert!(!is_window_state_valid(&at(0, 801), &displays));
        // 左上にはみ出している
        assert!(is_window_state_valid(&at(-900, -600), &displays));
        assert!(!is_window_state_valid(&at(-901, -600), &displays));
    }

    #[test]
    fn accepts_a_window_visible_on_any_display() {
        let displays = [laptop(), external_right()];
        let state = WindowState {
            x: Some(3000),
            y: Some(1000),
            width: 1000,
            height: 700,
            ..WindowState::default()
        };
        assert!(is_window_state_valid(&state, &displays));
        assert!(!is_window_state_valid(&state, &[laptop()]));
    }

    #[test]
    fn rounds_like_javascript() {
        assert_eq!(round(1.5), 2);
        assert_eq!(round(-1.5), -1);
        assert_eq!(round(2.4), 2);
    }

    #[test]
    fn window_state_round_trips_through_json() {
        let state = saved_on(&external_right(), 1600, 200);
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<WindowState>(&json).unwrap(), state);

        let minimal: WindowState = serde_json::from_str(r#"{"width":900,"height":780}"#).unwrap();
        assert_eq!(
            minimal,
            WindowState {
                width: 900,
                height: 780,
                ..WindowState::default()
            }
        );
    }
}
