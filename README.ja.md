[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> この文書は韓国語 README の翻訳です。

# stargazer-bms-viewer-rs

**Sixtar Gate: STARGAZER** 専用のスタンドアロン・バンドル BMS・カバーアート・音源抽出ビューアです。
C#/.NET 10 + Avalonia で作られた `stargazer-bms-viewer` を **Tauri v2 + Rust + React** に移植したバージョンです。

## 主な機能
- 曲リスト：ゲーム画面のように左端にジャケットを表示し、曲名・アーティスト・難易度も並びます。曲名・アーティスト・IDで検索できます。
- `StreamingAssets\Tracks\*` バンドルから平文の `Mikazuki (#MKV::10000)` 譜面（COMET・SOLAR・NOVA）と `AudioClip (track)` 音源を読み込みます。
- `StreamingAssets\Common\jackets` バンドルから楽曲ごとのカバーアートを PNG として取り出します。
- 譜面を `#BMSEDITER_PROFILE stargazer` 仕様の `.bms` に戻します。
- 楽曲の検索・フィルター（`전체`（すべて） / `음원 있음`（音源あり） / `커버 있음`（カバーアートあり） / `Lv.9+ 포함`（Lv.9+ を含む））、難易度別の BMS プレビュー・コピー・保存、元の Mikazuki テキストの表示に対応しています。
- チェックした楽曲を一括で抽出します。音源形式（`ogg` / `mp3` / `wav` / `flac`）と含める項目（`커버 PNG`（カバーアート PNG）、`전 난이도 BMS`（全難易度の BMS）、`info.json`、`음원 태그·커버 임베딩`（音源タグ・カバーアートの埋め込み）、`한 폴더에 평탄 저장`（1 つのフォルダにフラットに保存））を選べます。

## BMS 変換仕様
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`、`#WAV02 hold_start.wav`、`#WAV03 hold_end.wav`
- チャンネル: `UP` → `16`、`RIGHT` → `12`、`DOWN` → `13`、`LEFT` → `11`
- ノーツ: タップ `01`、ホールド開始 `02` / 終了 `03`、BPM 変化はチャンネル `08`（`#BPM01`..`#BPMFF`）
- 1 小節あたり 192 ティックで配置したあと、最大公約数で約分します。

## BMS 出力ルール
- **オフセット:** Mikazuki の `#TPO::VAL`（ms）を小節 0 が始まる音源時刻とみなします（パーサーの時間モデルと同じ）。 この時刻を `T0` 秒とすると、`#BMSEDITER_PROFILE` の直後に `#BMSEDITER_OFFSET <-T0×1000>`（ms、小数 4 桁まで、0 なら省略）を書きます。エディタではチャート時間 = 音源時間 + ms/1000 なので、すべてのノートでチャート時間 − 音源時間が同じ値になります。小節 0 より前のノートがある場合は整数小節のリードインを付け、オフセットに反映します。
- **重なりの処理:** 同じチャンネル・同じ位置のイベントは上書きしません。重なる、または 192 分割では位置が丸められる小節行だけ 384 → 768 分割に細かくし、768 でも重なる場合（同時ノート、ホールド終端 = 次のホールド始点）はホールド終端マーカーをその場に残し、もう一方を 1/768 小節隣の空き位置へ移します。空きがない場合のみ統合し、件数を警告で表示します。
- **BPM テーブル:** 1e-6 単位で同じ値をまとめ、`#BPM01`..`#BPMFF`（255 個）まで書きます。収まらない変更は件数を警告で表示します。
- **警告・エラー表示:** 変換警告は BMS タブの黄色いボックスと抽出ログに、読み込めなかった譜面は赤いボックスとステータスバーに理由付きで表示されます。
- **ファイル名:** 禁止文字（`<>:"/\|?*`）と制御文字は `_` に置き換え、120 文字で切ってから末尾の空白・ピリオドを削除します。`CON`・`PRN`・`AUX`・`NUL`・`COM1`–`COM9`・`LPT1`–`LPT9`（大文字小文字・拡張子を問わない）には `_` を付け、1 回の抽出内で重複する名前には番号を付けます。

## 既知の制限
- `#TPO::VAL` の符号と基準点はパーサーモデル（音源開始基準、正 = 遅れて開始）に従います。実際のゲーム音源での同期検証はまだ行っていません。
- 1/768 小節ずらしたイベントは本来の位置と最大約 1/768 小節（120 BPM で約 2.6 ms）ずれます。同じ方向の同時ノートは、わずかにずれた 2 つのノートになります。
- BPM の種類が 255 を超えると、超過分の変更は出力されず警告のみ表示されます。

## 技術スタック
- Tauri 2（`tauri-plugin-dialog`）
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`, `lofty`
- React 19 + TypeScript + Vite 6

UnityFS バンドル（LZ4/LZMA）、SerializedFile、TypeTree は外部ツールを使わず、Rust のコードで直接読み込みます。

## 必要環境
- Windows
- Node.js と npm
- Rust ツールチェーン（`cargo`）と Tauri v2 のビルド環境
- FFmpeg: 音源の変換に使います。`C:\ffmpeg\bin\ffmpeg.exe` または `PATH` 上にある `ffmpeg.exe` を探します。
- ゲームのインストールフォルダ: アプリがいくつかの既定のパスを先に探します。見つからない場合は、アプリ上で直接選択してください。

## ビルドと実行
```powershell
npm install
npx tauri dev                 # 開発モードで実行
npx tauri build --no-bundle   # Release の単一実行ファイルを作成
```
実行ファイルは `src-tauri\target\release\stargazer-bms-viewer-rs.exe` に作成されます。

## テスト
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
ゲームフォルダが見つからない場合、実際のゲームフォルダを使うテストはスキップされます。
