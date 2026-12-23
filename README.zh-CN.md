[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> 本文是韩文 README 的翻译。

# stargazer-bms-viewer-rs

**Sixtar Gate: STARGAZER** 专用的独立资源包 BMS · 封面图 · 音频提取查看器。
本项目是将基于 C#/.NET 10 + Avalonia 开发的 `stargazer-bms-viewer` 移植到 **Tauri v2 + Rust + React** 的版本。

## 主要功能
- 曲目列表：像游戏里一样在最左侧显示封面，并列出曲名、艺术家和难度；可按曲名、艺术家或 ID 搜索。
- 从 `StreamingAssets\Tracks\*` 资源包中读取明文 `Mikazuki (#MKV::10000)` 谱面（COMET · SOLAR · NOVA）和 `AudioClip (track)` 音频。
- 从 `StreamingAssets\Common\jackets` 资源包中将每首曲目的封面图提取为 PNG。
- 将谱面还原为 `#BMSEDITER_PROFILE stargazer` 规格的 `.bms`。
- 支持曲目搜索与筛选（`전체`（全部）/ `음원 있음`（有音频）/ `커버 있음`（有封面图）/ `Lv.9+ 포함`（包含 Lv.9+））、按难度预览·复制·保存 BMS，以及查看 Mikazuki 原文。
- 可一次性导出勾选的曲目。可选择音频格式（`ogg` / `mp3` / `wav` / `flac`）和包含项（`커버 PNG`（封面图 PNG）、`전 난이도 BMS`（全难度 BMS）、`info.json`、`음원 태그·커버 임베딩`（音频标签·嵌入封面）、`한 폴더에 평탄 저장`（平铺保存到同一文件夹））。

## BMS 转换规格
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`、`#WAV02 hold_start.wav`、`#WAV03 hold_end.wav`
- 通道：`UP` → `16`，`RIGHT` → `12`，`DOWN` → `13`，`LEFT` → `11`
- 音符：点击 `01`，长按开始 `02` / 结束 `03`，BPM 变化使用通道 `08`（`#BPM01`..`#BPMFF`）
- 按每小节 192 tick 排布后，再用最大公约数化简。

## BMS 输出规则
- **偏移：** 将 Mikazuki 的 `#TPO::VAL`（毫秒）视为第 0 小节开始的音频时刻（与解析器的时间模型一致）。 设该时刻为 `T0` 秒，则在 `#BMSEDITER_PROFILE` 下一行写入 `#BMSEDITER_OFFSET <-T0×1000>`（毫秒，最多 4 位小数，为 0 时省略）。编辑器按 谱面时间 = 音频时间 + ms/1000 处理，因此每个音符的 谱面时间 − 音频时间 都相同。若有音符早于第 0 小节，会补整数小节的前导并计入偏移。
- **重叠处理：** 同一通道同一位置的事件不会被覆盖。仅对发生重叠、或 192 细分会使位置被取整的小节行，把细分提高到 384、768；若在 768 仍重叠（同时音符、长按结尾 = 下一长按开头），长按结尾标记保持原位，把另一事件移到相邻 1/768 小节的空位。只有找不到空位时才合并，并以警告显示数量。
- **BPM 表：** 按 1e-6 精度合并相同值，最多写入 `#BPM01`..`#BPMFF`（255 个）。放不下的变速会以警告显示数量。
- **警告与错误：** 转换警告显示在 BMS 标签页的黄色框和导出日志中；读取失败的谱面会连同原因显示在红色框和状态栏中。
- **文件名：** 禁用字符（`<>:"/\|?*`）和控制字符替换为 `_`，截断到 120 个字符后去掉末尾空格和句点。`CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`（不区分大小写，带不带扩展名均算）会加 `_`，同一次导出内重名的文件会加编号。

## 已知限制
- `#TPO::VAL` 的符号与基准沿用解析器模型（以音频开头为基准，正值 = 延后开始）。尚未用实际游戏音频验证同步。
- 被移动 1/768 小节的事件与原位置最多相差约 1/768 小节（120 BPM 时约 2.6 ms）。同一方向的同时音符会变成两个略微错开的音符。
- BPM 种类超过 255 个时，超出的变速不会输出，只显示警告。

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
