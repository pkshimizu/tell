//! ウィンドウの状態（位置・サイズ・最大化・フルスクリーン）の保存と読み込み。
//!
//! 試作では依存を増やさないよう `key=value` の行で書く。本番では `settings.json`（serde）に入れる。
//! 値はすべて物理ピクセル。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub fullscreen: bool,
}

/// ディスプレイの範囲（物理ピクセル）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowState {
    pub fn to_text(self) -> String {
        format!(
            "x={}\ny={}\nwidth={}\nheight={}\nmaximized={}\nfullscreen={}\n",
            self.x, self.y, self.width, self.height, self.maximized, self.fullscreen
        )
    }

    /// 読めない行は無視し、必須の値（位置とサイズ）が欠けていれば `None` を返す。
    pub fn parse(text: &str) -> Option<Self> {
        let (mut x, mut y, mut width, mut height) = (None, None, None, None);
        let (mut maximized, mut fullscreen) = (false, false);
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "x" => x = value.parse().ok(),
                "y" => y = value.parse().ok(),
                "width" => width = value.parse().ok().filter(|v| *v > 0),
                "height" => height = value.parse().ok().filter(|v| *v > 0),
                "maximized" => maximized = value == "true",
                "fullscreen" => fullscreen = value == "true",
                _ => {}
            }
        }
        Some(Self {
            x: x?,
            y: y?,
            width: width?,
            height: height?,
            maximized,
            fullscreen,
        })
    }

    /// ウィンドウの左上の近く（タイトルバーをつかめる範囲）が、どれかのディスプレイに入っているか。
    /// 入っていなければ、ディスプレイを外したなどで画面の外にあるので、位置は戻さない。
    pub fn is_reachable_on(&self, displays: &[Rect]) -> bool {
        const GRAB: i64 = 48;
        let (left, top) = (i64::from(self.x), i64::from(self.y));
        let right = left + i64::from(self.width).min(GRAB);
        let bottom = top + GRAB;
        displays.iter().any(|display| {
            let (dl, dt) = (i64::from(display.x), i64::from(display.y));
            let (dr, db) = (
                dl + i64::from(display.width),
                dt + i64::from(display.height),
            );
            left < dr && right > dl && top < db && bottom > dt && top >= dt
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: WindowState = WindowState {
        x: -120,
        y: 40,
        width: 1200,
        height: 860,
        maximized: true,
        fullscreen: false,
    };

    #[test]
    fn 書いた文字列を読み戻せる() {
        assert_eq!(WindowState::parse(&STATE.to_text()), Some(STATE));
    }

    #[test]
    fn 位置かサイズが欠けていれば読まない() {
        assert_eq!(WindowState::parse("x=1\ny=2\nwidth=3\n"), None);
        assert_eq!(WindowState::parse(""), None);
        assert_eq!(WindowState::parse("x=a\ny=2\nwidth=3\nheight=4"), None);
        assert_eq!(WindowState::parse("x=1\ny=2\nwidth=0\nheight=4"), None);
    }

    #[test]
    fn 知らない行と壊れた行は無視する() {
        let text = "# comment\nfoo=bar\nbroken\nx=1\ny=2\nwidth=3\nheight=4\n";
        assert_eq!(
            WindowState::parse(text),
            Some(WindowState {
                x: 1,
                y: 2,
                width: 3,
                height: 4,
                maximized: false,
                fullscreen: false,
            })
        );
    }

    fn display(x: i32, y: i32) -> Rect {
        Rect {
            x,
            y,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn 左上がディスプレイの中にあれば届く() {
        let state = WindowState {
            x: 100,
            y: 100,
            ..STATE
        };
        assert!(state.is_reachable_on(&[display(0, 0)]));
    }

    #[test]
    fn 外したディスプレイの上にあれば届かない() {
        let state = WindowState {
            x: 2000,
            y: 100,
            ..STATE
        };
        assert!(!state.is_reachable_on(&[display(0, 0)]));
        assert!(state.is_reachable_on(&[display(0, 0), display(1920, 0)]));
    }

    #[test]
    fn 少しだけ左にはみ出していても届く() {
        let state = WindowState {
            x: -20,
            y: 10,
            ..STATE
        };
        assert!(state.is_reachable_on(&[display(0, 0)]));
    }

    #[test]
    fn タイトルバーがディスプレイの上にはみ出していれば届かない() {
        let state = WindowState {
            x: 100,
            y: -30,
            ..STATE
        };
        assert!(!state.is_reachable_on(&[display(0, 0)]));
    }

    #[test]
    fn ディスプレイが取れなければ届かない() {
        assert!(!STATE.is_reachable_on(&[]));
    }
}
