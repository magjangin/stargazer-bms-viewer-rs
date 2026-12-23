[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

> This is a translation of the Korean README.

# stargazer-bms-viewer-rs

A standalone bundle viewer for **Sixtar Gate: STARGAZER** that extracts BMS, cover art and audio.
It is a port of `stargazer-bms-viewer` (built with C#/.NET 10 + Avalonia) to **Tauri v2 + Rust + React**.

## Features
- Song list: jackets on the left like the in-game list, with song title, artist and levels; search by title, artist or ID
- Reads plain-text `Mikazuki (#MKV::10000)` charts (COMET · SOLAR · NOVA) and `AudioClip (track)` audio from the `StreamingAssets\Tracks\*` bundles.
- Extracts each song's cover art as PNG from the `StreamingAssets\Common\jackets` bundle.
- Converts charts back to `.bms` in the `#BMSEDITER_PROFILE stargazer` format.
- Supports song search and filters (`전체` (All) / `음원 있음` (Has audio) / `커버 있음` (Has cover) / `Lv.9+ 포함` (Includes Lv.9+)), per-difficulty BMS preview, copy and save, and viewing the original Mikazuki text.
- Extracts all checked songs at once. You can choose the audio format (`ogg` / `mp3` / `wav` / `flac`) and what to include: `커버 PNG` (cover PNG), `전 난이도 BMS` (BMS for all difficulties), `info.json`, `음원 태그·커버 임베딩` (audio tags and embedded cover art), and `한 폴더에 평탄 저장` (save flat into one folder).

## BMS Conversion Format
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`, `#WAV02 hold_start.wav`, `#WAV03 hold_end.wav`
- Channels: `UP` → `16`, `RIGHT` → `12`, `DOWN` → `13`, `LEFT` → `11`
- Notes: tap `01`, hold start `02` / end `03`; BPM changes on channel `08` (`#BPM01`..`#BPMFF`)
- Notes are placed at 192 ticks per measure, then reduced by the greatest common divisor.

## BMS Output Rules
- **Offset:** Mikazuki `#TPO::VAL` (ms) is taken as the audio time where measure 0 starts (same as the parser's time model). Calling that time `T0` seconds, `#BMSEDITER_OFFSET <-T0×1000>` (ms, up to 4 decimals, omitted when 0) is written right below `#BMSEDITER_PROFILE`. The editor treats chart time = audio time + ms/1000, so chart time − audio time is the same for every note. If notes come before measure 0, whole lead-in measures are added and folded into the offset.
- **Collisions:** events that land on the same channel and slot are never overwritten. Only a measure line that collides, or whose positions 192 divisions would round, is refined to 384 or 768 divisions; if they still collide at 768 (simultaneous notes, hold end = next hold start), the hold end marker stays in place and the other event moves to a free slot 1/768 measure away. Only when no slot is free are events merged, and the count is shown as a warning.
- **BPM table:** values equal to 1e-6 are merged and written as `#BPM01`..`#BPMFF` (255 entries). Changes that do not fit are counted in a warning.
- **Warnings and errors:** conversion warnings appear in the yellow box on the BMS tab and in the export log; charts that failed to load appear in a red box and the status bar with the reason.
- **File names:** forbidden characters (`<>:"/\|?*`) and control characters become `_`, names are cut to 120 characters and trailing spaces/dots are removed. `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9` and `LPT1`–`LPT9` (any case, with or without extension) get a `_`, and duplicate names within one export get a number.

## Known Limitations
- The sign and origin of `#TPO::VAL` follow the parser model (relative to audio start, positive = starts later). Sync has not yet been verified against the actual game audio.
- Events moved by 1/768 measure differ from their true position by up to about 1/768 measure (about 2.6 ms at 120 BPM). Simultaneous notes in the same direction become two slightly offset notes.
- If there are more than 255 distinct BPM values, the extra changes are not written; only a warning is shown.

## Tech Stack
- Tauri 2 (`tauri-plugin-dialog`)
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`, `lofty`
- React 19 + TypeScript + Vite 6

UnityFS bundles (LZ4/LZMA), SerializedFile and TypeTree are read directly in Rust code, with no external tools.

## Requirements
- Windows
- Node.js and npm
- Rust toolchain (`cargo`) and a Tauri v2 build environment
- FFmpeg: used for audio conversion. The app looks for `C:\ffmpeg\bin\ffmpeg.exe` or an `ffmpeg.exe` on `PATH`.
- Game installation folder: the app checks a few default paths first; if it finds none, pick the folder in the app.

## Build & Run
```powershell
npm install
npx tauri dev                 # Run in development mode
npx tauri build --no-bundle   # Build a single Release executable
```
The executable is created at `src-tauri\target\release\stargazer-bms-viewer-rs.exe`.

## Tests
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
If the game folder is not found, the tests against the real game folder are skipped.
