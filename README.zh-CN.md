[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> 本文是韩文 README 的翻译。

# stargazer-bms-viewer-rs

**Sixtar Gate: STARGAZER** 专用的独立资源包 BMS · 封面图 · 音频提取查看器。
本项目是将基于 C#/.NET 10 + Avalonia 开发的 `stargazer-bms-viewer` 移植到 **Tauri v2 + Rust + React** 的版本。

## 主要功能
- 从 `StreamingAssets\Tracks\*` 资源包中读取明文 `Mikazuki (#MKV::10000)` 谱面（COMET · SOLAR · NOVA）和 `AudioClip (track)` 音频。
- 从 `StreamingAssets\Common\jackets` 资源包中将每首曲目的封面图提取为 PNG。
- 将谱面还原为 `#BMSEDITER_PROFILE stargazer` 规格的 `.bms`。
- 支持曲目搜索与筛选（`전체`（全部）/ `음원 있음`（有音频）/ `커버 있음`（有封面图））、按难度预览·复制·保存 BMS，以及查看 Mikazuki 原文。
- 可一次性导出勾选的曲目。可选择音频格式（`ogg` / `mp3` / `wav` / `flac`）和包含项（`커버 PNG`（封面图 PNG）、`전 난이도 BMS`（全难度 BMS）、`info.json`、`음원 태그·커버 임베딩`（音频标签·嵌入封面）、`한 폴더에 평탄 저장`（平铺保存到同一文件夹））。

## BMS 转换规格
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`、`#WAV02 hold_start.wav`、`#WAV03 hold_end.wav`
- 通道：`UP` → `16`，`RIGHT` → `12`，`DOWN` → `13`，`LEFT` → `11`
- 音符：点击 `01`，长按开始 `02` / 结束 `03`，BPM 变化使用通道 `08`（`#BPM01`..`#BPMFF`）
- 按每小节 192 tick 排布后，再用最大公约数化简。

## 技术栈
- Tauri 2（`tauri-plugin-dialog`）
- Rust：`rayon`、`lz4_flex`、`lzma-rs`、`texture2ddecoder`、`png`、`lofty`
- React 19 + TypeScript + Vite 6

UnityFS 资源包（LZ4/LZMA）、SerializedFile 和 TypeTree 均由 Rust 代码直接读取，无需外部工具。

## 环境要求
- Windows
- Node.js 和 npm
- Rust 工具链（`cargo`）和 Tauri v2 构建环境
- FFmpeg：用于音频转换。会查找 `C:\ffmpeg\bin\ffmpeg.exe` 或 `PATH` 中的 `ffmpeg.exe`。
- 游戏安装目录：应用会先查找几个默认路径，找不到时在应用中手动选择即可。

## 构建与运行
```powershell
npm install
npx tauri dev                 # 以开发模式运行
npx tauri build --no-bundle   # 生成 Release 单文件可执行程序
```
可执行文件会生成在 `src-tauri\target\release\stargazer-bms-viewer-rs.exe`。

## 测试
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
如果找不到游戏文件夹，将跳过针对实际游戏文件夹的测试。
