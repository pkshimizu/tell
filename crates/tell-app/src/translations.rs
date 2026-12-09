//! 画面の文言の訳（#132）を確かめるテスト。
//!
//! `ui/` の `.slint` にある `@tr()` の文言のすべてに、`ui/translations/<言語>/LC_MESSAGES/tell-app.po`
//! の訳があることを確かめる（訳の抜け・`{}` の数の食い違い・使われなくなった訳を見つける）。
//! `.po` の更新の手順は CONTRIBUTING.md の「翻訳」にある。
//!
//! 訳の文脈（`msgctxt`）は、`slint-tr-extractor` と Slint の既定と同じく、`@tr()` を書いた
//! component / global の名前にする（`@tr("文脈" => "文言")` と書いたときは、その文脈）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 訳を持つ言語（`ui/translations/` のフォルダ名）。
const LANGUAGES: [&str; 1] = ["ja"];

/// 訳の文脈と文言。
type Key = (String, String);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Message {
    context: String,
    id: String,
    /// 見つけた場所（`ui/app-window.slint:12`）
    location: String,
}

fn ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui")
}

/// dir の下（サブフォルダを含む）の .slint を集める。
fn slint_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).expect("ui/ を読めません") {
        let path = entry.expect("ui/ を読めません").path();
        if path.is_dir() {
            files.extend(slint_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "slint") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// `.slint` の字句を順に読むための位置。
struct Lexer<'a> {
    chars: Vec<char>,
    position: usize,
    name: &'a str,
}

impl Lexer<'_> {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.position + offset).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(index, c)| self.peek(index) == Some(c))
    }

    fn line(&self) -> usize {
        1 + self.chars[..self.position]
            .iter()
            .filter(|c| **c == '\n')
            .count()
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some(c), _) if c.is_whitespace() => self.position += 1,
                (Some('/'), Some('/')) => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.position += 1;
                    }
                }
                (Some('/'), Some('*')) => {
                    self.position += 2;
                    while self.peek(0).is_some() && !self.starts_with("*/") {
                        self.position += 1;
                    }
                    self.position += 2;
                }
                _ => return,
            }
        }
    }

    /// `"` から始まる文字列を読み、中身（エスケープを戻したもの）を返す。`\{ }` の差し込みは、
    /// 中の式を読み飛ばして `{}` にする（`@tr()` の中では使わない）。
    fn string(&mut self) -> String {
        assert_eq!(
            self.peek(0),
            Some('"'),
            "{}: 文字列ではありません",
            self.name
        );
        self.position += 1;
        let mut text = String::new();
        loop {
            let Some(c) = self.peek(0) else {
                panic!("{}: 文字列が閉じていません", self.name);
            };
            self.position += 1;
            match c {
                '"' => return text,
                '\\' => {
                    let escaped = self.peek(0).expect("エスケープが途中で終わっています");
                    self.position += 1;
                    match escaped {
                        'n' => text.push('\n'),
                        '{' => {
                            self.skip_interpolation();
                            text.push_str("{}");
                        }
                        other => text.push(other),
                    }
                }
                other => text.push(other),
            }
        }
    }

    /// `\{` のあとの式を、対になる `}` まで読み飛ばす（式の中の文字列も読む）。式の中の `@tr()` は
    /// 取り出せないので、訳の抜けを見逃さないように panic する。
    fn skip_interpolation(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            assert!(
                !self.starts_with("@tr("),
                "{}:{}: 差し込みの中の @tr() は、このテストがまだ読めません",
                self.name,
                self.line()
            );
            match self.peek(0) {
                Some('"') => {
                    self.string();
                }
                Some(c) => {
                    self.position += 1;
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                None => panic!("{}: 差し込みが閉じていません", self.name),
            }
        }
    }

    /// 識別子（`component` の名前など）を読む。
    fn identifier(&mut self) -> String {
        let mut name = String::new();
        while let Some(c) = self
            .peek(0)
            .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        {
            name.push(c);
            self.position += 1;
        }
        name
    }
}

/// `.slint` の中の `@tr()` の文言を、書いた順に取り出す。`name` はエラーと場所の表示に使う。
fn extract(source: &str, name: &str) -> Vec<Message> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        position: 0,
        name,
    };
    let mut messages = Vec::new();
    // 今いる component / global の名前（波かっこの深さが 0 のところで宣言を読む）
    let mut context = String::new();
    let mut depth = 0;
    let mut at_word_start = true;
    loop {
        let before = lexer.position;
        lexer.skip_whitespace_and_comments();
        if lexer.position != before {
            at_word_start = true;
        }
        let Some(c) = lexer.peek(0) else {
            break;
        };
        if c == '"' {
            lexer.string();
            at_word_start = true;
            continue;
        }
        if depth == 0
            && at_word_start
            && (lexer.starts_with("component ") || lexer.starts_with("global "))
        {
            let keyword_end = if lexer.starts_with("component ") {
                "component ".len()
            } else {
                "global ".len()
            };
            lexer.position += keyword_end;
            lexer.skip_whitespace_and_comments();
            context = lexer.identifier();
            continue;
        }
        if lexer.starts_with("@tr(") {
            let line = lexer.line();
            lexer.position += "@tr(".len();
            lexer.skip_whitespace_and_comments();
            let first = lexer.string();
            lexer.skip_whitespace_and_comments();
            let (message_context, id) = if lexer.starts_with("=>") {
                lexer.position += 2;
                lexer.skip_whitespace_and_comments();
                (first, lexer.string())
            } else {
                (context.clone(), first)
            };
            lexer.skip_whitespace_and_comments();
            assert!(
                lexer.peek(0) != Some('|'),
                "{name}:{line}: 複数形の @tr() は、このテストがまだ読めません"
            );
            messages.push(Message {
                context: message_context,
                id,
                location: format!("{name}:{line}"),
            });
            at_word_start = false;
            continue;
        }
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        at_word_start = !(c.is_alphanumeric() || c == '-' || c == '_');
        lexer.position += 1;
    }
    messages
}

/// `.po` の 1 つの訳。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    context: String,
    id: String,
    translation: String,
    fuzzy: bool,
}

/// `.po` の `"..."` を読み、エスケープを戻す。
fn po_string(text: &str) -> String {
    let inner = text
        .trim()
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or_else(|| panic!(".po の文字列が読めません: {text}"));
    let mut result = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some(other) => result.push(other),
            None => {}
        }
    }
    result
}

/// `.po` を読む。ヘッダ（`msgid ""`）と、使われなくなった訳（`#~`）は除く。
fn parse_po(source: &str) -> Vec<Entry> {
    #[derive(Clone, Copy, PartialEq)]
    enum Field {
        None,
        Context,
        Id,
        Translation,
    }
    let mut entries = Vec::new();
    let mut current = Entry {
        context: String::new(),
        id: String::new(),
        translation: String::new(),
        fuzzy: false,
    };
    let mut field = Field::None;
    let mut started = false;
    let mut finish = |entry: &mut Entry, started: &mut bool| {
        if *started && !entry.id.is_empty() {
            entries.push(entry.clone());
        }
        *entry = Entry {
            context: String::new(),
            id: String::new(),
            translation: String::new(),
            fuzzy: false,
        };
        *started = false;
    };
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            finish(&mut current, &mut started);
            field = Field::None;
        } else if let Some(flags) = line.strip_prefix("#,") {
            current.fuzzy |= flags.split(',').any(|flag| flag.trim() == "fuzzy");
        } else if line.starts_with('#') {
            // 場所などのコメントと、使われなくなった訳（#~）
        } else if let Some(rest) = line.strip_prefix("msgctxt ") {
            started = true;
            field = Field::Context;
            current.context = po_string(rest);
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            started = true;
            field = Field::Id;
            current.id = po_string(rest);
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            field = Field::Translation;
            current.translation = po_string(rest);
        } else if line.starts_with('"') {
            let text = po_string(line);
            match field {
                Field::Context => current.context.push_str(&text),
                Field::Id => current.id.push_str(&text),
                Field::Translation => current.translation.push_str(&text),
                Field::None => panic!(".po の続きの行の場所が分かりません: {line}"),
            }
        } else {
            panic!(".po の行が読めません（複数形などは、このテストがまだ読めません）: {line}");
        }
    }
    finish(&mut current, &mut started);
    entries
}

/// 文言の中の差し込み（`{}`・`{0}` など）。`{{` / `}}` は差し込みではない。
fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let mut name = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    name.push(c);
                }
                found.push(name);
            }
            _ => {}
        }
    }
    found.sort();
    found
}

/// `ui/` の `@tr()` の文言のすべて（同じ文脈と文言は 1 つにまとめる）。
fn source_messages() -> BTreeMap<Key, Message> {
    let ui = ui_dir();
    let mut messages = BTreeMap::new();
    for path in slint_files(&ui) {
        let source = std::fs::read_to_string(&path).expect(".slint を読めません");
        let name = match path.strip_prefix(&ui) {
            Ok(relative) => format!("ui/{}", relative.display()),
            Err(_) => path.display().to_string(),
        };
        for message in extract(&source, &name) {
            messages
                .entry((message.context.clone(), message.id.clone()))
                .or_insert(message);
        }
    }
    messages
}

#[test]
fn every_message_is_translated() {
    let messages = source_messages();
    assert!(!messages.is_empty(), "ui/ に @tr() がありません");
    for language in LANGUAGES {
        let po = ui_dir()
            .join("translations")
            .join(language)
            .join("LC_MESSAGES/tell-app.po");
        let source = std::fs::read_to_string(&po)
            .unwrap_or_else(|error| panic!("{} を読めません: {error}", po.display()));
        let entries: BTreeMap<Key, Entry> = parse_po(&source)
            .into_iter()
            .map(|entry| ((entry.context.clone(), entry.id.clone()), entry))
            .collect();

        let mut problems = Vec::new();
        for (key, message) in &messages {
            match entries.get(key) {
                None => problems.push(format!(
                    "{}: 訳がありません: [{}] {:?}",
                    message.location, message.context, message.id
                )),
                Some(entry) if entry.translation.is_empty() => problems.push(format!(
                    "{}: 訳が空です: [{}] {:?}",
                    message.location, message.context, message.id
                )),
                Some(entry) if entry.fuzzy => problems.push(format!(
                    "{}: 訳が fuzzy のままです: [{}] {:?}",
                    message.location, message.context, message.id
                )),
                Some(entry) if placeholders(&entry.id) != placeholders(&entry.translation) => {
                    problems.push(format!(
                        "{}: 差し込み（{{}}）が訳と合いません: {:?} → {:?}",
                        message.location, entry.id, entry.translation
                    ));
                }
                Some(_) => {}
            }
        }
        let used: BTreeSet<&Key> = messages.keys().collect();
        for key in entries.keys().filter(|key| !used.contains(key)) {
            problems.push(format!(
                "使われていない訳があります（msgmerge で .po を更新してください）: [{}] {:?}",
                key.0, key.1
            ));
        }
        assert!(
            problems.is_empty(),
            "{} の訳に問題があります（CONTRIBUTING.md の「翻訳」）:\n{}",
            po.display(),
            problems.join("\n")
        );
    }
}

#[test]
fn extract_reads_contexts_and_skips_comments_and_strings() {
    let source = r#"
        // @tr("in a comment")
        /* @tr("in a block comment") */
        export global Messages {
            public pure function a() -> string {
                return @tr("Copied {}", value);
            }
        }
        export component Card inherits Rectangle {
            property <string> url: "https://example.com/@tr(\"not\")";
            Text { text: "v\{root.version}"; }
            Text { text: @tr( "Hello" ); }
            Text { text: @tr("Menu" => "Open"); }
            Text { text: @tr("Say \"hi\"\n"); }
        }
    "#;
    let found: Vec<(String, String)> = extract(source, "test.slint")
        .into_iter()
        .map(|message| (message.context, message.id))
        .collect();
    assert_eq!(
        found,
        [
            ("Messages".to_owned(), "Copied {}".to_owned()),
            ("Card".to_owned(), "Hello".to_owned()),
            ("Menu".to_owned(), "Open".to_owned()),
            ("Card".to_owned(), "Say \"hi\"\n".to_owned()),
        ]
    );
}

#[test]
#[should_panic(expected = "差し込みの中の @tr() は、このテストがまだ読めません")]
fn extract_rejects_tr_inside_interpolation() {
    let source = r#"
        export component Card inherits Rectangle {
            Text { text: "\{@tr("Foo")}: \{value}"; }
        }
    "#;
    extract(source, "test.slint");
}

#[test]
fn parse_po_reads_entries() {
    let source = r#"
msgid ""
msgstr ""
"Language: ja\n"

#: ui/app-state.slint:102
msgctxt "Messages"
msgid "Copied to clipboard"
msgstr "クリップボードにコピーしました"

#, fuzzy
msgctxt "Card"
msgid ""
"Long "
"text"
msgstr "長い"

#~ msgctxt "Old"
#~ msgid "Gone"
#~ msgstr "消えた"
"#;
    assert_eq!(
        parse_po(source),
        [
            Entry {
                context: "Messages".into(),
                id: "Copied to clipboard".into(),
                translation: "クリップボードにコピーしました".into(),
                fuzzy: false,
            },
            Entry {
                context: "Card".into(),
                id: "Long text".into(),
                translation: "長い".into(),
                fuzzy: true,
            },
        ]
    );
}

#[test]
fn placeholders_ignore_escaped_braces() {
    assert_eq!(placeholders("{} and {}"), ["", ""]);
    assert_eq!(placeholders("{1} then {0}"), ["0", "1"]);
    assert_eq!(placeholders("{{literal}} {}"), [""]);
    assert!(placeholders("none").is_empty());
}
