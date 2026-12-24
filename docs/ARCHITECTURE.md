# システムアーキテクチャ

## 原則

1. 作品データの正本は CPU 側の `Document` にある。GPU の内容はいつでも作り直せるキャッシュとする。
2. `Document` を変更できるのはメインスレッドだけ。他のスレッドは不変のスナップショットを受け取る。
3. 変更はすべて `Edit` を通し、同時に Undo の情報と変更範囲を得る。
4. エンジン同士は直接呼び合わない。組み合わせるのは `naru-app` の仕事とする。例外は `naru-canvas` → `naru-layer` の1本だけ。
5. egui の型は `naru-ui` と実行ファイルの外へ、wgpu の型は GPU を扱うクレートの外へ出さない。
6. OS 固有のコードは `naru-platform` に置く。

## 全体構造

```mermaid
flowchart TB
    bin["naru-paint(実行ファイル)"] --> ui["naru-ui"]
    bin --> app["naru-app"]
    bin --> platform["naru-platform"]
    ui --> app
    app --> engines["各エンジン"]
    app --> platform
    engines --> document["naru-document"]
    engines --> gpu["naru-gpu(必要なものだけ)"]
    document --> core["naru-core"]
    gpu --> core
    platform --> core
```

## モジュール構成

```text
NARu-paint/
├── Cargo.toml              workspace
├── apps/naru-paint/        実行ファイル。イベントループと組み立て
├── crates/
│   ├── naru-core/          ID、座標、矩形、入力サンプルの型
│   ├── naru-document/      作品データ、タイル、Edit、履歴
│   ├── naru-gpu/           デバイス、タイルアトラス、読み戻し
│   ├── naru-platform/      ペン入力、ファイル置換、保存場所
│   ├── naru-update/        更新の確認、取得、入れ替え
│   ├── naru-color/         naru-brush/      naru-layer/
│   ├── naru-canvas/        naru-vector/     naru-ruler/
│   ├── naru-scene3d/       naru-animation/  naru-comic/
│   ├── naru-file/          naru-plugin/
│   ├── naru-app/           セッション、ツール、ジョブ、設定
│   └── naru-ui/            egui の画面
└── docs/
```

クレートは中身を実装するフェーズで作る。空のクレートを先に並べない。

要求された 12 システムのほかに 6 つを置く理由:

| クレート | 理由 |
|---|---|
| `naru-core` | 座標や ID を全体で共有し、エンジン間の依存を防ぐ |
| `naru-document` | 作品データを1か所にまとめ、GPU・UI・ファイル形式から切り離す |
| `naru-gpu` | デバイス喪失、メモリー上限、アトラスを一括で扱う |
| `naru-platform` | OS の差を隔離する |
| `naru-update` | 通信と実行ファイルの入れ替えを1か所に閉じ込める |
| `naru-app` | エンジンを組み合わせる層。UI なしで動かせるので結合テストの対象になる |

## 依存関係

行が依存する側。これ以外の workspace 内依存は禁止する。

| クレート | 依存してよい workspace クレート |
|---|---|
| `naru-core` | なし |
| `naru-color` | core |
| `naru-gpu` | core |
| `naru-platform` | core |
| `naru-update` | core |
| `naru-document` | core、color |
| `naru-brush` | core、color、document、gpu |
| `naru-layer` | core、color、document |
| `naru-vector` | core、document |
| `naru-ruler` | core、document |
| `naru-animation` | core、document |
| `naru-comic` | core、document |
| `naru-scene3d` | core、document、gpu |
| `naru-canvas` | core、color、document、layer、gpu |
| `naru-file` | core、color、document |
| `naru-plugin` | core、document |
| `naru-app` | ui と実行ファイルを除く全クレート |
| `naru-ui` | core、color、document、app |
| `naru-paint` | app、ui、platform、update、gpu、core |

上から順に並べると、どの依存も自分より上の行だけを向くため循環しない。Cargo もパッケージ間の通常依存の循環を拒否する。表との一致は `cargo tree` の出力を使う検査を CI に置いて確かめる (V-01)。

`naru-document` は形や値の定義だけを持ち、三角形化、3D 描画、タイムライン評価などの処理は各エンジンが持つ。これにより、`naru-file` は全エンジンに依存せずに作品全体を保存できる。

## データフロー

### 描画

```mermaid
sequenceDiagram
    participant P as naru-platform
    participant A as naru-app
    participant R as naru-ruler
    participant B as naru-brush
    participant G as naru-gpu
    participant C as naru-canvas
    participant D as naru-document
    P->>A: PenSample の列(ウィンドウ座標)
    A->>C: 作品座標へ変換(Viewport)
    A->>B: Smoother で手ブレ補正
    A->>R: 補正後の点を吸着
    A->>B: Stroke に点を追加し、ダブを生成
    B->>G: ダブをストローク用タイルに描画
    A->>C: 変更範囲を通知し、合成して表示
    Note over A,B: ペンを離す
    B->>G: レイヤーへ合成し、読み戻しを要求
    G-->>A: CPU タイル
    A->>D: Edit を適用(履歴に 1 件)
```

`naru-app` が仲介するので、`naru-brush` は定規も画面も知らない。座標は受信した時点の `Viewport` で変換し、以後の処理と描き直し用の記録は作品座標の `StrokePoint` で行う。描いている途中に表示を動かしても、線の位置は変わらない。

### 読み込みと保存

- 読み込み: ワーカーがファイルを読んで `Document` を組み立て、完成したものだけをメインスレッドへ渡す。途中で失敗しても、開いている作品は変わらない。
- 保存: メインスレッドが未確定のストロークを確定させてからスナップショットを取り、ワーカーが符号化して書く。タイルは `Arc` 共有なので複製しない。

## イベントシステム

全体で使う発行・購読バスは作らない。流れが追いにくく、再入の問題を招くため、方向ごとに型を分ける。

| 型 | 向き | 例 | 渡し方 |
|---|---|---|---|
| `InputEvent` | platform → app | ペン、キー、ウィンドウ | 有限長キュー |
| `AppCommand` | ui → app | 新規作成、レイヤー追加、Undo | フレーム末にまとめて渡す `Vec` |
| `DocumentChange` | document → app | 変更タイル、レイヤー木の変化 | `Document::apply` の戻り値 |
| `JobEvent` | worker → app | 進捗、完了、失敗 | `std::sync::mpsc` |

1フレームの処理順:

1. 入力をすべて取り出す
2. `JobEvent` を適用する
3. `AppCommand` とツールの処理で `Edit` を作り、適用する
4. `DocumentChange` をまとめ、GPU 側の変更範囲を更新する
5. UI を組み立て、キャンバスを合成し、提出する

UI は読み取り専用の参照から画面を作り、変更は `AppCommand` で返す。描画中に `Document` を書き換えない。

## スレッド構成

| スレッド | 仕事 | 禁止 |
|---|---|---|
| メイン | イベントループ、`Document` の変更、UI、GPU への提出 | ファイル入出力、画像の符号化、GPU 完了の待機 |
| ワーカー(コア数 - 1、最低 1) | CPU 描画、サムネイル、圧縮、3D 読み込み | `Document` の変更 |
| I/O(1本) | 保存、読み込み、SQLite | - |
| ペン入力(必要な環境のみ) | OS からの受信と時刻付け | 描画処理 |

- 非同期ランタイムは入れない。必要なのは計算、ファイル処理、更新の取得だけなので、スレッドとチャネルで足りる。
- 描画処理を専用スレッドに分けるかは未決定 (U-05)。メインスレッドだけで入力遅延の目標を満たせるなら分けない。
- ジョブには `JobId`、元になった `Revision`、中止フラグを付ける。完了時に対象レイヤーの `LayerNode::revision` が進んでいれば、結果を捨てて必要なら再実行する。
- 終了時は、保存ジョブの完了を待ち、その他は中止する。
- ロックを持ったまま GPU 待ち、チャネル送信、コールバックを行わない。

## GPU リソース管理

`naru-gpu` だけが `wgpu::Device` と `Queue` を持つ。詳細は [RENDERING_ENGINE](RENDERING_ENGINE.md)。

- 作品側は `TileKey` と `Revision` だけを知る。GPU 上の位置は `naru-gpu` の表で引く。
- 使用量に予算を設け、古いキャッシュから捨てる。描画中のタイルは固定して捨てない。
- デバイスを失ったら、作り直して CPU の正本から転送する。未確定のストロークは、保存しておいた入力列から描き直す。

## エラー処理

| 種類 | 例 | 扱い |
|---|---|---|
| 入力の誤り | 壊れたファイル、非対応の形式 | `Result` で返し、利用者に理由を示す |
| 環境の問題 | 容量不足、権限、GPU 喪失 | 復旧を試み、できなければ作品を保ったまま知らせる |
| 内部の不整合 | 存在しないレイヤー ID | `Result` で返して操作を取り消し、`error` で記録する。debug では `debug_assert!` で止める |

- 各クレートは自分のエラー型を持ち、発生元を `source()` で保つ。全体共通の巨大なエラー型は作らない。
- 本番コードで `unwrap()` と `expect()` を使わない。例外は、直前の行で成り立つことが明らかな場合に理由を書いて使うときだけ。
- `let _ =` でエラーを捨てない。無視してよいときは理由を書き、`debug` 以上で記録する。
- パニック時は panic hook でログを残す。壊れているかもしれない状態を正規の作品ファイルへ上書きしない。復旧は直近の自動保存を使う。
- ログに作品の内容を書かない。ファイルパスは手元のログだけに残す。

## メモリー管理

```rust
pub struct TileData { /* 書き込み後は不変の画素列 */ }

pub struct TileMap {
    tiles: HashMap<TileCoord, Tile>, // 無いタイルは透明。マスクでは既定値
}
pub struct Tile { data: Arc<TileData>, revision: Revision }
```

- 画素は固定サイズのタイルに分ける。全面が透明なタイルは持たない。
- 変更時だけ複製する。スナップショット、履歴、保存は同じ `Arc` を共有する。
- 256×256 のタイル1枚は、RGBA8 で 256 KiB、RGBA16F で 512 KiB。10,000×10,000 px を埋めたレイヤーは 1,600 枚で、それぞれ 400 MiB と 800 MiB になる。画素形式の選択 (U-02) はこの差に直結する。
- 履歴には専用の上限(初期値の候補は 1 GiB、または物理メモリーの 1/4 の小さい方)を置き、超えたら古いものから消す。ディスクへの退避は、必要性を計測してから検討する。
- 確保に失敗しうる大きさは事前に計算し、キャンバス作成や読み込みの時点で断る。

## Undo / Redo

方式は「変更前後の差分」とする。操作の逆実行は、浮動小数点の丸めや GPU ごとの差で元に戻らないため使わない。

```rust
pub struct Edit { pub label: EditLabel, pub ops: Vec<EditOp> }

pub enum EditOp {
    ReplaceTiles { target: TileTarget, patches: Vec<TilePatch> },
    InsertNode { parent: LayerId, index: usize, node: Box<LayerNode> },
    RemoveNode { node: LayerId },
    MoveNode { node: LayerId, parent: LayerId, index: usize },
    SetProps { node: LayerId, props: LayerProps },
    // 選択範囲の作成と解除、ベクター、漫画、3D、アニメーションの操作は各フェーズで追加
}

pub enum TileTarget { Content(LayerId), Mask(LayerId), Selection(PageId) }

pub struct TilePatch { pub coord: TileCoord, pub tile: Option<Arc<TileData>> }
```

`Document::apply(edit)` は、適用と同時に逆向きの `Edit` を作る。

```rust
pub struct Applied { pub inverse: Edit, pub change: DocumentChange }
```

- `ops` は、全体が成立するかを確認してから適用する。途中まで適用された状態を作らない。
- Undo は逆向きの `Edit` を適用し、そこで得た逆を Redo に積む。新しい操作をしたら Redo を消す。
- スライダーのような連続操作は、開始から終了までを1件にまとめる。
- 選択範囲は `Page` が持ち、履歴に含めるが、ファイルには保存しない。表示位置、ズーム、選択中のレイヤーは含めない。
- `Revision` は毎回増やし、Undo でも戻さない。保存済みかどうかは、履歴上の位置で判定する。

### ストロークと履歴

GPU の読み戻しは後から完了するので、ストロークに次の状態を持たせる。

```text
Drawing ──ペンを離す──> Resolving ──読み戻し完了──> Committed(履歴に 1 件)
   │                        │
   └─取り消し─> Discarded    └─GPU 喪失─> 入力列から描き直し ─> Resolving
```

- `Resolving` の間も、同じレイヤーに次のストロークを始められる。確定は開始順に行う。
- `Resolving` 中の Undo は、最後の未確定ストロークを捨てる。後続がある場合は順に取り消す。
- 保存、塗りつぶし、レイヤー結合など CPU の正本を読む操作は、先に未確定分を確定させる。UI を止めず、確定後に続ける。

## 設定と保存場所

- 設定、ショートカット、素材の索引、最近使ったファイルは SQLite に置く。作品の内容は置かない。
- スキーマは `PRAGMA user_version` で管理し、移行前にデータベースを複製する。
- 場所は、Linux では XDG Base Directory、Windows では `%APPDATA%` と `%LOCALAPPDATA%` に従う。

## テスト

依存表の検査、`Document::apply` と逆操作の往復、ジョブの追い越し、GPU 喪失を重点的に確かめる。詳細は [TESTING](TESTING.md)。
