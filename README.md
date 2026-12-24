# NARu-paint

Windows / Linux 向けのペイントソフト。イラスト、漫画、2Dアニメーション、3Dモデルを使った作画補助を1つの環境で扱うことを目指す。

現在は技術検証の段階で、ペイント機能はまだない。

## 文書

| 文書 | 内容 |
|---|---|
| [PROJECT_SPEC](docs/PROJECT_SPEC.md) | 製品仕様 |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | 全体構造、依存関係、スレッド、Undo |
| [TECH_STACK](docs/TECH_STACK.md) | 使用技術、版、ライセンス |
| [MODULE_DESIGN](docs/MODULE_DESIGN.md) | 各クレートの責任とAPI案 |
| [RENDERING_ENGINE](docs/RENDERING_ENGINE.md) | GPU描画 |
| [BRUSH_ENGINE](docs/BRUSH_ENGINE.md) | ブラシ |
| [TABLET_INPUT](docs/TABLET_INPUT.md) | ペン入力 |
| [FILE_FORMAT](docs/FILE_FORMAT.md) | NART形式 |
| [UI_DESIGN](docs/UI_DESIGN.md) | 画面と操作 |
| [UPDATE](docs/UPDATE.md) | 自動更新 |
| [PLUGIN_API](docs/PLUGIN_API.md) | プラグイン |
| [TESTING](docs/TESTING.md) | テストとCI |
| [DEVELOPMENT_ROADMAP](docs/DEVELOPMENT_ROADMAP.md) | 開発計画、技術検証、未決定事項 |

## ビルド

Rust 1.95 以降が必要。

```sh
cargo build --release
```

実行ファイルは `target/release/naru-paint` にできる。今は環境を表示する動作確認用の窓が開くだけで、絵は描けない。起動に失敗したときは、一時フォルダーの `naru-paint-error.txt` に理由を書く。

## ライセンス

GPL-3.0-or-later。作品の制作と販売など、商用利用に制限はない。
