//! 画面（ui/ の .slint）を Rust のコードにし、Windows では実行ファイルのリソースを埋め込む。

use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("crates/tell-app の 2 つ上がリポジトリのルート")
        .to_path_buf();

    compile_slint(&repo_root);

    if env("CARGO_CFG_TARGET_OS") == "windows" {
        embed_windows_resources(&repo_root);
    }
}

fn compile_slint(repo_root: &Path) {
    let ui_dir = repo_root.join("ui");
    let mut config = slint_build::CompilerConfiguration::new().with_edition((1, 19));

    // 翻訳（#132）: ui/translations/<言語>/LC_MESSAGES/tell-app.po を置くと組み込む。
    // .po が 1 つも無いと slint-build がエラーにするため、あるときだけ有効にする。
    let translations_dir = ui_dir.join("translations");
    println!("cargo:rerun-if-changed={}", translations_dir.display());
    if has_translations(&translations_dir, &env("CARGO_PKG_NAME")) {
        config = config.with_bundled_translations(translations_dir);
    }

    slint_build::compile_with_config(ui_dir.join("app-window.slint"), config)
        .expect("Slint のコンパイルに失敗しました");
}

/// `<dir>/<言語>/LC_MESSAGES/<domain>.po` が 1 つでもあるか。
fn has_translations(dir: &Path, domain: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .path()
            .join("LC_MESSAGES")
            .join(format!("{domain}.po"))
            .is_file()
    })
}

/// アイコンと版（Cargo.toml の version から winresource が入れる）を実行ファイルに埋め込む。
fn embed_windows_resources(repo_root: &Path) {
    let icon = repo_root.join("assets").join("icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(
            icon.to_str()
                .expect("アイコンのパスが UTF-8 ではありません"),
        )
        .set("ProductName", "tell")
        .set("FileDescription", "tell")
        .set("InternalName", "tell")
        .set("OriginalFilename", "tell.exe");
    resource
        .compile()
        .expect("Windows のリソースの埋め込みに失敗しました");
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("環境変数 {name} がありません"))
}
