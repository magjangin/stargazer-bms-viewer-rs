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
- **노트 코드:** 탭 `01`, 홀드 시작 `02` / 끝 `03`, BPM 변경 `08` (`#BPM01..#BPMFF`), 768 ticks/measure + GCD 압축.
- **출력 규칙:** `#TPO` 기반 `#BMSEDITER_OFFSET`(마디 0 음원 시각의 음수, ms), 칸 충돌 시 덮어쓰지 않고 1/768 이웃 칸 배치(홀드 끝 고정), BPM 키 1e-6 반올림·255개 초과 경고, `#TITLE` 제어 문자·개행 제거 및 비유한 BPM/beat 가드 (`bms_exporter.rs` 테스트 참고).

## 아키텍처
- **Frontend (`src/`):** React 19 + Vite 6 (dev port `1427`, 다크 모드, 검색·필터, 체크박스 일괄 추출, 난이도별 BMS 뷰어·복사·저장, 원문 Mikazuki 미리보기, 추출 설정·결과 로그)
- **Backend (`src-tauri/src/`):**
  - `unity_bundle.rs`: 순수 Rust UnityFS (LZ4/LZMA) + SerializedFile + TypeTree 파서 (`open_assets_only` 메타데이터 빠른 읽기, 비압축 블록 직접 복사, 오프셋/크기 오버플로·LZMA/LZ4 512 MiB 상한·TypeTree 깊이·0바이트 반복 배열·빈 리소스 경로 가드)
  - `mikazuki_parser.rs`: `#MKV::10000` (`#TPO::VAL:`, `#LNE::`, `#ARB::`, `#NOT::`, `VAL:[a,b]`, `LEN:[a,b]`, `LNK:1/2`) 파서 (UTF-8 BOM 제거, 비유한 수 및 누적 beat/시간 오버플로 무시, 중복 `#LNE`·`LNK:1` 보존, 토큰 경계 매칭, 결정론적 정렬)
  - `bms_exporter.rs`: STARGAZER 프로필 BMS 생성기 (`#TITLE` 제어 문자 치환, 비유한 BPM/beat 가드, 극단 `measure_beat` 오버플로 방지, 충돌 배치 스택 배열 사용)
  - `bundle_scanner.rs`: `rayon` 병렬 트랙 스캐너 (`.manifest` 우선, 미존재·읽기 실패·빈 파싱 결과 시 번들 내부 직접 스캔 폴백, `jackets.manifest` BOM/빈 결과 폴백, `load_charts` 번들별 1회 오픈·파싱 재사용)
  - `media_exporter.rs`: Texture2D 디코딩(`texture2ddecoder` → 인플레이스 행 스왑 상하 반전 PNG, 무복사 슬라이스 디코딩, 치수·최소 블록 바이트 사전 검증·`try_reserve_exact`), FSB5 추출, FFmpeg 변환(120초 타임아웃·stderr 드레인·빈 출력 검증·중복 포맷 제거·태그/저장 오류 경고 보고), `write_atomic` 동일 디렉터리 임시 파일 원자적 교체(커버 PNG·BMS·`info.json`·음원), `lofty` 태그 임베딩, `rayon` 병렬 일괄 추출(트랙 번들 1회 오픈으로 음원·차트 공유, `JACKETS_BUNDLE_CACHE` 락 포이즌·중복 로드 방지 및 미사용 시 181 MB 자켓 번들 로드·디코딩 생략)
  - `lib.rs`: Tauri IPC 커맨드(`get_default_paths`, `load_library`, `load_song_detail`, `export_songs`, `save_text_file`, `open_folder`), `save_text_file` 원자적 저장, 경로·중복 ID 검증 및 락 포이즌 방어, 단위/실기 테스트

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
- **출력 실행 파일:** `H:\source\repos\stargazer-bms-viewer-rs\src-tauri\target\release\stargazer-bms-viewer-rs.exe` (11.73 MB / 12,297,216 bytes)
- **실측 검증 결과 (`H:\steam\steamapps\common\Sixtar Gate STARGAZER`):**
  - 번들 56개 병렬 스캔 → **56곡 / 168개 차트 / 커버 56곡 / 음원 56곡** (`403 ms`)
  - 샘플 (`414perspeed` / `04_C`): BPM 207, 레인 4, 노트 237 (탭 220, 홀드 17), BMS **2,218 바이트**, 커버 PNG **502,865 바이트**, 오디오 FSB5 **3,917,120 바이트**

> **쓰는 실행 파일은 `publish\stargazer-bms-viewer-rs.exe`에 둔다(Git 제외, 2026-12-26):** `src-tauri\target`은 디스크를 정리할 때 통째로 지워져 EXE까지 두 번 사라졌다. 새로 빌드하면 `target\release`의 EXE를 `publish`로 복사한다.

## 노트를 놓는 격자 (2026-12-23)

- 노트와 BPM 변경은 한 마디 **768분할**에 반올림해 놓고, 줄 길이는 최대공약수로 줄인다(`src-tauri/src/bms_exporter.rs`의 `fine_tick`). 닷넷판 `BmsEventGrid.BasePos`와 같은 규칙이며, 두 판을 함께 고친다.
- 예전에는 192분할에 먼저 반올림하고 칸이 겹칠 때만 768분할을 썼다. 그래서 5·7연음처럼 격자 밖에 놓인 노트가 최대 1/384마디(BPM 120에서 5.2ms) 어긋났다. **192분할로 되돌리지 말 것.**
- 전체 168개 채보를 모드 파서로 다시 읽은 비교: 3ms 넘게 어긋난 노트 4 → 0개(최대 0.77ms). `startingpointremix` `03_S`만 달라졌으므로 다른 채보는 다시 뽑지 않아도 된다.
- 두 판 비교(2026-12-23): 168개 채보의 이벤트가 두 판에서 모두 같다.
- **테스트:** `grid_*` 포함 `cargo test --lib` 42개 통과 (2026-12-26 기준, `write_atomic`·FFmpeg 타임아웃 테스트 추가).

## 곡 목록과 자켓 (2026-12-23)

- 왼쪽 목록은 리듬게임 곡 목록처럼 **맨 왼쪽에 자켓**이 온다. 자켓을 빼거나 글자만 있는 목록으로 되돌리지 말 것(사용자 요청). 닷넷판 `stargazer-bms-viewer`도 같은 모양이다.
- 자켓 출처: `Common\jackets` 번들의 곡 ID와 이름이 같은 텍스처. 상세 화면의 커버와 같다.
- 제목 출처: `Tables\tracks` 번들의 TextAsset `Tracks`(탭 표). 열은 첫 줄의 이름으로 찾는다(`titles.rs`).
- 화면에 보이는 제목·아티스트는 목록과 상세 제목에만 쓴다. BMS의 `#TITLE`과 추출 폴더 이름은 전과 같다.
- `src-tauri/src/jackets/`, `src/SongRow.tsx`, `src/song-row.css`는 `-rs` 뷰어 8곳이 함께 쓰는 같은 파일이다. **한 곳만 고치지 말 것.** 게임마다 다른 것은 자켓 위치(`JacketRef`)와 제목(`ListRow`)을 정하는 부분뿐이다.
- 읽는 방식: 줄은 가상 목록이 아니라 `<img loading="lazy">`로 그린다. 보이는 줄의 그림을 `http://jacket.localhost/<곡 ID>`로 요청하면 `jackets::serve`가 작업자 2개로 읽는다. 방금 보인 것이 먼저고, 한 파일은 한 작업자만 연다. 번들은 풀지 않고 필요한 조각만 읽는다.
- 줄인 그림(짧은 변 112px PNG)은 `%LOCALAPPDATA%\hwa-bms-viewer-rs\jackets\stargazer`에 남아 다음 실행 때 바로 나온다. 게임 파일의 크기나 수정 시각이 바뀌면 새로 읽고, 4000장을 넘으면 오래된 것부터 지운다. 폴더를 통째로 지워도 된다.
- 화면 배치: `.workspace`의 오른쪽 칸은 `minmax(0, 1fr)`이다. `1fr`로 두면 긴 BMS 줄이 칸을 창보다 넓게 밀어내 추출·복사·저장 버튼이 잘린다(DEFLATE에서 실제로 잘려 있었다).
- 자켓을 읽지 못하면 ♪ 칸으로 두고 목록·변환·추출은 그대로 돌아간다.
- 확인: 단위 시험 36개. 실제 게임 자료로 모든 곡의 제목·아티스트·자켓을 읽어 닷넷판과 대조했고, 앱을 띄워 목록·선택·체크·중간으로 바로 내리기를 확인했다.
  - 모든 곡 표로 뽑기: `$env:JACKET_ROWS="C:\경로\rows.tsv"; cargo test --release --lib -- --nocapture`

## info.json과 실패 판정 (2026-12-26)

- `info.json`은 음원·채보·자켓 가운데 하나라도 나왔거나 `info.json`만 뽑을 때만 만든다. 항상 만들면 음원과 채보가 모두 실패해도 파일이 하나 생겨 성공으로 표시된다(하루 동안 그랬다). 기준은 `deflate-bms-viewer-rs`와 같다.
