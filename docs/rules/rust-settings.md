# Rust 版の設定の読み書きのルール

Rust + Slint 版（`crates/tell-app`）で、設定（`settings.json`、`tell_core::settings::Settings`）を
読み書きするときに守ること。実装とレビューの観点に使う。

設定の読み書きは、`crates/tell-app/src/shared_settings.rs` の `SharedSettings` だけを通す。

## 経緯

PR #241（PR 一覧の画面）の最初の版は、独自の `AppSettings` で設定の写しを別に持ち、自分で保存していた。
設定の画面（`SharedSettings`）とは別の写しなので、片方の保存がもう片方の変更を古い値で上書きする
おそれがあった（例: 設定の画面で足したアカウントが、PR 一覧の並べ替えの保存で消える）。レビューで
major の指摘になり、`SharedSettings` に寄せて直した。同じ誤りを繰り返さないために、ここにまとめる。

## 設定は 1 か所で持つ

- 設定の値と `SettingsStore` は `SharedSettings` の 1 か所で持つ。`main.rs` で起動のときに 1 つだけ
  作り、`Rc<SharedSettings>` を画面や機能に渡して共有する。
- 画面や機能ごとに `Settings` の写しを持ち続けない。`SettingsStore` を持たない・`SettingsStore::save`
  を呼ばない。設定を表す別の型（`AppSettings` など）を作って保存しない。
- 例外は、`SharedSettings` を作る前の起動の処理（`SettingsStore::load` での読み込みと復旧、
  `migration.rs` での Electron 版の設定の取り込み）と、テストでファイルを用意したり保存された内容を
  確かめたりするとき（`SettingsStore::new(dir).load()` / `save()` を直接使う。`settings_actions.rs` の
  `saved`、`window_state.rs` の `load`・`write_other_items` など）だけ。
- 画面のスレッドだけで使う（`Rc` と `RefCell` で持っている）。別スレッドの処理から直接触らず、結果を
  画面のスレッドに戻してから読み書きする。
- 知らせの処理（`subscribe`）や長く生きるクロージャから参照するときは、循環参照にならないよう
  `Rc::downgrade` した `Weak` を持つ。

## 読むとき

- 一部だけ読むときは `read(|settings| ...)` を使う。全体の写しが要るときだけ `get()` を使う。
- `get()` で得た写しは、その場で使い捨てる。フィールドに持ち続けて、あとで書き戻さない。
- `read` のクロージャの中で `update` / `try_update` を呼ばない（値が変わると、`read` の借用が残ったまま `borrow_mut` するので panic する。値が
  変わらなければ panic しないが、それで大丈夫と判断しない）。

## 変えるとき

- 変えるときは `update` か `try_update` を通す。クロージャには今の値の写しが渡るので、**変える項目だけ**
  を書き換える。手元に持っていた古い `Settings` で丸ごと置き換えない（`*settings = mine` は禁止）。
- 失敗しうる変更（`tell_core::settings` の `add_account`・`delete_account` など `Result` を返すもの）は
  `try_update` を使う。`Err` を返せば、途中まで変えた値も捨てて何も変えない。
- 値が変わらなければ保存も知らせもしない（`SaveOutcome::Unchanged`）。呼ぶ側で比べなくてよい。

## 保存の結果を扱う

`update` / `try_update` は `Updated { value, save: SaveOutcome }` を返す。保存の結果を捨てない。

- 利用者の操作による変更（設定の画面の操作、PR 一覧の並べ替えなど）は、
  `settings_actions::check_saved(&updated.save)` で確かめ、`Err` ならその知らせ
  （`SettingsNotice::SettingsNotSaved`）をトーストで出す。`Skipped`（保存を止めている・設定フォルダが
  分からない）と `Failed` は、どちらも次の起動で残らないことを利用者に知らせる。
- 保存できないと困る変更（アカウントの登録など）は、保存できなかったら変更を取り消す
  （`settings_actions::register_account` を参照）。
- 利用者の操作でない変更（ウィンドウを閉じるときのウィンドウの状態の保存など、知らせても見られない
  もの）は、ログに残すだけでよい。`Failed` は `SharedSettings` が error でログに残すので、呼ぶ側で
  重ねて残さなくてよい。`Skipped` は `SharedSettings` では debug でしか残らないので、残したいときは
  呼ぶ側で warn にする（`window_state::store_state` を参照）。

## ほかの画面の変更に追従する

- ほかの画面での変更を表示に反映するときは、`subscribe` で知らせを受ける。起動のときに `get()` /
  `read()` で読んだ値を持ち続けて、変化を見逃さない。
- 知らせの処理の中で `update` を呼んでもよい（`SharedSettings` は借用を外してから知らせる）。ただし、
  同じ値に戻し合うような処理で知らせが続かないようにする。

## テスト

- 設定を変える処理のテストは、一時フォルダの `SettingsStore` を入れた `SharedSettings` で行い、
  保存されたファイルと `SharedSettings::get()` の両方を確かめる。
- ほかの項目を消さないこと（ある項目を保存しても、別の画面が変えた項目が残ること）と、保存できない
  とき（`Skipped`・`Failed`）の振る舞いもテストする（`shared_settings.rs`・`settings_actions.rs`・
  `window_state.rs` のテストを参照）。
