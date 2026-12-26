mod bms_exporter;
mod bundle_scanner;
mod jackets;
mod media_exporter;
mod mikazuki_parser;
mod models;
mod titles;
mod unity_bundle;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

use tauri::{Manager, State};

use models::{
    ChartViewItem, ExtractBatchResult, ExtractOptions, IndexResponse, SongDetailResponse, SongEntry,
};

struct AppState {
    songs_by_id: Mutex<HashMap<String, SongEntry>>,
}

#[tauri::command]
fn get_default_paths() -> (String, Option<String>) {
    let ff = media_exporter::find_ffmpeg().map(|p| p.to_string_lossy().to_string());
    (bundle_scanner::get_default_game_root(), ff)
}

#[tauri::command]
async fn load_library(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<IndexResponse, String> {
    let root_str = bundle_scanner::normalize_game_root(path.as_deref());
    let root_clone = root_str.clone();

    let (songs, bundle_count, duration_ms) = tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        let dir = PathBuf::from(&root_clone);
        let (songs, bundle_count) = bundle_scanner::scan_songs(&dir)?;
        let elapsed = started.elapsed().as_millis();
        Ok::<_, String>((songs, bundle_count, elapsed))
    })
    .await
    .map_err(|e| format!("인덱싱 스레드 오류: {e}"))??;

    let total_songs = songs.len();
    let total_charts: usize = songs.iter().map(|s| s.charts.len()).sum();

    {
        let mut map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
        map.clear();
        for s in &songs {
            map.insert(s.id.clone(), s.clone());
        }
    }

    Ok(IndexResponse {
        game_root: root_str,
        bundle_count,
        total_songs,
        total_charts,
        duration_ms,
        songs,
    })
}

#[tauri::command]
async fn load_song_detail(
    state: State<'_, AppState>,
    id: String,
) -> Result<SongDetailResponse, String> {
    let song = {
        let map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&id)
            .cloned()
            .ok_or_else(|| format!("곡을 찾을 수 없습니다: {id}"))?
    };

    tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();

        let cover_data_url = song.cover_bundle_path.as_deref().and_then(|bp| {
            media_exporter::extract_cover_png(Path::new(bp), song.cover_asset_name.as_deref())
                .map(|png| media_exporter::cover_to_data_url(&png))
        });

        let mut charts = Vec::with_capacity(song.charts.len());
        let mut chart_errors = Vec::new();
        for (slot, parsed_res) in song
            .charts
            .iter()
            .zip(bundle_scanner::load_charts(&song, &song.charts))
        {
            let parsed = match parsed_res {
                Ok(parsed) => parsed,
                Err(e) => {
                    chart_errors.push(format!("{}: {e}", slot.name));
                    continue;
                }
            };
            let bms = bms_exporter::to_bms(&parsed, Some(&song.title));
            charts.push(ChartViewItem {
                name: slot.name.clone(),
                difficulty_label: slot.difficulty_label.clone(),
                initial_bpm: parsed.initial_bpm,
                duration_sec: parsed.duration_sec,
                lane_count: parsed.lane_names.len(),
                note_count: parsed.notes.len(),
                tap_count: parsed.tap_count(),
                hold_count: parsed.hold_count(),
                bpm_change_count: parsed.bpm_events.len().saturating_sub(1),
                max_measure: bms.max_measure,
                channel_counts: bms.channel_counts,
                bms_text: bms.text,
                raw_preview_text: parsed.raw_preview_text,
                bms_warnings: bms.warnings,
            });
        }

        Ok(SongDetailResponse {
            id: song.id,
            cover_data_url,
            charts,
            chart_errors,
            load_ms: started.elapsed().as_millis(),
        })
    })
    .await
    .map_err(|e| format!("곡 로드 스레드 오류: {e}"))?
}

#[tauri::command]
async fn export_songs(
    state: State<'_, AppState>,
    ids: Vec<String>,
    output_dir: String,
    options: ExtractOptions,
) -> Result<ExtractBatchResult, String> {
    let trimmed_out = output_dir.trim();
    if trimmed_out.is_empty() {
        return Err("출력 폴더 경로가 비어 있습니다.".into());
    }
    let songs: Vec<SongEntry> = {
        let map = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = HashSet::new();
        ids.iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|u| map.get(u).cloned())
            .collect()
    };
    if songs.is_empty() {
        return Err("추출할 곡이 없습니다.".into());
    }
    let out_path = PathBuf::from(trimmed_out);

    tauri::async_runtime::spawn_blocking(move || {
        media_exporter::export_batch(&songs, &out_path, &options)
    })
    .await
    .map_err(|e| format!("추출 스레드 오류: {e}"))
}

#[tauri::command]
fn save_text_file(path: String, content: String) -> Result<usize, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("저장할 파일 경로가 비어 있습니다.".into());
    }
    let bytes = content.as_bytes();
    media_exporter::write_atomic(Path::new(trimmed), bytes)
        .map_err(|e| format!("파일 저장 실패: {e}"))?;
    Ok(bytes.len())
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("폴더 경로가 비어 있습니다.".into());
    }
    let p = Path::new(trimmed);
    if !p.is_dir() {
        return Err(format!("폴더가 존재하지 않습니다: {trimmed}"));
    }
    Command::new("explorer")
        .arg(p)
        .spawn()
        .map_err(|e| format!("탐색기 실행 실패: {e}"))?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            songs_by_id: Mutex::new(HashMap::new()),
        })
        .register_asynchronous_uri_scheme_protocol(jackets::SCHEME, {
            let loader = jackets::JacketLoader::new("stargazer");
            move |context, request, responder| {
                let state = context.app_handle().state::<AppState>();
                jackets::serve(&loader, &request, responder, |id| {
                    let songs = state.songs_by_id.lock().unwrap_or_else(|e| e.into_inner());
                    songs.get(id)?.row.jacket.clone()
                });
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            get_default_paths,
            load_library,
            load_song_detail,
            export_songs,
            save_text_file,
            open_folder
        ])
        .run(tauri::generate_context!())
        .expect("STARGAZER BMS Viewer RS 실행 중 오류가 발생했습니다.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BpmEvent, NoteKind, ParsedChart, ParsedNote};

    #[test]
    fn test_mikazuki_parser_and_bms_export() {
        let sample_mkv = "\
#MKV::10000
#TPO::VAL:100
#LNE::UID:L0/LID:UP
#LNE::UID:L1/LID:DOWN
#LNE::UID:L2/LID:LEFT
#LNE::UID:L3/LID:RIGHT
#ARB::BPM:160/LEN:[192,48]
#NOT::PTR:L0/VAL:[0,1]/LNK:0
#NOT::PTR:L2/VAL:[1,1]/LNK:1
#NOT::PTR:L2/VAL:[3,1]/LNK:2
#ARB::BPM:180/LEN:[192,48]
#NOT::PTR:L3/VAL:[0,1]/LNK:0
#NOT::PTR:L1/VAL:[2,1]/LNK:0
";
        let chart = mikazuki_parser::parse("sg_001", "07_S", sample_mkv);
        assert_eq!(chart.initial_bpm, 160.0);
        assert_eq!(chart.bpm_events.len(), 2);
        assert_eq!(chart.lane_names.len(), 4);
        assert_eq!(chart.notes.len(), 4);
        assert_eq!(chart.tap_count(), 3);
        assert_eq!(chart.hold_count(), 1);

        let bms = bms_exporter::to_bms(&chart, Some("STARGAZER Test"));
        assert!(bms.text.contains("#TITLE STARGAZER Test [07_S]"));
        assert!(bms.text.contains("#SUBTITLE Stargazer"));
        assert!(bms.text.contains("#BPM 160"));
        assert!(bms.text.contains("#BPM01 180"));
        assert!(bms.text.contains("#BMSEDITER_PROFILE stargazer"));
        assert!(bms.text.contains("#WAV01 normal.wav"));
        assert!(bms.text.contains("#WAV02 hold_start.wav"));
        assert!(bms.text.contains("#WAV03 hold_end.wav"));
        assert!(bms.text.contains("#00016:01"));
        assert!(bms.text.contains("#00011:00020003"));
        assert!(bms.text.contains("#00108:01"));
        assert!(bms.text.contains("#00112:01"));
        assert!(bms.text.contains("#00113:0001"));
    }

    #[test]
    fn test_parsed_chart_counts_and_fallback_channels() {
        let notes = vec![
            ParsedNote {
                time_sec: 0.0,
                end_time_sec: 0.0,
                measure_beat: 0.0,
                end_measure_beat: 0.0,
                lane_index: 0,
                lane_name: "Lane1".into(),
                kind: NoteKind::Tap,
            },
            ParsedNote {
                time_sec: 0.5,
                end_time_sec: 1.25,
                measure_beat: 0.25,
                end_measure_beat: 0.625,
                lane_index: 2,
                lane_name: "Lane3".into(),
                kind: NoteKind::Hold,
            },
        ];
        let chart = ParsedChart {
            song_id: "sg_001".into(),
            chart_name: "07_S".into(),
            initial_bpm: 160.0,
            duration_sec: 2.0,
            lane_names: vec!["Lane1".into(), "Lane2".into(), "Lane3".into()],
            notes,
            bpm_events: vec![BpmEvent {
                time_sec: 0.0,
                measure_beat: 0.0,
                bpm: 160.0,
            }],
            raw_preview_text: "raw".into(),
        };

        assert_eq!(chart.tap_count(), 1);
        assert_eq!(chart.hold_count(), 1);

        let bms = bms_exporter::to_bms(&chart, Some("STARGAZER Test"));
        assert!(bms.text.contains("#TITLE STARGAZER Test [07_S]"));
        assert!(bms.text.contains("#BPM 160"));
        assert!(bms.text.contains("#00016:01"));
        assert!(bms.text.contains("#00011:0000020000030000"));
    }

    #[test]
    fn test_real_stargazer_game_folder_scan_and_decode() {
        let root_str = bundle_scanner::get_default_game_root();
        let root = Path::new(&root_str);
        if !root.is_dir() {
            println!("Skipping real STARGAZER test: directory not found ({root_str})");
            return;
        }

        let t0 = Instant::now();
        let (songs, bundle_count) = bundle_scanner::scan_songs(root).unwrap();
        let elapsed_ms = t0.elapsed().as_millis();
        let total_charts: usize = songs.iter().map(|s| s.charts.len()).sum();
        let cover_cnt = songs.iter().filter(|s| s.has_cover).count();
        let audio_cnt = songs.iter().filter(|s| s.has_audio).count();

        println!(
            "[STARGAZER RS 실측] 경로: {root_str}\n  번들 {}개 스캔 → 총 {}곡, 차트 {}개, 커버 {}곡, 음원 {}곡 — {} ms",
            bundle_count,
            songs.len(),
            total_charts,
            cover_cnt,
            audio_cnt,
            elapsed_ms
        );
        assert!(!songs.is_empty(), "STARGAZER 곡이 1곡 이상 발견되어야 합니다.");
        assert!(total_charts >= songs.len(), "차트 수가 곡 수 이상이어야 합니다.");

        let sample = songs
            .iter()
            .find(|s| s.has_cover && s.has_audio && !s.charts.is_empty())
            .or_else(|| songs.first())
            .expect("샘플 곡 없음");

        let t1 = Instant::now();
        let chart = bundle_scanner::load_chart(sample, &sample.charts[0]).unwrap();
        let bms = bms_exporter::to_bms(&chart, Some(&sample.title));
        assert!(bms.text.contains("#TITLE"));
        assert!(bms.text.contains("#BMSEDITER_PROFILE stargazer"));

        let cover_len = sample
            .cover_bundle_path
            .as_deref()
            .and_then(|bp| {
                media_exporter::extract_cover_png(Path::new(bp), sample.cover_asset_name.as_deref())
            })
            .map(|b| b.len())
            .unwrap_or(0);

        let audio_len = sample
            .audio_bundle_path
            .as_deref()
            .and_then(|bp| {
                media_exporter::extract_audio_fsb(Path::new(bp), sample.audio_asset_name.as_deref())
            })
            .map(|b| b.len())
            .unwrap_or(0);

        println!(
            "[STARGAZER RS 샘플] '{}' / '{}' (BPM {}, 레인 {}, 노트 {}, 탭 {}, 홀드 {}, BMS {}바이트, 커버 PNG {}바이트, 오디오 FSB5 {}바이트) — {} ms",
            sample.title,
            sample.charts[0].name,
            chart.initial_bpm,
            chart.lane_names.len(),
            chart.notes.len(),
            chart.tap_count(),
            chart.hold_count(),
            bms.text.len(),
            cover_len,
            audio_len,
            t1.elapsed().as_millis()
        );
        assert!(bms.text.len() > 100);
        if sample.has_cover {
            assert!(cover_len > 0, "커버 PNG 디코딩 실패: {}", sample.id);
        }
        if sample.has_audio {
            assert!(audio_len > 0, "오디오 FSB5 추출 실패: {}", sample.id);
        }
    }
}
