[한국어](README.md) · [English](README.en.md) · [日本語](README.ja.md) · [简体中文](README.zh-CN.md)

# stargazer-bms-viewer-rs

**Sixtar Gate: STARGAZER** 전용 독립 번들 BMS · 커버 · 음원 추출 뷰어입니다.
C#/.NET 10 + Avalonia로 만든 `stargazer-bms-viewer`를 **Tauri v2 + Rust + React**로 옮긴 버전입니다.

## 주요 기능
- `StreamingAssets\Tracks\*` 번들에서 평문 `Mikazuki (#MKV::10000)` 차트(COMET · SOLAR · NOVA)와 `AudioClip (track)` 음원을 읽습니다.
- `StreamingAssets\Common\jackets` 번들에서 곡별 커버를 PNG로 꺼냅니다.
- 차트를 `#BMSEDITER_PROFILE stargazer` 규격의 `.bms`로 되돌립니다.
- 곡 검색·필터(`전체` / `음원 있음` / `커버 있음`), 난이도별 BMS 미리보기·복사·저장, 원문 Mikazuki 보기를 지원합니다.
- 체크한 곡을 한 번에 추출합니다. 음원 형식(`ogg` / `mp3` / `wav` / `flac`)과 포함 항목(커버 PNG, 전 난이도 BMS, `info.json`, 음원 태그·커버 임베딩, 한 폴더에 평탄 저장)을 고를 수 있습니다.

## BMS 변환 규격
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`, `#WAV02 hold_start.wav`, `#WAV03 hold_end.wav`
- 채널: `UP` → `16`, `RIGHT` → `12`, `DOWN` → `13`, `LEFT` → `11`
- 노트: 탭 `01`, 홀드 시작 `02` / 끝 `03`, BPM 변경은 채널 `08` (`#BPM01`..`#BPMFF`)
- 마디당 192틱으로 배치한 뒤 최대공약수로 줄입니다.

## 기술 스택
- Tauri 2 (`tauri-plugin-dialog`)
- Rust: `rayon`, `lz4_flex`, `lzma-rs`, `texture2ddecoder`, `png`, `lofty`
- React 19 + TypeScript + Vite 6

UnityFS 번들(LZ4/LZMA), SerializedFile, TypeTree는 외부 도구 없이 Rust 코드로 직접 읽습니다.

## 준비물
- Windows
- Node.js와 npm
- Rust 툴체인(`cargo`)과 Tauri v2 빌드 환경
- FFmpeg: 음원 변환에 씁니다. `C:\ffmpeg\bin\ffmpeg.exe` 또는 `PATH`에 있는 `ffmpeg.exe`를 찾습니다.
- 게임 설치 폴더: 앱이 몇 가지 기본 경로를 먼저 찾아보고, 없으면 앱에서 직접 고르면 됩니다.

## 빌드 및 실행
```powershell
npm install
npx tauri dev                 # 개발 모드로 실행
npx tauri build --no-bundle   # Release 단일 실행 파일 만들기
```
실행 파일은 `src-tauri\target\release\stargazer-bms-viewer-rs.exe`에 만들어집니다.

## 테스트
```powershell
cd src-tauri
cargo test --release -- --nocapture
```
게임 폴더를 찾지 못하면 실제 게임 폴더 테스트는 건너뜁니다.
