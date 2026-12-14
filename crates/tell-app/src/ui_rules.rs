//! ui/ の決まりを確かめるテスト。
//!
//! 画面（ui/screens）は、自前の部品（ui/components）とテーマ（ui/theme.slint）、ほかの画面だけを
//! import する。std-widgets.slint などを直接使わない（CLAUDE.md の「Rust + Slint 版」）。

use std::path::{Component, Path, PathBuf};

fn ui_dir() -> PathBuf {
    normalize(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui"))
}

/// `..` と `.` を、ファイルシステムを見ずに字面で畳む。
fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    normalized
}

/// ブロックコメント（`/* */`）を取り除く。閉じていなければ末尾までをコメントとみなす。
fn strip_block_comments(source: &str) -> String {
    let mut code = String::new();
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return code,
        }
    }
    code.push_str(rest);
    code
}

/// `import { A, B } from "path";` の path を取り出す。
/// コメント（`//`、`/* */`）の中は見ない。
fn import_paths(source: &str) -> Vec<String> {
    let code: String = strip_block_comments(source)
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

/// 画面から import してよい先か。`from_dir` は import する画面のフォルダ（ui/screens かその下）。
/// import の先を from_dir からの相対で解決し、ui/components の下・ui/theme.slint・ui/screens の下に
/// 実在する画面のどれかなら認める（std-widgets.slint のような Slint の部品集は、画面のフォルダに
/// 実在しないので認めない）。
fn is_allowed_screen_import(path: &str, from_dir: &Path) -> bool {
    let ui = ui_dir();
    let target = normalize(&from_dir.join(path));
    target.starts_with(ui.join("components"))
        || target == ui.join("theme.slint")
        || (target.starts_with(ui.join("screens"))
            && target.extension().is_some_and(|ext| ext == "slint")
            && target.is_file())
}

/// dir の下（サブフォルダを含む）の .slint を集める。
fn slint_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).expect("ui/screens を読めません") {
        let path = entry.expect("ui/screens を読めません").path();
        if path.is_dir() {
            files.extend(slint_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "slint") {
            files.push(path);
        }
    }
    files
}

#[test]
fn import_paths_reads_each_import_statement() {
    let source = r#"
        // import { Old } from "ignored.slint";
        /* import { Block } from "std-widgets.slint";
           import { Block2 } from "std-widgets.slint"; */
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
fn allowed_screen_imports_from_subfolder() {
    let settings = ui_dir().join("screens").join("settings");
    let allowed = |path: &str| is_allowed_screen_import(path, &settings);
    assert!(allowed("../../components/surface.slint"));
    assert!(allowed("../../theme.slint"));
    assert!(allowed("../home-screen.slint"));
    assert!(!allowed("../components/surface.slint"));
    assert!(!allowed("std-widgets.slint"));
    assert!(!allowed("../../app-window.slint"));
}

#[test]
fn slint_files_walks_subfolders() {
    let dir = std::env::temp_dir().join(format!("tell-ui-rules-{}", std::process::id()));
    let nested = dir.join("settings");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(dir.join("a.slint"), "").unwrap();
    std::fs::write(dir.join("note.md"), "").unwrap();
    std::fs::write(nested.join("b.slint"), "").unwrap();
    let mut found = slint_files(&dir);
    found.sort();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(found, vec![dir.join("a.slint"), nested.join("b.slint")]);
}

#[test]
fn screens_use_only_own_components() {
    let screens = ui_dir().join("screens");
    let mut checked = 0;
    for path in slint_files(&screens) {
        let from_dir = path.parent().expect("画面のフォルダが分かりません");
        let source = std::fs::read_to_string(&path).expect("画面のファイルを読めません");
        for import in import_paths(&source) {
            assert!(
                is_allowed_screen_import(&import, from_dir),
                "{} が {import} を import しています。画面は ui/components の部品だけを使います",
                path.display()
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "ui/screens に .slint がありません");
}

/// 子に `y: (parent.height - self.height) / 2` を書いて、縦の中央に手で寄せている行の番号（1 始まり）。
/// 空白の有無は問わない。`//` のあとのコメントは見ない。
/// 横並びの縦の中央は、TRow（ui/components/layout.slint）か部品の側でそろえる（CLAUDE.md の
/// 「そろえ方の決まり」1）。
fn hand_centered_lines(source: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split_once("//").map_or(*line, |(code, _)| code);
            let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
            compact.contains("y:(parent.height-self.height)/2")
        })
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn hand_centered_lines_finds_manual_vertical_centering() {
    let source = r#"
        TIcon {
            y: (parent.height - self.height) / 2;
        }
        TIcon { y:(parent.height-self.height)/2; }
        // y: (parent.height - self.height) / 2;
        TIcon { x: (parent.width - self.width) / 2; }
        TIcon { y: (parent.height - self.height) / 3; }
    "#;
    assert_eq!(hand_centered_lines(source), vec![3, 5]);
}

#[test]
fn components_do_not_center_vertically_by_hand() {
    let components = ui_dir().join("components");
    let mut checked = 0;
    for path in slint_files(&components) {
        let source = std::fs::read_to_string(&path).expect("部品のファイルを読めません");
        let lines = hand_centered_lines(&source);
        assert!(
            lines.is_empty(),
            "{} の {lines:?} 行目で、y を書いて縦の中央に寄せています。TRow（ui/components/layout.slint）を使います",
            path.display()
        );
        checked += 1;
    }
    assert!(checked > 0, "ui/components に .slint がありません");
}

/// 画面（ui/screens の全体）にも、手で縦の中央に寄せた行が無い。
#[test]
fn screens_do_not_center_vertically_by_hand() {
    let screens = ui_dir().join("screens");
    let mut checked = 0;
    for path in slint_files(&screens) {
        let source = std::fs::read_to_string(&path).expect("画面のファイルを読めません");
        let lines = hand_centered_lines(&source);
        assert!(
            lines.is_empty(),
            "{} の {lines:?} 行目で、y を書いて縦の中央に寄せています。TRow（ui/components/layout.slint）を使います",
            path.display()
        );
        checked += 1;
    }
    assert!(checked > 0, "ui/screens に .slint がありません");
}

/// `TDialog {` の数と `TDialogActions {` の数。`//` のあとのコメントとブロックコメントは見ない。
/// ダイアログの下のボタンの行は TDialogActions（ui/components/feedback.slint）で並べる（CLAUDE.md の
/// 「そろえ方の決まり」8）。
fn dialog_counts(source: &str) -> (usize, usize) {
    let code: String = strip_block_comments(source)
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    (
        compact.matches("TDialog{").count(),
        compact.matches("TDialogActions{").count(),
    )
}

#[test]
fn dialog_counts_reads_dialogs_and_action_rows() {
    let source = r#"
        a := TDialog {
            TDialogActions { cancel-text: "Close"; }
        }
        b := TDialog{
            HorizontalLayout { }
        }
        // c := TDialog { }
        /* d := TDialog { } */
    "#;
    assert_eq!(dialog_counts(source), (2, 1));
}

/// 画面とウィンドウのダイアログは、どれもボタンの行を TDialogActions で並べる。
#[test]
fn dialogs_use_dialog_actions() {
    let ui = ui_dir();
    let mut files = slint_files(&ui.join("screens"));
    files.push(ui.join("app-window.slint"));
    let mut dialogs = 0;
    for path in files {
        let source = std::fs::read_to_string(&path).expect("画面のファイルを読めません");
        let (dialog_count, actions_count) = dialog_counts(&source);
        assert_eq!(
            dialog_count,
            actions_count,
            "{} の TDialog は、下のボタンの行を TDialogActions（ui/components/feedback.slint）で並べます",
            path.display()
        );
        dialogs += dialog_count;
    }
    assert!(dialogs > 0, "ui にダイアログがありません");
}
