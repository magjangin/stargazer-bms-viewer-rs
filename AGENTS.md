# stargazer-bms-viewer-rs (`AGENTS.md`)

**Sixtar Gate: STARGAZER** 전용 독립 번들 BMS · 커버 · 음원 추출 뷰어 (**Tauri v2 + Rust + React 19 + TypeScript**).
기존 C#/.NET 10 + Avalonia 버전(`H:\source\repos\stargazer-bms-viewer`)을 Rust 네이티브 UnityFS/Mikazuki 파서와 Tauri v2 경량 데스크톱 앱으로 완전 이식한 버전이다.

## 대상 게임 및 데이터 경로
- **대상 게임:** Sixtar Gate: STARGAZER (Steam App ID `3446490`, Build `21205351`, LastUpdated `2026-01-10`, `AutoUpdateBehavior=0` 미고정; Unity)
- **기본 설치 경로:** `H:\steam\steamapps\common\Sixtar Gate STARGAZER`
- **트랙 번들:** `Sixtar Gate STARGAZER_Data\StreamingAssets\Tracks\*` (확장자 없는 번들 파일, `Tracks` AssetBundleManifest 제외)
  - 평문 `Mikazuki (#MKV::10000)` `TextAsset` 차트 (`01_C`~`04_C` COMET, `03_S`~`07_S` SOLAR, `06_V`~`10_V` NOVA)
  - `AudioClip` (`track`, FSB5) → FFmpeg로 `.ogg` / `.mp3` / `.wav` / `.flac` 변환 + `lofty` 태그/커버 임베딩
- **자켓 번들:** `Sixtar Gate STARGAZER_Data\StreamingAssets\Common\jackets` (~181 MB 단일 번들)
  - `jackets.manifest`로 스캔 시 커버 보유 여부를 즉시 판별하고, 런타임에는 `Arc<UnityBundle>` 단일 캐시(`JACKETS_BUNDLE_CACHE`)로 1회 로드 후 곡 선택 및 `rayon` 병렬 추출에서 재사용한다.

## BMS 역변환 규격
- `#BMSEDITER_PROFILE stargazer` / `#SUBTITLE Stargazer`
- `#WAV01 normal.wav`, `#WAV02 hold_start.wav`, `#WAV03 hold_end.wav`
- **4방향 채널 매핑:** `UP` → `16`, `RIGHT` → `12`, `DOWN` → `13`, `LEFT` → `11` (폴백: `0→16, 1→13, 2→11, _→12`)
- **노트 코드:** 탭 `01`, 홀드 시작 `02` / 끝 `03`, BPM 변경 `08` (`#BPM01..#BPMFF`), 192 ticks/measure + GCD 압축.
- **출력 규칙:** `#TPO` 기반 `#BMSEDITER_OFFSET`(마디 0 음원 시각의 음수, ms), 칸 충돌 시 덮어쓰지 않고 192→384→768 세분화 후 1/768 이웃 칸 배치(홀드 끝 고정), BPM 키 1e-6 반올림·255개 초과 경고, `#TITLE` 제어 문자·개행 제거 및 비유한 BPM/beat 가드 (`bms_exporter.rs` 테스트 참고).

## 아키텍처
- **Frontend (`src/`):** React 19 + Vite 6 (dev port `1427`, 다크 모드, 검색·필터, 체크박스 일괄 추출, 난이도별 BMS 뷰어·복사·저장, 원문 Mikazuki 미리보기, 추출 설정·결과 로그)
- **Backend (`src-tauri/src/`):**
  - `unity_bundle.rs`: 순수 Rust UnityFS (LZ4/LZMA) + SerializedFile + TypeTree 파서 (`open_assets_only` 메타데이터 빠른 읽기, 비압축 블록 직접 복사, 오프셋/크기 오버플로·TypeTree 깊이·0바이트 반복 배열·빈 리소스 경로 가드)
  - `mikazuki_parser.rs`: `#MKV::10000` (`#TPO::VAL:`, `#LNE::`, `#ARB::`, `#NOT::`, `VAL:[a,b]`, `LEN:[a,b]`, `LNK:1/2`) 파서 (UTF-8 BOM 제거, 비유한 수 무시, 중복 `#LNE`·`LNK:1` 보존, 토큰 경계 매칭, 결정론적 정렬)
  - `bms_exporter.rs`: STARGAZER 프로필 BMS 생성기 (`#TITLE` 제어 문자 치환, 비유한 BPM/beat 가드, 극단 `measure_beat` 오버플로 방지)
  - `bundle_scanner.rs`: `rayon` 병렬 트랙 스캐너 (`.manifest` 우선, 미존재·읽기 실패·빈 파싱 결과 시 번들 내부 직접 스캔 폴백, `jackets.manifest` BOM/빈 결과 폴백, `load_charts` 번들별 1회 오픈·파싱 재사용)
  - `media_exporter.rs`: Texture2D 디코딩(`texture2ddecoder` → 인플레이스 행 스왑 상하 반전 PNG, 무복사 슬라이스 디코딩, 치수·최소 블록 바이트 사전 검증·`try_reserve_exact`), FSB5 추출, FFmpeg 변환(중복 포맷 제거·태그/저장 오류 경고 보고), `lofty` 태그 임베딩, `rayon` 병렬 일괄 추출(트랙 번들 1회 오픈으로 음원·차트 공유, `JACKETS_BUNDLE_CACHE` 락 포이즌·중복 로드 방지 및 미사용 시 181 MB 자켓 번들 로드·디코딩 생략)
  - `lib.rs`: Tauri IPC 커맨드(`get_default_paths`, `load_library`, `load_song_detail`, `export_songs`, `save_text_file`, `open_folder`), 경로·중복 ID 검증 및 락 포이즌 방어, 단위/실기 테스트

## 빌드 · 테스트 · 패키징
```powershell
# 프론트엔드 빌드
Set-Location "H:\source\repos\stargazer-bms-viewer-rs"
npm install
npm run build

# Rust 단위 테스트 + 실제 게임 폴더 실측 테스트 + Clippy 점검
Set-Location "H:\source\repos\stargazer-bms-viewer-rs\src-tauri"
cargo test --release -- --nocapture
cargo clippy --all-targets

# Release 단일 .exe 패키징
Set-Location "H:\source\repos\stargazer-bms-viewer-rs"
npx tauri build --no-bundle
```
- **출력 실행 파일:** `H:\source\repos\stargazer-bms-viewer-rs\src-tauri\target\release\stargazer-bms-viewer-rs.exe` (11.44 MB / 11,996,160 bytes)
- **실측 검증 결과 (`H:\steam\steamapps\common\Sixtar Gate STARGAZER`):**
  - 번들 56개 병렬 스캔 → **56곡 / 168개 차트 / 커버 56곡 / 음원 56곡** (`403 ms`)
  - 샘플 (`414perspeed` / `04_C`): BPM 207, 레인 4, 노트 237 (탭 220, 홀드 17), BMS **2,218 바이트**, 커버 PNG **502,865 바이트**, 오디오 FSB5 **3,917,120 바이트**
