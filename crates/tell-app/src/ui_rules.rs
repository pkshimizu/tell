//! ui/ の決まりを確かめるテスト。
//!
//! 画面（ui/screens）は、自前の部品（ui/components）とテーマ（ui/theme.slint）、ほかの画面だけを
//! import する。std-widgets.slint などを直接使わない（CLAUDE.md の「Rust + Slint 版」）。

use std::path::{Path, PathBuf};

fn ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui")
}

/// `import { A, B } from "path";` の path を取り出す。
/// 行コメント（`//`）の中は見ない。
fn import_paths(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    let mut paths = Vec::new();
    let mut rest = code.as_str();
    while let Some(start) = rest.find("import") {
        rest = &rest[start + "import".len()..];
        let Some(end) = rest.find(';') else { break };
        let statement = &rest[..end];
        if let Some(from) = statement.rfind("from") {
            let target = statement[from + "from".len()..].trim();
            paths.push(target.trim_matches('"').to_string());
        }
        rest = &rest[end..];
    }
    paths
}

/// 画面から import してよい先か。同じフォルダのほかの画面は、ui/screens にあるものだけ認める
/// （std-widgets.slint のような Slint の部品集と見分けるため）。
fn is_allowed_screen_import(path: &str, screens_dir: &Path) -> bool {
    path.starts_with("../components/")
        || path == "../theme.slint"
        || (!path.contains('/') && path.ends_with(".slint") && screens_dir.join(path).is_file())
}

#[test]
fn import_paths_reads_each_import_statement() {
    let source = r#"
        // import { Old } from "ignored.slint";
        import { Surface } from "../components/surface.slint";
        import { Button, LineEdit } from "std-widgets.slint";
        export component A { }
    "#;
    assert_eq!(
        import_paths(source),
        vec!["../components/surface.slint", "std-widgets.slint"]
    );
}

#[test]
fn allowed_screen_imports() {
    let screens = ui_dir().join("screens");
    let allowed = |path: &str| is_allowed_screen_import(path, &screens);
    assert!(allowed("../components/surface.slint"));
    assert!(allowed("../theme.slint"));
    assert!(allowed("home-screen.slint"));
    assert!(!allowed("missing-screen.slint"));
    assert!(!allowed("std-widgets.slint"));
    assert!(!allowed("../app-window.slint"));
    assert!(!allowed("../../spikes/slint-ui/ui/theme.slint"));
}

#[test]
fn screens_use_only_own_components() {
    let screens = ui_dir().join("screens");
    let mut checked = 0;
    for entry in std::fs::read_dir(&screens).expect("ui/screens を読めません") {
        let path = entry.expect("ui/screens を読めません").path();
        if path.extension().is_none_or(|ext| ext != "slint") {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("画面のファイルを読めません");
        for import in import_paths(&source) {
            assert!(
                is_allowed_screen_import(&import, &screens),
                "{} が {import} を import しています。画面は ui/components の部品だけを使います",
                path.display()
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "ui/screens に .slint がありません");
}
