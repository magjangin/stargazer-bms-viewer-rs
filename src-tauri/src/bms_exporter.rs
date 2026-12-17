use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::models::{ParsedChart, ParsedNote};

const TICKS_PER_MEASURE: usize = 192;

pub struct BmsOutput {
    pub text: String,
    pub max_measure: i32,
    pub channel_counts: HashMap<String, usize>,
}

/// 소수점 최대 3자리까지 포맷하고 불필요한 끝 0/소수점을 제거 (`0.###` 호환)
fn format_bpm(val: f64) -> String {
    let s = format!("{val:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// STARGAZER 4방향 채널 매핑: 16=UP, 12=RIGHT, 13=DOWN, 11=LEFT
fn map_stargazer_channel(note: &ParsedNote) -> &'static str {
    let upper = note.lane_name.to_ascii_uppercase();
    if upper.contains("UP") {
        return "16";
    }
    if upper.contains("RIGHT") {
        return "12";
    }
    if upper.contains("DOWN") {
        return "13";
    }
    if upper.contains("LEFT") {
        return "11";
    }
    match note.lane_index {
        0 => "16",
        1 => "13",
        2 => "11",
        _ => "12",
    }
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn gcd_all(arr: &[[u8; 2]; TICKS_PER_MEASURE]) -> usize {
    let mut g = TICKS_PER_MEASURE;
    for (i, code) in arr.iter().enumerate() {
        if code != b"00" {
            g = gcd(g, i);
        }
    }
    g.max(1)
}

pub fn to_bms(chart: &ParsedChart, title_override: Option<&str>) -> BmsOutput {
    let mut out = String::with_capacity(8192);
    let title = title_override.unwrap_or(&chart.song_id);

    let _ = writeln!(out, "*---------------------- HEADER FIELD");
    let _ = writeln!(out, "#PLAYER 1");
    let _ = writeln!(out, "#TITLE {} [{}]", title, chart.chart_name);
    let _ = writeln!(out, "#SUBTITLE Stargazer");
    let _ = writeln!(out, "#BPM {}", format_bpm(chart.initial_bpm));
    let _ = writeln!(out, "#BMSEDITER_PROFILE stargazer");
    let _ = writeln!(out, "#WAV01 normal.wav");
    let _ = writeln!(out, "#WAV02 hold_start.wav");
    let _ = writeln!(out, "#WAV03 hold_end.wav");

    // BPM 변경 테이블 (#BPM01..#BPMFF)
    let mut bpm_ids: HashMap<u64, [u8; 2]> = HashMap::new();
    let mut next_bpm_idx: usize = 1;
    for ev in chart.bpm_events.iter().skip(1) {
        let key = ev.bpm.to_bits();
        if bpm_ids.contains_key(&key) {
            continue;
        }
        let hex = format!("{next_bpm_idx:02X}");
        let bytes = hex.as_bytes();
        let code = [bytes[0], bytes[1]];
        bpm_ids.insert(key, code);
        let _ = writeln!(out, "#BPM{hex} {}", format_bpm(ev.bpm));
        next_bpm_idx += 1;
        if next_bpm_idx > 255 {
            break;
        }
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "*---------------------- MAIN DATA FIELD");

    let mut events_by_measure: BTreeMap<(i32, &'static str), [[u8; 2]; TICKS_PER_MEASURE]> =
        BTreeMap::new();
    let mut max_measure: i32 = 0;
    let mut channel_counts: HashMap<String, usize> = HashMap::new();

    let mut place_event = |beat: f64, channel: &'static str, code: [u8; 2]| {
        let b = beat.max(0.0);
        let mut measure = b.floor() as i32;
        let mut tick = ((b - measure as f64) * TICKS_PER_MEASURE as f64).round() as usize;
        if tick >= TICKS_PER_MEASURE {
            measure += 1;
            tick -= TICKS_PER_MEASURE;
        }
        if measure > max_measure {
            max_measure = measure;
        }
        let arr = events_by_measure
            .entry((measure, channel))
            .or_insert([[b'0', b'0']; TICKS_PER_MEASURE]);
        arr[tick] = code;
    };

    for ev in chart.bpm_events.iter().skip(1) {
        if let Some(&code) = bpm_ids.get(&ev.bpm.to_bits()) {
            place_event(ev.measure_beat, "08", code);
        }
    }

    for note in &chart.notes {
        let channel = map_stargazer_channel(note);
        *channel_counts.entry(channel.to_string()).or_insert(0) += 1;

        if note.is_hold() {
            place_event(note.measure_beat, channel, *b"02");
            place_event(note.end_measure_beat, channel, *b"03");
        } else {
            place_event(note.measure_beat, channel, *b"01");
        }
    }

    for ((measure, channel), arr) in &events_by_measure {
        let step = gcd_all(arr);
        let _ = write!(out, "#{measure:03}{channel}:");
        let mut i = 0;
        while i < TICKS_PER_MEASURE {
            out.push(arr[i][0] as char);
            out.push(arr[i][1] as char);
            i += step;
        }
        out.push('\n');
    }

    BmsOutput {
        text: out,
        max_measure,
        channel_counts,
    }
}
