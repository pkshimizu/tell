# アイコン

画面で使うアイコン（SVG）。`ui/components/icon.slint` の `TIcon` から使い、色は `colorize` で付ける。

- 形は Material Design Icons（Google、Apache License 2.0）のパスを使っている。今の Electron 版も
  MUI 経由で同じアイコンを使っている
- 足すときは 24×24 の viewBox で、1 色（塗り）のパスにする
- GitHub のロゴ（`github.svg`）は Material Design Icons（Pictogrammers、Apache License 2.0）の形を使っている
