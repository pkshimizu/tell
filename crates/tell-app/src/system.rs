//! OS の機能: 外部リンクを既定のブラウザで開く（`open`）、クリップボードへのコピー（`arboard`）。
//! 結果は、種類 + 値のトーストで知らせる。

use slint::ComponentHandle;

use crate::{Actions, AppWindow, ToastKind, ToastState};

/// ブラウザで開いてよい URL か（http / https だけ。ファイルやアプリを開かせない）。
pub fn is_openable_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && !url.contains(['\n', '\r'])
}

/// URL を既定のブラウザで開く。
pub fn open_url(url: &str) -> Result<(), String> {
    if !is_openable_url(url) {
        return Err("http / https 以外の URL は開きません".to_owned());
    }
    open::that_detached(url.trim()).map_err(|error| error.to_string())
}

/// 文字をクリップボードにコピーする。
pub fn copy_text(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|error| error.to_string())
}

/// トーストを出す。
pub fn show_toast(ui: &AppWindow, kind: ToastKind, value: &str) {
    ui.global::<ToastState>().invoke_show(kind, value.into());
}

/// `Actions`（ui/components/actions.slint）を Rust につなぐ。
pub fn install(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.global::<Actions>().on_open_url(move |url| {
        if let Err(error) = open_url(&url) {
            eprintln!("リンクを開けません: {url}: {error}");
            if let Some(ui) = weak.upgrade() {
                show_toast(&ui, ToastKind::OpenUrlFailed, &url);
            }
        }
    });

    let weak = ui.as_weak();
    ui.global::<Actions>().on_copy_text(move |text| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match copy_text(&text) {
            Ok(()) => show_toast(&ui, ToastKind::Copied, ""),
            Err(error) => {
                eprintln!("クリップボードにコピーできません: {error}");
                show_toast(&ui, ToastKind::CopyFailed, &error);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_http_urls() {
        assert!(is_openable_url("https://github.com/pkshimizu/tell/pull/1"));
        assert!(is_openable_url("HTTP://example.com"));
        assert!(!is_openable_url(""));
        assert!(!is_openable_url("file:///Applications/Calculator.app"));
        assert!(!is_openable_url("javascript:alert(1)"));
        assert!(!is_openable_url("/usr/bin/open"));
        assert!(!is_openable_url("https://example.com/\nfile:///etc"));
    }

    #[test]
    fn refuses_to_open_other_schemes() {
        assert!(open_url("file:///etc/hosts").is_err());
    }
}
