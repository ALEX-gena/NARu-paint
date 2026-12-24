# モジュール詳細設計

API は設計案で、シグネチャは実装時に変わりうる。責任範囲と依存方向([ARCHITECTURE](ARCHITECTURE.md#依存関係))は決定事項とする。

各クレートの公開関数は、失敗しうるものを `Result<T, そのクレートの Error>` で返す。以下のコードではエラー型を `Error` と略す。

## naru-core

- **責任**: 他のすべてが使う小さな型。処理や入出力は持たない。
- **依存**: なし(外部は glam のみ)

```rust
pub struct PageId(u64);
pub struct LayerId(u64);
pub struct AssetId(u64);
pub struct Revision(u64);

pub struct TileCoord { pub x: i32, pub y: i32 }
pub struct IRect { pub min: IVec2, pub max: IVec2 } // max は含まない

pub struct PenSample { /* ウィンドウ座標。TABLET_INPUT.md を参照 */ }
pub struct StrokePoint { // 作品座標。補正、定規、ブラシはこの型だけを扱う
    pub position: DVec2, pub time_us: u64, pub pressure: Option<f32>,
    pub tilt_deg: Option<Vec2>, pub twist_deg: Option<f32>,
}
```

- **座標**: 左上が原点、x は右、y は下。画素 (0,0) は [0,1)×[0,1) を占め、中心は (0.5,0.5)。
- **ID**: 作品内で一意。削除後も再利用しない。
- **エラー**: 矩形の計算は桁あふれを検査し、`Option` を返す。
- **テスト**: 負の座標を含むタイル分割、矩形の境界。

## naru-color (Color Engine)

- **責任**: 画素形式、転送関数、アルファの扱い、ICC 変換。
- **持たないもの**: 色選択の画面、レイヤー合成。
- **依存**: core。ICC の実装は未決定 (U-08)

```rust
pub enum PixelFormat { Rgba8, Rgba16F, Mask8 }
pub enum TransferFunction { Srgb, Linear }
pub struct WorkingSpace { pub primaries: Primaries, pub transfer: TransferFunction }

pub struct FlatImage { pub size: UVec2, pub format: PixelFormat, pub space: WorkingSpace, pub data: Vec<u8> }

pub fn convert_pixels(src: PixelsRef<'_>, dst: PixelsMut<'_>, t: &ColorTransform) -> Result<(), Error>;
```

- **内部構造**: 数値変換と ICC の2部。ICC 側は変換済みの表をキャッシュする。
- **規則**: 画素はすべて乗算済みアルファ(premultiplied alpha)で持つ。ICC 変換の前にアルファで割り、後で掛け直す。アルファ 0 の画素は 0 とする。
- **初期の作業色空間**: sRGB 原色。画素の保存と合成は、どちらも `WorkingSpace::transfer` の値で行う。合成を sRGB 値のまま行うか線形で行うかは未決定 (U-02)。
- **エラー**: 壊れた ICC は拒否し、sRGB として扱うかを利用者が選ぶ。黙って読み替えない。
- **テスト**: 8 ビット全値の往復、既知の色票、アルファ 0 と 1 の境界。

## naru-document

- **責任**: 作品データ、整合性の検査、`Edit` の適用、履歴。
- **持たないもの**: GPU、ファイル形式、描画、画面の状態。
- **依存**: core、color

```rust
pub struct Document {
    pages: Vec<Page>,          // イラストは 1 ページ
    assets: AssetStore,        // 3D モデルなど大きな元データ
    color: ColorSettings,      // 作品全体で1つ
    meta: Metadata,            // 題名、作者、作成日時
    preserved: Vec<OpaqueChunk>, // 読めなかった任意チャンク。保存時に書き戻す
    revision: Revision,
}
pub struct ColorSettings { pixel_format: PixelFormat, space: WorkingSpace, icc: Option<Arc<[u8]>> }
pub struct Page {
    id: PageId, size: UVec2, dpi: f32, root: LayerId, nodes: HashMap<LayerId, LayerNode>,
    selection: Option<Mask>,   // Phase 04
}
pub struct LayerNode {
    props: LayerProps, children: Vec<LayerId>, content: LayerContent,
    revision: Revision,        // このレイヤーが最後に変わったときの番号
    unknown: Vec<OpaqueField>, // 読めなかった項目。保存時に書き戻す
}
pub struct Mask { tiles: TileMap, outside: u8, enabled: bool } // タイルがない所は outside
pub enum BlendMode { Normal, /* ... */ Unknown(String) }       // Unknown は通常合成で表示
pub struct LayerProps {
    name: String, visible: bool, locked: bool, alpha_locked: bool,
    opacity: f32, blend: BlendMode, clip_to_below: bool, mask: Option<Mask>,
}
pub enum LayerContent { Group { pass_through: bool }, Raster(TileMap), /* 後続フェーズで追加 */ }

impl Document {
    pub fn snapshot(&self) -> DocumentSnapshot;
    pub fn apply(&mut self, edit: Edit) -> Result<Applied, Error>;
}
pub struct History { /* undo、redo、メモリー上限 */ }
```

- **不変条件**: 親は1つ、循環なし、`children` の ID は必ず存在、`opacity` は 0〜1 の有限値、タイルの画素数は形式と一致。読み込み時と `apply` で検査する。
- **内部構造**: `model`(上の型)、`tiles`、`edit`(検査と適用)、`history`。
- **番号の規則**: `apply` は `Document::revision` を1つ進め、変わったレイヤーとタイルに同じ番号を付ける。ジョブの追い越しは対象レイヤーの番号で、GPU の写しの新旧はタイルの番号で判定する。
- **後続で追加する内容**: `Vector(VectorData)` は 04、`Text` と `Frame` は 05、`Scene3d`(設定と、最後に描いた画像のタイル)は 06、`AnimationFolder` は 07。
- **エラー**: 不正な `Edit` は何も変えずに拒否する。
- **テスト**: 任意の `Edit` 列を適用してすべて戻すと元と等しいこと、失敗時に変化がないこと。

## naru-gpu

- **責任**: アダプターの選択、デバイス、タイルアトラス、転送、読み戻し、喪失の検出。
- **持たないもの**: ブラシや合成など個別のシェーダー。
- **依存**: core

```rust
pub struct TileKey { pub owner: u64, pub coord: TileCoord, pub kind: TileKind }

impl GpuContext {
    pub async fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self, Error>;
    pub fn upload(&mut self, key: TileKey, revision: Revision, pixels: &[u8]) -> Result<TileSlot, Error>;
    pub fn read_back(&mut self, tiles: &[TileKey]) -> Result<ReadbackId, Error>;
    pub fn poll(&mut self) -> Vec<GpuEvent>; // 読み戻し完了、デバイス喪失
}
```

- **内部構造**: `atlas`(ページと空き番号)、`cache`(LRU と固定)、`transfer`(ステージングバッファーの輪)。
- **エラー**: 予算超過はまず未使用分を捨て、それでも足りなければ `OutOfBudget` を返す。
- **テスト**: 割り当て表は GPU なしで確かめる。転送と読み戻しはソフトウェアアダプターで往復させる。

## naru-platform

- **責任**: ペン入力、原子的なファイル置換、標準の保存場所。
- **依存**: core。OS 用クレートは `cfg` で分ける

```rust
pub trait TabletBackend {
    fn poll(&mut self, out: &mut Vec<TabletEvent>) -> Result<(), Error>;
    fn capabilities(&self) -> TabletCapabilities;
}
pub fn replace_file(temp: &Path, target: &Path) -> Result<(), ReplaceError>;
pub fn app_dirs() -> Result<AppDirs, Error>;
```

- **内部構造**: `tablet`(`pointer`、`wintab`、`wayland`、`x11`、`normalize`)、`fs`、`dirs`。
- **unsafe**: OS の呼び出しに必要な箇所だけ許す。1つの呼び出しを小さな関数で包み、`// SAFETY:` に前提を書く。
- **エラー**: ペン入力の初期化に失敗したらマウス入力で続け、理由を画面に示す。
- **テスト**: 記録した OS イベントから共通形式への変換、置換途中の失敗。詳細は [TABLET_INPUT](TABLET_INPUT.md)。

## naru-update

- **責任**: 更新の確認、取得、検証、実行ファイルの入れ替え。通信を行う唯一のクレート。
- **持たないもの**: 通知画面(ui)、未保存の作品の確認(app)。
- **依存**: core

API、エラー、テストは [UPDATE](UPDATE.md) にまとめる。

## naru-brush (Paint Engine)

- **責任**: 手ブレ補正、補間、ダブの生成、ストロークの描画。CPU と GPU の両方。
- **持たないもの**: 入力の受信、定規、履歴への登録。
- **依存**: core、color、document、gpu

```rust
pub struct BrushPreset { /* BRUSH_ENGINE.md を参照 */ }

impl Smoother {
    pub fn new(settings: &Smoothing) -> Self;
    pub fn push(&mut self, p: StrokePoint) -> StrokePoint;
    pub fn finish(&mut self) -> Option<StrokePoint>; // 最後の入力点まで伸ばす
}
impl Stroke {
    pub fn begin(preset: Arc<BrushPreset>, target: StrokeTarget, seed: u64) -> Result<Self, Error>;
    pub fn push(&mut self, point: StrokePoint) -> DabRange; // 補正と吸着を終えた点
    pub fn finish(self) -> StrokeRecord; // 描き直し用の入力列を含む
}
pub trait StrokeRenderer {
    fn draw(&mut self, dabs: &[Dab]) -> Result<IRect, Error>;
}
```

- **内部構造**: `smoothing`、`path`(補間)、`dabs`(配置)、`cpu` と `gpu`(描画)。
- **エラー**: 非有限の入力値は、その点を捨てて記録する。
- **テスト**: 同じ入力と乱数の種から同じダブ列が出ること、入力の区切り方によらないこと。

## naru-layer (Layer Engine)

- **責任**: レイヤー操作を `Edit` に変える処理、合成手順 `CompositePlan` の生成、CPU による基準合成。
- **持たないもの**: 木そのものの保存(document)、GPU 実行(canvas)。
- **依存**: core、color、document

```rust
pub fn merge_down(doc: &Document, layer: LayerId) -> Result<Edit, Error>;
pub fn build_plan(page: &Page, options: PlanOptions) -> CompositePlan;
pub fn composite_tile(plan: &CompositePlan, src: &dyn TileSource, at: TileCoord) -> Result<TileData, Error>;
```

- **`CompositePlan`**: 木を平らにした命令列。`PushGroup`、`Draw { layer, blend, opacity, clip, mask }`、`PopGroup` からなる。CPU と GPU が同じ命令列を実行する。
- **内部構造**: `ops`、`plan`、`blend`(合成式)、`composite`。
- **エラー**: 結合できない組み合わせ(ロック中など)は理由付きで断る。
- **テスト**: 手計算した小さな画像、通過フォルダー、クリッピングの連続、不透明度の境界。

## naru-canvas (Canvas Engine)

- **責任**: 表示変換、見える範囲の決定、GPU での合成、合成キャッシュ、選択枠などの重ね描き。
- **依存**: core、color、document、layer、gpu

```rust
pub struct Viewport { pub center: DVec2, pub zoom: f64, pub rotation: f64, pub flip_x: bool }

impl CanvasRenderer {
    pub fn invalidate(&mut self, change: &DocumentChange);
    pub fn render(&mut self, gpu: &mut GpuContext, frame: &CanvasFrame<'_>) -> Result<(), Error>;
}
```

- **内部構造**: `viewport`、`visibility`、`compositor`、`cache`、`overlay`、`shaders`。
- **エラー**: 足りないタイルがあれば低解像度の代わりを出し、次のフレームで補う。
- **テスト**: 画面座標と作品座標の往復、変更範囲から求めた再合成タイル、CPU 基準合成との比較。

## naru-vector (Vector Engine)

- **責任**: 制御点の編集、線幅付きの線、当たり判定、lyon による三角形化。
- **依存**: core、document
- **データ**: `VectorData { paths: Vec<Path> }`。`Path` は 3 次ベジェの節点、節点ごとの線幅、線と塗りの指定を持つ。定義は document 側。

```rust
pub fn tessellate(data: &VectorData, tolerance: f32) -> Result<Mesh, Error>;
pub fn hit_test(data: &VectorData, at: DVec2, radius: f64) -> Option<PathHit>;
```

- **内部構造**: `edit`、`stroke_width`、`tessellate`、`hit`。
- **未検証**: 節点ごとに幅が変わる線を lyon で満足に描けるか。Phase 04 の最初に確かめる。
- **エラー**: 非有限の座標、節点の上限超過を拒否する。
- **テスト**: 退化したパス、自己交差、拡大時の誤差。

## naru-ruler (Ruler Engine)

- **責任**: 点を定規に沿わせる計算。
- **依存**: core、document
- **データ**: `Ruler` は直線、平行線、同心円、放射線、対称、1〜3 点透視。定義は document 側。

```rust
impl SnapSession {
    pub fn begin(rulers: &[Ruler], start: DVec2, strength: f64) -> Self;
    pub fn snap(&mut self, p: DVec2) -> DVec2;
}
```

- **内部構造**: 定規の種類ごとの吸着関数と、選んだ線を保つ `SnapSession`。
- **規則**: パース定規は、描き始めの動きからどの消失点へ向かうかを決め、ストロークが終わるまで変えない。対称定規は1つの入力を複数のストロークに増やし、履歴では1件とする。
- **エラー**: 消失点と始点が重なるときは吸着しない。
- **テスト**: 無限遠に近い消失点、水平・垂直、吸着の途中で線が切り替わらないこと。

## naru-scene3d (3D Engine)

- **責任**: glTF / GLB の検証と読み込み、カメラ、光源、骨のポーズ、カラー・深度・法線・ID の描画。
- **持たないもの**: 汎用のモデリング機能。
- **依存**: core、document、gpu、外部は gltf

```rust
pub fn import(bytes: &[u8], limits: &ImportLimits) -> Result<SceneAsset, Error>;
impl SceneRenderer {
    pub fn render(&mut self, gpu: &mut GpuContext, view: &SceneView) -> Result<SceneTargets, Error>;
}
```

- **内部構造**: `import`、`pose`、`camera`、`renderer`、`outline`。
- **線画抽出**: 深度・法線・ID の境目から線を作る。ラスターレイヤーへの変換は app が `Edit` として行う。
- **安全**: 頂点数、画像の大きさ、ノードの深さに上限を設ける。外部 URI は、モデルと同じフォルダー以下の相対パスだけを許す。
- **エラー**: `extensionsRequired` に未対応の拡張があれば、名前を示して断る。
- **テスト**: Khronos のサンプルモデル(個別にライセンスを確認)、壊れた GLB。

## naru-animation (Animation Engine)

- **責任**: タイムラインの評価、オニオンスキンの対象決定、再生時刻の計算。
- **依存**: core、document
- **データ**: `Timeline { fps: Rational, range, tracks }`。時刻はフレーム番号の整数で持ち、秒は表示時に計算する。

```rust
pub fn evaluate(timeline: &Timeline, frame: i32) -> FrameState; // 表示するセルと変形
```

- **内部構造**: `evaluate`、`onion`、`clock`。
- **エラー**: 存在しないセルの参照は空として扱い、警告を返す。
- **テスト**: 区間の境界、29.97 fps の長時間のずれ、空のトラック。

## naru-comic (Comic Engine)

- **責任**: ページ構成、コマ割り、フキダシの形、トーンの網点、テキスト組版。
- **依存**: core、document
- **データ**: `Frame`(多角形と枠線)、`Balloon`(本体としっぽ)、`TextBlock`(文字列、書式、縦横)。定義は document 側。

```rust
pub fn split_frame(frame: &Frame, line: Line, gutter: f64) -> Result<(Frame, Frame), Error>;
pub fn layout_text(block: &TextBlock, fonts: &FontSet) -> Result<TextLayout, Error>;
```

- **内部構造**: `pages`、`frames`、`balloons`、`tone`、`text`。
- **未決定**: 縦書き、ルビ、禁則に対応する組版の実装 (U-09)。
- **エラー**: フォントがないときは代わりのフォントで表示し、不足している名前を示す。元の指定は書き換えない。
- **テスト**: 斜めの分割、細すぎるコマ、縦書きの約物。

## naru-file (File Engine)

- **責任**: NART の読み書き、外部形式の変換、復旧。
- **持たないもの**: 保存の時期の決定(app)、ファイルの置換(platform)。
- **依存**: core、color、document

```rust
pub struct ExportInput<'a> {
    pub doc: &'a DocumentSnapshot,
    pub flattened: &'a [FlatImage],        // ページごとの合成結果。不要な形式では空
    pub thumbnail: Option<&'a FlatImage>,
}
pub fn write_nart<W: Write + Seek>(input: &ExportInput<'_>, out: W, ctl: &JobControl) -> Result<(), Error>;
pub fn open_nart<R: Read + Seek>(src: R, limits: &ReadLimits) -> Result<NartReader<R>, Error>;
pub fn recover_nart<R: Read + Seek>(src: R, limits: &ReadLimits) -> Result<RecoveryReport, Error>;

pub trait Codec {
    fn losses(&self, doc: &DocumentSnapshot) -> Vec<LossNote>; // 書き出しで失われるもの
    fn needs_flattened(&self) -> bool;
    fn encode(&self, input: &ExportInput<'_>, out: &mut dyn WriteSeek, ctl: &JobControl) -> Result<(), Error>;
}
```

- **合成画像**: このクレートは合成を行わない。`naru-app` が `naru-layer` の CPU 合成で `FlatImage` を作って渡す。3D レイヤーの代替画像は、作品データ側のタイルを使う。
- **内部構造**: `nart`(入れ物、保存用の型、変換)、`recover`、外部形式ごとのコーデック。

- **エラー**: 位置、チャンクの種類、原因を含める。
- **テスト**: 往復、切り詰め、ビット反転、任意の入力でパニックしないこと。仕様は [FILE_FORMAT](FILE_FORMAT.md)。

## naru-plugin (Plugin Engine)

- **責任**: Lua の実行、権限の確認、API の版管理。Phase 09 まで作らない。
- **依存**: core、document、外部は mlua

```rust
pub trait PluginHost: Send { // naru-app が実装する
    fn filter(&self, name: &str, args: &FilterArgs, src: &TileMap) -> Result<TileMap, HostError>;
    fn ask(&self, form: &FormSpec) -> Result<Option<FormValues>, HostError>;
    fn open_file(&self, filter: &FileFilter) -> Result<Option<Box<dyn Read + Send>>, HostError>;
    fn save_file(&self, filter: &FileFilter) -> Result<Option<Box<dyn Write + Send>>, HostError>;
}
pub struct PluginInput { pub doc: DocumentSnapshot, pub page: PageId, pub active_layer: Option<LayerId> }
impl PluginRuntime {
    pub fn load(dir: &Path, granted: &Permissions) -> Result<Self, Error>;
    pub fn commands(&self) -> &[CommandInfo];
    pub fn run(&mut self, command: &str, input: PluginInput, host: &dyn PluginHost, ctl: &JobControl) -> Result<Edit, Error>;
}
```

- **内部構造**: `manifest`、`sandbox`、`api`(版ごと)、`limits`。
- **エラー**: 設定ファイルの誤り、権限不足、Lua のエラー、上限超過、中止を区別する。どの場合も `Edit` を返さない。
- **テスト**: 権限の迂回、無限ループ、大量確保、途中の失敗。

プラグインは `DocumentSnapshot` を読み、`Edit` を返す。ホストの機能は `naru-app` が trait の実装として渡すので、逆向きの依存は生じない。詳細は [PLUGIN_API](PLUGIN_API.md)。

## naru-app

- **責任**: 開いている作品、選択中のツール、エンジンの組み合わせ、ジョブ、自動保存、設定。
- **持たないもの**: egui の型、個別の描画アルゴリズム。
- **依存**: ui と実行ファイルを除く全クレート

```rust
impl App {
    pub fn handle_input(&mut self, events: &[InputEvent]) -> Result<(), Error>;
    pub fn dispatch(&mut self, command: AppCommand) -> Result<(), Error>;
    pub fn update(&mut self) -> FrameUpdate; // ジョブの反映と再描画の要否
    pub fn view(&self) -> AppView<'_>;       // UI 用の読み取り専用の窓口
}
```

- **内部構造**: `session`(作品、履歴、未確定ストローク)、`tools`、`jobs`、`autosave`、`settings`。
- **エラー**: 各エンジンのエラーを、失敗した操作と影響範囲を付けて `AppView` の通知一覧へ載せる。`dispatch` が失敗しても作品は変わらない。続行できない場合だけ実行ファイルへ返す。
- **肥大の防止**: 計算が必要になったら該当エンジンへ移す。`naru-app` は順序と所有だけを決める。
- **テスト**: 画面も GPU もない状態で、新規作成、描画、Undo、保存、再読み込みを通す。

## naru-ui (UI Engine)

- **責任**: パネル、ドッキング、ショートカットの解釈、翻訳。
- **依存**: core、color、document(読み取りのみ)、app

```rust
impl Ui {
    pub fn show(&mut self, ui: &mut egui::Ui, view: &AppView<'_>) -> Vec<AppCommand>;
}
```

- **内部構造**: `panels`、`dock`、`shortcuts`、`i18n`、`notifications`。
- **エラー**: 自身では復旧処理をせず、`AppView` の通知を表示する。壊れた配置は初期配置に戻し、足りない翻訳は英語で出す。
- **テスト**: 操作から出る `AppCommand`、配置の保存と復元。詳細は [UI_DESIGN](UI_DESIGN.md)。
