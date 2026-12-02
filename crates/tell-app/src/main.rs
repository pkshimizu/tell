//! tell の Rust + Slint 版の実行ファイル。
//!
//! 今は空のウィンドウを開くだけ（#212）。画面と処理は #213 以降で足す。

// リリースのビルドでは、Windows でコンソールのウィンドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_dirs;
// 通信・保存・ログ（#216）。画面とのつなぎ込み（#217）までは、使っていない関数がある
#[allow(dead_code)]
mod credentials;
#[allow(dead_code)]
mod github_client;
mod logging;
#[allow(dead_code)]
mod migration;
#[allow(dead_code)]
mod settings_store;
#[cfg(test)]
mod test_server;
#[cfg(test)]
mod ui_rules;

use slint::ComponentHandle;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let dirs = app_dirs::resolve();
    // ログは main の終わりまで書けるよう、guard を持っておく
    let _log_guard = dirs.as_ref().and_then(|dirs| {
        logging::init(&dirs.logs)
            .inspect_err(|error| eprintln!("ログを始められません: {error}"))
            .ok()
    });
    let _startup = match (&dirs, app_dirs::electron_dir()) {
        (Some(dirs), Some(electron_dir)) => {
            tracing::info!("設定フォルダ: {}", dirs.config.display());
            tracing::info!("ログフォルダ: {}", dirs.logs.display());
            Some(migration::load_settings(
                &dirs.config,
                &electron_dir,
                &credentials::KeyringStore,
            ))
        }
        _ => {
            eprintln!("ホームフォルダが分からないため、設定フォルダを決められません");
            None
        }
    };

    let window = AppWindow::new()?;
    window.run()
}
