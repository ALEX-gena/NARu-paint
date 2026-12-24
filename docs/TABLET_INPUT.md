# ペンタブレット入力設計

担当は `naru-platform`。出力は `naru-core` の共通形式。

## 確認状況

2026-12-24 時点。実機では、winit の `Touch` で位置と筆圧が届くこと、Pointer API で筆圧、傾き、途中の点、1 px 未満の位置が取れることを確かめた。

| 内容 | 根拠 | 状態 |
|---|---|---|
| winit 0.30.13 は Wayland の tablet-v2 を扱わない | ソースに該当する処理がない | 確認済み(ソース) |
| winit 0.30.13 は Windows のペン入力を Pointer API で読む分岐を持つ | ソース | 確認済み(ソース)。傾きと回転の公開はない見込み |
| v0.0.3(winit 0.30.13)で、Deco 01 V2 のペンの位置と筆圧が `Touch` として届く | 共同開発者の Windows 11 機 | 確認済み(実機)。最初は反応せず、後で反応した。違いは未特定 |
| winit 0.30.13 は、`GetPointerFrameInfoHistory` か `GetPointerDeviceRects` が失敗すると、ペン入力を通知せずに捨てる | ソース | 確認済み(ソース)。Deco 01 V2 では 742 回とも成功 |
| `with_msg_hook` で `WM_POINTER*` が受け取れる。Deco 01 V2 の種類はペン、最大筆圧 1024、傾きは X、Y とも値がある | v0.0.5 の 10 秒の試験(押す 4、動く 735、離す 3)。その間マウスのメッセージは 0 | 確認済み(実機) |
| 1 回のメッセージに平均 3.4 点がまとめられ、`GetPointerPenInfoHistory` ですべて取り出せる | v0.0.6 で線 33 本、1579 点。毎秒約 250 点に対し、メッセージは毎秒 76 回 | 確認済み(実機) |
| `ptHimetricLocationRaw` から 1 px 未満の位置が取れる | 同上。最小の動き 0.028 px、整数位置との差は最大 0.50 px で、丸めの範囲に収まる | 確認済み(実機、拡大率 1、画面全体に割り当て) |
| winit 0.31 は Wayland、Windows、Web のペンに対応 | 公式リリースノート | beta 版。X11 の記載はない |
| octotablet 0.1.0 は tablet-v2 と Windows RealTimeStylus に対応、X11 は未実装 | README | 実機は未検証 |
| Pointer API は筆圧 0〜1024、傾き ±90 度、回転 0〜359 度 | Microsoft の文書 | 確認済み(文書) |
| tablet-v2 は筆圧 0〜65535、傾きと回転は度 | プロトコル仕様 | 確認済み(文書) |

egui-winit 0.38 が winit 0.30 を要求するため、winit 0.31 のペン対応は今は使えない。ペン入力は winit とは別の経路で受け取る。

## 検証機器

XP-Pen Deco 01 V2 を基準機とする。Windows 11 機での確認を主とし、Linux (Plasma / Wayland) は補助とする。

| 項目 | 内容 | 根拠 |
|---|---|---|
| 筆圧 | 8192 段階 | 製品情報 |
| 傾き | 60 度まで | 製品情報 |
| 報告周期 | 約 250 回/秒 | v0.0.6 での実測 |
| 軸回転 | 記載が見つからない。値が来なければ「非対応」と記録する | - |
| 消しゴム側 | なし | libwacom 2.20.1 の定義(`generic-no-eraser`) |
| USB ID | `28bd:0905` | libwacom の定義 |
| Linux のドライバー | カーネルの `hid_uclogic` がこの ID に対応 | カーネルモジュールの情報 |

- Pointer API の筆圧は 0〜1024 なので、この経路では 8192 段階の細かさは得られない。Wintab との差を V-10 で比べる。
- 同じ USB ID で中身の違う版 (revb) があり、[DIGImend](https://digimend.github.io/tablets/XP-Pen_Deco_01_v2_revb/) は非対応としている。Linux で動かないときは、まず版を確かめる。
- Linux で OpenTabletDriver を入れると `hid_uclogic` が無効にされる場合がある。検証時はどのドライバーが使われているかを記録する。
- Windows では XP-Pen のドライバーの版と、Windows Ink の設定の有無を記録し、両方の状態で試す。
- 軸回転、消しゴム側、エアブラシの接線筆圧は、この機器では確かめられない。対応機器で試すまで「未検証」のままにする。

## 構成

```text
Windows:  Pointer API(主) / Wintab(補完) ─┐
Wayland:  zwp_tablet_v2 ───────────────────┼─> TabletBackend ─> 正規化 ─> キュー ─> naru-app
X11:      XInput2 ─────────────────────────┘
代替:     winit のマウス・タッチ ────────────┘
```

## Windows

### Windows Ink (Pointer API)

主経路の候補 (U-03)。Windows 8 以降の標準機能で、追加のドライバーに依存しない。

- `WM_POINTERDOWN`、`WM_POINTERUPDATE`、`WM_POINTERUP` で `PT_PEN` を判別する。
- 処理が遅れると移動がまとめられる。`GetPointerPenInfoHistory` で途中の点をすべて取り出す。結果は新しい順なので逆にする。
- 履歴は、呼び出しスレッドが次のメッセージを取り出すと失われうる。ウィンドウを持つスレッドで、メッセージの処理中に読む。
- `penMask` を見て、値が無い場合と 0 の場合を区別する。
- 位置は `ptHimetricLocationRaw` から 1 px 未満の精度を得られるかを V-10 で確かめる。

メッセージを受け取る方法の候補:

| 案 | 要検証の点 |
|---|---|
| winit の `with_msg_hook` | `WM_POINTER*` が必ずフックを通るか、履歴を読めるか、winit のタッチと二重にならないか |
| ウィンドウのサブクラス化 | unsafe の範囲、winit との順序 |
| octotablet (RealTimeStylus) | 保守の状況、winit との併用 |

`naru-platform` の `watch_input` は、1つ目の案で winit の手前のメッセージを数え、上の2つの問い合わせの成否、最大筆圧、傾きを診断画面に出す。マウスの操作が混ざらないよう、「ペンを試す」を押してから 10 秒間だけ記録する。その間はマウスに触らず、ペンだけを動かす。診断専用で、描画の入力には使わない。

| 診断の結果 | 次の手 |
|---|---|
| Pointer が増え、履歴か機器が失敗 | winit を通さず、`GetPointerPenInfoHistory` で自前で読む |
| Pointer が増え、情報が失敗 | 種類と機器を調べられていない。先にエラーの番号を調べる |
| Pointer が増え、どれも失敗なし | winit からアプリまでの経路を調べる |
| Mouse だけが増える | ドライバーの設定を調べ、Wintab を試す |
| どちらも増えない | ドライバーと接続を調べる |

「ペンの線」画面は、`GetPointerPenInfoHistory` で取り出した点をすべて使う線と、メッセージごとに最後の点だけを整数位置で使う線を並べる。下の数値も示す。Windows のペンだけが対象。左の枠で始めた線だけを、約 25 秒分まで記録する。描く点が増えるとフレームが遅くなり、点がまとめられやすくなるので、「消す」を押した直後の短い線で比べる。

| 数値 | 読み方 |
|---|---|
| 毎秒の点の数と、途中を捨てたときの数 | 前者が多ければ、点がまとめられている。前者は機器の報告周期の実測にもなる |
| 最小の動き | 1 px より十分小さければ、`ptHimetricLocationRaw` から細かい位置が取れている。約 1 px なら取れていない |
| 整数位置との差 | 1 px を大きく超えたら、座標の変換が合っていない |

長押しの右クリックやフリックなどの OS 操作は描画の妨げになる。止める方法を V-10 で調べる。

### Wintab による補完

古い機器やドライバー設定のために、選べる代替として用意する。自動で両方を同時に使わない。

- `wintab32.dll` はドライバーが提供する。配布物に含めず、実行時に読み込む。無ければ選択肢を無効にする。
- DLL は完全なパスまたはシステムフォルダー限定で読み込み、作業フォルダーから探さない。
- 筆圧と傾きの範囲は `WTInfo` で機器ごとに調べる。固定値を仮定しない。
- Wacom は Wintab のサンプルコードを MIT で公開しているが、元のヘッダーには別の著作権表示がある。ヘッダーを取り込む場合は、使うファイルの条件を個別に確かめる。
- 実装の要否は V-10 の結果で決める。必要な場合も Phase 02 以降とする。

## Linux

### Tablet Protocol (Wayland)

`zwp_tablet_manager_v2` を使う。winit と同じ `wl_display` に別のイベントキューをつなぎ、対象の `wl_surface` に対する入力だけを受け取る。

- 値は `frame` までを1組として扱う。途中の値で点を作らない。
- `tool` の種類で、ペン、消しゴム、エアブラシなどを分ける。機器の対応項目は `capability` で得る。
- 時刻はミリ秒で、起点は決まっていない。差だけを使う。
- 座標は surface 座標(論理ピクセル)。表示倍率を掛けて物理ピクセルにする。
- 合成側(コンポジター)によって対応の程度が違う。Plasma、GNOME、wlroots 系で確かめる (V-09)。

実装の候補は octotablet と、`wayland-client` による自作 (U-04)。

### libinput との関係

```text
カーネル (evdev) ─> libinput ─> コンポジター ─> zwp_tablet_v2 ─> NARu-paint
                                         └─> Xwayland / X11 ─> XInput2 ─> NARu-paint
```

libinput はコンポジターや X サーバーが使う層で、アプリから直接は使わない。直接使うには機器ファイルへの権限が要り、フォーカスや座標の変換も失うため。筆圧カーブや押さえるボタンの割り当ては、デスクトップ側で変えられている場合がある。

### X11

XInput2 の valuator から `Abs Pressure`、`Abs Tilt X`、`Abs Tilt Y` を名前で探し、機器ごとの最小・最大値で正規化する。機器の抜き差しで番号が変わるので、変更通知のたびに調べ直す。回転の軸は、ドライバーによる名前の違いを含めて V-11 で確かめる。

Xwayland で動かす場合もこの経路になる。Wayland 接続に失敗したときの代替として使える。

## 共通データ構造

```rust
pub enum TabletEvent {
    ToolEntered { tool: ToolId, info: ToolInfo },
    Sample(PenSample),
    ToolLeft { tool: ToolId },
    DeviceChanged,
}

pub struct PenSample {
    pub tool: ToolId,
    pub phase: PenPhase,             // Hover, Down, Move, Up, Cancel
    pub position: DVec2,             // ウィンドウ内の物理ピクセル。小数を保つ
    pub time_us: u64,                // バックエンド内で単調増加
    pub pressure: Option<f32>,       // 0.0..=1.0
    pub tilt_deg: Option<Vec2>,      // -90.0..=90.0
    pub twist_deg: Option<f32>,      // 0.0..360.0、時計回り
    pub tangential: Option<f32>,     // -1.0..=1.0
    pub distance: Option<f32>,       // 0.0..=1.0
    pub buttons: PenButtons,
}

pub enum ToolKind { Pen, Eraser, Brush, Pencil, Airbrush, Mouse, Touch, Other }
```

機器が持たない項目は `None` とし、0 で埋めない。

### 正規化

| 項目 | Pointer API | tablet-v2 | XInput2 |
|---|---|---|---|
| 筆圧 | `v / 1024` | `v / 65535` | `(v − min) / (max − min)` |
| 傾き | 度。x は右、y は手前が正 | 度。x、y の正方向へ上端が倒れると正 | 要検証 |
| 回転 | 0〜359、時計回り | 度、時計回り。360 で割った余りにする | 要検証 |
| 接線筆圧 | なし | `slider / 65535` | 要検証 |

文書上は Pointer API と tablet-v2 の傾きの向きは一致する。同じペンを使った実測は V-09、V-10 で行う。

### 状態の規則

- `Down` と `Up` は必ず対にする。フォーカス喪失、機器の取り外し、スリープでは `Cancel` を出す。
- 同じ操作がペンとマウスの両方で届く場合は、ペンが範囲内にいる間のマウスとタッチを捨てる。時間差による推測では判定しない。
- 時刻が逆行したら直前の値に揃える。順序は受信順を守る。

## 低遅延化

1. 途中の点を捨てず、1フレーム内に届いた分をすべて処理する。
2. 入力を取り出すのは、フレーム開始時と、可能なら GPU への提出直前の2回とする。
3. 描画中は連続して再描画する。待機中は入力があるまで止める。
4. キューは有限長とする。あふれそうなときは描画間隔を延ばし、点を捨てない。それでも超えたら記録し、ストロークを終える。
5. 画面側の遅れは表示モードで変わる。`Fifo` と `Mailbox` を V-03 で比べる。
6. 先読み(予測)は、上の対策で足りないときだけ検討する。確定結果には含めない。

計測は、入力時刻、受信時刻、GPU 提出時刻を記録して行う。画面に出るまでの遅れはソフトウェアだけでは測れないので、必要なら高速度撮影を使う。

## エラーとテスト

- 初期化に失敗したら、次の経路、最後にマウスへ切り替え、使用中の経路と理由を設定画面に示す。
- 利用者は経路を手動で選べる。
- 自動テストでは、記録したイベント列を再生する。採取するのは入力値だけで、機器の固有番号は記録しない。
- 手動テストの項目は [TESTING](TESTING.md#input-test) にある。

## 出典

- [POINTER_PEN_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-pointer_pen_info)、[GetPointerPenInfoHistory](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getpointerpeninfohistory)
- [Wintab Basics](https://developer-docs.wacom.com/docs/icbt/windows/wintab/wintab-basics/)
- [tablet-v2](https://wayland.app/protocols/tablet-v2)
- [octotablet](https://github.com/Fuzzyzilla/octotablet)
- [winit releases](https://github.com/rust-windowing/winit/releases)
