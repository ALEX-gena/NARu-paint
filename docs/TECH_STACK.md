# 技術選定

版とライセンスは 2026-12-24 に crates.io の登録情報で確認した。「解決済み」は、下記の組み合わせが1つの `Cargo.lock` に収まり、Linux でビルドできたことを指す。機能の動作確認とは別である。

## 言語

| 言語 | 用途 | 方針 |
|---|---|---|
| Rust (edition 2024) | 本体 | 最低版は 1.95(egui 0.38 の要求)。CI で最低版と stable の両方を確認する |
| C23 | ネイティブ連携が必要な箇所だけ | 既定では書かない。必要になった理由と代替案の検討を文書に残す |
| WGSL | シェーダー | `naga` で検証する |
| Lua | プラグイン(Phase 09) | 版は未決定 (U-12) |

Zig は導入しない。

C23 は GCC 16 と `cc` クレートの `.std("c23")` で、`nullptr`、`constexpr`、属性構文を使う関数を Rust から呼べることを確認した。MSVC の C23 対応範囲は未確認で、`clang-cl` が代替候補になる (U-15)。

## 採用ライブラリ

| クレート | 版 | 最低 Rust | ライセンス | 用途 | 導入 |
|---|---|---|---|---|---|
| wgpu | **30.0.x** | 1.87 | MIT OR Apache-2.0 | GPU | 00 |
| winit | **0.30.13** | 1.70 | Apache-2.0 | ウィンドウ | 00 |
| egui、egui-winit、egui-wgpu | 0.38.1 | 1.95 | MIT OR Apache-2.0 | UI | 00 |
| ureq (`native-tls`) | 3.6.0 | 1.85 | MIT OR Apache-2.0 | 更新の取得 | 00 |
| minisign-verify | 0.3.2 | 1.80 | MIT | 更新の署名検証 | 00 |
| sha2 | 0.11.3 | 1.88 | MIT OR Apache-2.0 | 更新の照合 | 00 |
| semver | 1.0.28 | 1.68 | MIT OR Apache-2.0 | 版の比較 | 00 |
| windows-sys | 0.61.2 | 1.71 | MIT OR Apache-2.0 | ペン入力の診断(Windows のみ)。egui-winit と同じ版 | 00 |
| egui_dock | 0.23.0 | 1.95 | MIT | ドッキング | 00 |
| glam | 0.34.4 | 1.85 | MIT OR Apache-2.0 | 数学 | 01 |
| serde | 1.0 | 1.71 | MIT OR Apache-2.0 | 直列化 | 01 |
| rusqlite (`bundled`) | 0.44.0 | 1.89 | MIT。SQLite 本体はパブリックドメイン | 設定、素材の索引 | 01 |
| tracing、tracing-subscriber | 0.1 / 0.3 | 1.71 | MIT | ログ | 01 |
| lyon | 1.0.19 | 記載なし | MIT OR Apache-2.0 | パスの三角形化 | 04 |
| resvg、usvg | 0.51.0 | 1.89 | Apache-2.0 OR MIT | SVG 読み込み | 04(アイコンで先に使う場合は 01) |
| gltf | 1.4.1 | 1.61 | MIT OR Apache-2.0 | glTF / GLB | 06 |
| mlua | 0.12.3 | 1.88 | MIT | Lua | 09 |

すべて Windows と Linux を対象に含む。Windows での動作は未検証 (V-06)。

### 版の制約

- **wgpu は 31 ではなく 30 を使う。** `egui-wgpu 0.38.1` が wgpu 30 に依存するため、31 を直接指定すると2つの版が同居し、`Device` や `TextureView` の型が一致しない。wgpu は約3か月ごとに互換性のない版を出すので、egui 側の更新に合わせて上げる。
- **winit は 0.30 系を使う。** `egui-winit 0.38.1` が 0.30.13 を要求する。ペン入力を持つ 0.31 は beta.5(2026-12-08)で、正式版ではない (U-17)。
- `wgpu`、`winit`、`egui*`、`egui_dock` は1組として同じ変更で更新する。
- workspace の `[workspace.dependencies]` に版を集め、`Cargo.lock` をコミットする。

### 採用理由

- **wgpu / WGSL**: 1つのコードで Windows の DX12・Vulkan と Linux の Vulkan を扱える。いずれも first-class 対応。
- **egui / egui_dock**: 描画に wgpu を共有でき、キャンバスのテクスチャを余分なコピーなしで画面に置ける。即時モードなので UI 側に状態を複製しにくい。日本語 IME と大きな一覧の性能は V-03、V-04 で確かめる。
- **winit を直接使い、eframe は使わない**: ペン入力のために OS メッセージとウィンドウハンドルへ触れる必要があり、再描画の時期も自分で決めたい。
- **rusqlite**: 同梱ビルドにより、配布先の SQLite の版に左右されない。

### 3D ライブラリ

`gltf 1.4.1`(2024-05-10 公開)は公開が古いが、リポジトリは 2026-05 に更新があり、archive もされていない。glTF / GLB の構造と主要な KHR 拡張を読める。描画は wgpu で自作し、別の描画エンジンは入れない。Draco や KTX2 など未対応の圧縮は V-08 で確認し、未対応なら読み込み時にエラーで知らせる。

## 検討中のライブラリ

無断で導入しない。導入時に本書へ移し、版とライセンスを確認し直す。

| 用途 | 候補 | ライセンス | 注意 | 決定 |
|---|---|---|---|---|
| ペン (Wayland / Windows) | octotablet 0.1.0 | MIT | 公開は 2024-03。X11 は未実装。リポジトリには以後の変更がある | U-03、U-04 |
| ペン (Windows) | windows 0.101 | MIT OR Apache-2.0 | Pointer API を直接呼ぶ | U-03 |
| ペン (Wintab) | wintab_lite 1.0.1 | MIT | 公開は 2024-04。DLL はドライバー側が持つ | U-03 |
| ペン (Wayland) | wayland-client 0.31、wayland-protocols 0.32 | MIT | tablet-v2 を直接扱う | U-04 |
| ペン (X11) | x11rb 0.14 | MIT OR Apache-2.0 | XInput2 | U-04 |
| ICC | moxcms 0.9.3 | BSD-3-Clause OR Apache-2.0 | Rust 実装 | U-08 |
| ICC | lcms2 6.3.0 | MIT | C ライブラリの結合 | U-08 |
| 圧縮 | zstd 0.14 / lz4_flex 0.14 | BSD-3-Clause / MIT | zstd は C を含む | U-07 |
| 構造データ | rmp-serde 1.3 | MIT | MessagePack | U-06 |
| PNG | png 0.18 | MIT OR Apache-2.0 | PNG の読み書き、`THMB` | U-21 |
| JPEG、TIFF、WebP | image 0.25 | MIT OR Apache-2.0 | 形式ごとの機能フラグで絞る。可逆・不可逆の対応は未確認 | U-21 |
| OpenRaster の入れ物 | zip 9.10 | MIT | XML の読み書きに使うクレートは未調査 | 08 の着手時 |
| 乱数 | getrandom 0.4 | MIT OR Apache-2.0 | 作品の識別子の生成 | U-21 |
| 検査値 | crc32fast 1.5 | MIT OR Apache-2.0 | NART の CRC-32 | 01 |
| 半精度 | half 2.7 | MIT OR Apache-2.0 | 16F タイルを採る場合 | U-02 |
| テキスト | parley 0.14 / cosmic-text 0.19 | いずれも MIT / Apache-2.0 | 縦書きの対応は未確認。parley は Rust 1.96 が必要 | U-09 |
| 翻訳 | fluent 0.17 | Apache-2.0 OR MIT | - | U-18 |
| エラー型 | thiserror 2.0 | MIT OR Apache-2.0 | 既に推移的依存にある | 01 |
| テスト | proptest 1.12、criterion 0.8、insta 1.49 | MIT / Apache-2.0 | dev-dependencies のみ | U-19 |
| 監査 | cargo-deny 0.22 | MIT OR Apache-2.0 | 開発用ツール。リンクしない | 01 |
| PSD 読み込み | psd 0.3.5 | MIT / Apache-2.0 | 公開は 2024-01。書き込み用ではない | U-11 |

## ライセンス

本体は GPL-3.0-or-later。FSF のライセンス一覧では、Apache-2.0、Expat (MIT)、BSD-3-Clause、Zlib、BSL-1.0、Unicode v3 は GPLv3 と両立する。Apache-2.0 は GPLv2 とは両立しないので、本体を GPL-2.0 に広げることはできない。

検証時の依存グラフ(全 OS 分)では、`epaint_default_fonts` のフォントを除き、許容的なライセンスか、それを選べる表記だった。個別に注意するもの:

| 対象 | 内容 | 対応 |
|---|---|---|
| `self_cell` | Apache-2.0 OR GPL-2.0-only | Apache-2.0 を選ぶ |
| `r-efi` | LGPL も選択肢に含む | MIT または Apache-2.0 を選ぶ |
| `webpki-root-certs` | CDLA-Permissive-2.0。ureq の `native-tls` が引き込む証明書データ | 実際の検証には OS の証明書を使う。条件は文面の同梱で、一覧に含める |
| `epaint_default_fonts` | コードの条件に加えて、OFL-1.1 と Ubuntu font licence が**同時に**適用される(選択制ではない) | GPL の配布物に同梱できるかは未確認。確認が済むまで `default_fonts` を有効にした版を配布しない。外して別のフォントを使う案を優先する (U-10)。検証版は外してあり、OS のフォントを読む |
| BSD、MIT、Apache の依存 | 著作権表示の同梱が必要 | 配布時に `scripts/third_party_licenses.py` で一覧を作り、`THIRD_PARTY_LICENSES.txt` として入れる。egui 系など、ライセンス文を同梱していないクレートは名前と表記だけが載る |
| ブラシ、3D素材、フォント、ICC | コードとは別の条件を持つ | 出典と条件が明確なものだけを同梱し、一覧に載せる |

- 依存の追加時は `cargo deny check licenses` を通す(設定は Phase 01 で追加)。
- 許可リスト方式とし、一覧にないライセンスは個別に判断する。
- GPL とプラグインの関係は U-13。法的な最終判断は専門家への確認を前提とする。

## 代替候補

| 採用 | 問題が起きたときの代替 | 切り替えの条件 |
|---|---|---|
| egui | Slint、iced | IME、アクセシビリティ、描画負荷のいずれかが V-03、V-04 で要件を満たさない |
| egui_dock | egui_tiles | 分離ウィンドウや配置保存に解決できない欠陥がある |
| wgpu | ash(Vulkan 直接) | 必要な機能が wgpu で公開されず、性能目標を満たせない |
| gltf | 自前の JSON 解析 | 必要な拡張に対応できず、上流にも入らない |

代替候補の版とライセンスは調べていない。切り替えるときは理由を報告し、合意を得る。

## 出典

- crates.io の各クレートの登録情報
- [wgpu README](https://github.com/gfx-rs/wgpu/blob/trunk/README.md): 対応環境、最低 Rust 版、公開間隔
- [winit releases](https://github.com/rust-windowing/winit/releases)
- [FSF license list](https://www.gnu.org/licenses/license-list.html)
