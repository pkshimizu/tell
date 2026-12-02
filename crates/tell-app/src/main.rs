//! tell の Rust + Slint 版の実行ファイル。
//!
//! 今は空のウィンドウを開くだけ（#212）。画面と処理は #213 以降で足す。

// リリースのビルドでは、Windows でコンソールのウィンドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_dirs;
#[cfg(test)]
mod ui_rules;

use slint::ComponentHandle;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    match app_dirs::resolve() {
        Some(dirs) => {
            eprintln!("設定フォルダ: {}", dirs.config.display());
            eprintln!("ログフォルダ: {}", dirs.logs.display());
        }
        None => eprintln!("ホームフォルダが分からないため、設定フォルダを決められません"),
    }

    let window = AppWindow::new()?;
    window.run()
}
