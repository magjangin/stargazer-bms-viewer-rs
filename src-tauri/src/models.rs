use std::collections::HashMap;
use serde::{Deserialize, Serialize};

use crate::jackets::ListRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteKind {
    Tap,
    Hold,
    Gate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSlot {
    pub name: String,
    pub difficulty_label: String,
    pub bundle_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongEntry {
    pub id: String,
    pub title: String,
    pub bundle_path: String,
    pub charts: Vec<ChartSlot>,
    pub cover_bundle_path: Option<String>,
    pub cover_asset_name: Option<String>,
    pub audio_bundle_path: Option<String>,
    pub audio_asset_name: Option<String>,
    pub has_cover: bool,
    pub has_audio: bool,
    /// 곡 목록에 보일 것
    pub row: ListRow,
}

#[derive(Debug, Clone)]
pub struct BpmEvent {
    #[allow(dead_code)]
    pub time_sec: f64,
    pub measure_beat: f64,
    pub bpm: f64,
}

#[derive(Debug, Clone)]
pub struct ParsedNote {
    pub time_sec: f64,
    pub end_time_sec: f64,
    pub measure_beat: f64,
    pub end_measure_beat: f64,
    pub lane_index: i32,
    pub lane_name: String,
    #[allow(dead_code)]
    pub kind: NoteKind,
}

impl ParsedNote {
    pub fn is_hold(&self) -> bool {
        self.end_time_sec > self.time_sec + 0.001
    }
}

#[derive(Debug, Clone)]
pub struct ParsedChart {
    pub song_id: String,
    pub chart_name: String,
    pub initial_bpm: f64,
    pub duration_sec: f64,
    pub lane_names: Vec<String>,
    pub notes: Vec<ParsedNote>,
    pub bpm_events: Vec<BpmEvent>,
    pub raw_preview_text: String,
}

impl ParsedChart {
    pub fn tap_count(&self) -> usize {
        self.notes.iter().filter(|n| !n.is_hold()).count()
    }

    pub fn hold_count(&self) -> usize {
        self.notes.iter().filter(|n| n.is_hold()).count()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexResponse {
    pub game_root: String,
    pub bundle_count: usize,
    pub total_songs: usize,
    pub total_charts: usize,
    pub duration_ms: u128,
    pub songs: Vec<SongEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartViewItem {
    pub name: String,
    pub difficulty_label: String,
    pub initial_bpm: f64,
    pub duration_sec: f64,
    pub lane_count: usize,
    pub note_count: usize,
    pub tap_count: usize,
    pub hold_count: usize,
    pub bpm_change_count: usize,
    pub max_measure: i32,
    pub channel_counts: HashMap<String, usize>,
    pub bms_text: String,
    pub raw_preview_text: String,
    /// BMS 변환 중 생긴 경고 (충돌 병합, BPM 테이블 초과 등)
    pub bms_warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongDetailResponse {
    pub id: String,
    pub cover_data_url: Option<String>,
    pub charts: Vec<ChartViewItem>,
    /// 파싱에 실패한 차트별 오류 메시지 (`난이도: 사유`)
    pub chart_errors: Vec<String>,
    pub load_ms: u128,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractOptions {
    pub formats: Vec<String>,
    pub include_cover: bool,
    pub include_bms: bool,
    pub include_info: bool,
    pub embed_tags: bool,
    pub flat_layout: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongExportResult {
    pub id: String,
    pub title: String,
    pub output_dir: String,
    pub exported_files: Vec<String>,
    pub bms_count: usize,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractBatchResult {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub duration_ms: u128,
    pub results: Vec<SongExportResult>,
}
