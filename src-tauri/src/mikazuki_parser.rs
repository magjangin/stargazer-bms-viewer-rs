use std::collections::HashMap;

use crate::models::{BpmEvent, NoteKind, ParsedChart, ParsedNote};

/// Sixtar Gate: STARGAZER Mikazuki (`#MKV::10000`) 평문 차트 파서
pub fn parse(song_id: &str, chart_name: &str, text: &str) -> ParsedChart {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut lanes: Vec<(String, String)> = Vec::new();
    let mut lane_index_by_uid: HashMap<String, usize> = HashMap::new();

    let mut offset_sec: f64 = 0.0;
    let mut current_time_sec: f64 = 0.0;
    let mut current_beat: f64 = 0.0; // 1.0 = 4/4 한 마디 (4분음표 4개)
    let mut current_bpm: f64 = 120.0;
    let mut initial_bpm: f64 = 0.0;
    let mut area_len_beats: f64 = 1.0;

    let mut bpm_events: Vec<BpmEvent> = Vec::new();
    let mut notes: Vec<ParsedNote> = Vec::new();
    let mut active_holds: HashMap<usize, (f64, f64, String, NoteKind)> = HashMap::new();

    for raw_line in text.split('\n') {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix("#TPO::VAL:") {
            if let Ok(val) = rest.trim().parse::<f64>() {
                if val.is_finite() {
                    offset_sec = val / 1000.0;
                }
            }
        } else if line.starts_with("#LNE::") {
            let uid = extract_token(line, "UID:");
            let lid = extract_token(line, "LID:");
            if uid.is_empty() {
                continue;
            }
            let resolved_lid = if lid.is_empty() {
                uid.to_string()
            } else {
                lid.to_string()
            };
            if let Some(&existing) = lane_index_by_uid.get(uid) {
                lanes[existing].1 = resolved_lid;
            } else {
                let idx = lanes.len();
                lanes.push((uid.to_string(), resolved_lid));
                lane_index_by_uid.insert(uid.to_string(), idx);
            }
        } else if line.starts_with("#ARB::") {
            if !bpm_events.is_empty() {
                let delta_time = area_len_beats * (240.0 / current_bpm);
                let next_beat = current_beat + area_len_beats;
                let next_time = current_time_sec + delta_time;
                if delta_time.is_finite() && next_beat.is_finite() && next_time.is_finite() {
                    current_beat = next_beat;
                    current_time_sec = next_time;
                }
            }

            let bpm_str = extract_token(line, "BPM:");
            if let Ok(bpm) = bpm_str.parse::<f64>() {
                if bpm.is_finite() && bpm > 0.0 {
                    if initial_bpm <= 0.0 {
                        initial_bpm = bpm;
                    }
                    if bpm_events.is_empty() || (bpm - current_bpm).abs() > 0.001 {
                        bpm_events.push(BpmEvent {
                            time_sec: offset_sec + current_time_sec,
                            measure_beat: current_beat,
                            bpm,
                        });
                    }
                    current_bpm = bpm;
                }
            }

            if let Some((num, den)) = parse_bracket_pair(line, "LEN:[") {
                if den > 0.0 {
                    let beats_in_4 = num / den;
                    let candidate = beats_in_4 / 4.0;
                    area_len_beats = if candidate.is_finite() && candidate > 0.0 {
                        candidate
                    } else {
                        1.0
                    };
                }
            }
        } else if line.starts_with("#NOT::") {
            let ptr = extract_token(line, "PTR:");
            let Some(&lane_idx) = lane_index_by_uid.get(ptr) else {
                continue;
            };

            let Some((beat_idx, beat_split)) = parse_bracket_pair(line, "VAL:[") else {
                continue;
            };
            if beat_split <= 0.0 {
                continue;
            }

            let beat_in_area = (beat_idx / beat_split) / 4.0;
            let abs_beat = current_beat + beat_in_area;
            let abs_time =
                offset_sec + current_time_sec + (beat_idx / beat_split) * (60.0 / current_bpm);
            if !abs_beat.is_finite() || !abs_time.is_finite() {
                continue;
            }

            let lnk = extract_token(line, "LNK:").parse::<i32>().unwrap_or(0);
            let lane_name = lanes[lane_idx].1.clone();
            let kind = if lane_name.to_ascii_uppercase().contains("GATE") {
                NoteKind::Gate
            } else if lnk > 0 {
                NoteKind::Hold
            } else {
                NoteKind::Tap
            };

            if lnk == 1 {
                // 닫히지 않은 이전 LNK:1이 남아 있으면 탭(Gate는 Gate)으로 보존한다.
                if let Some((s_time, s_beat, s_lane, s_kind)) =
                    active_holds.insert(lane_idx, (abs_time, abs_beat, lane_name, kind))
                {
                    notes.push(ParsedNote {
                        time_sec: s_time,
                        end_time_sec: s_time,
                        measure_beat: s_beat,
                        end_measure_beat: s_beat,
                        lane_index: lane_idx as i32,
                        lane_name: s_lane,
                        kind: if s_kind == NoteKind::Gate {
                            NoteKind::Gate
                        } else {
                            NoteKind::Tap
                        },
                    });
                }
            } else if lnk == 2 {
                if let Some((s_time, s_beat, s_lane, _)) = active_holds.remove(&lane_idx) {
                    notes.push(ParsedNote {
                        time_sec: s_time,
                        end_time_sec: s_time.max(abs_time),
                        measure_beat: s_beat,
                        end_measure_beat: s_beat.max(abs_beat),
                        lane_index: lane_idx as i32,
                        lane_name: s_lane,
                        kind: NoteKind::Hold,
                    });
                } else {
                    notes.push(ParsedNote {
                        time_sec: abs_time,
                        end_time_sec: abs_time,
                        measure_beat: abs_beat,
                        end_measure_beat: abs_beat,
                        lane_index: lane_idx as i32,
                        lane_name,
                        kind,
                    });
                }
            } else {
                notes.push(ParsedNote {
                    time_sec: abs_time,
                    end_time_sec: abs_time,
                    measure_beat: abs_beat,
                    end_measure_beat: abs_beat,
                    lane_index: lane_idx as i32,
                    lane_name,
                    kind,
                });
            }
        }
    }

    // 짝이 안 닫힌 홀드 시작 노트 방어 처리
    for (lane_idx, (s_time, s_beat, s_lane, s_kind)) in active_holds {
        notes.push(ParsedNote {
            time_sec: s_time,
            end_time_sec: s_time,
            measure_beat: s_beat,
            end_measure_beat: s_beat,
            lane_index: lane_idx as i32,
            lane_name: s_lane,
            kind: if s_kind == NoteKind::Gate {
                NoteKind::Gate
            } else {
                NoteKind::Tap
            },
        });
    }

    notes.sort_by(|a, b| {
        a.time_sec
            .total_cmp(&b.time_sec)
            .then_with(|| a.measure_beat.total_cmp(&b.measure_beat))
            .then_with(|| a.lane_index.cmp(&b.lane_index))
    });
    let duration_sec = if notes.is_empty() {
        if current_time_sec.is_finite() {
            current_time_sec.max(0.0)
        } else {
            0.0
        }
    } else {
        notes
            .iter()
            .map(|n| n.end_time_sec)
            .filter(|t| t.is_finite())
            .fold(0.0_f64, f64::max)
    };
    if !initial_bpm.is_finite() || initial_bpm <= 0.0 {
        initial_bpm = 120.0;
    }

    let lane_names: Vec<String> = lanes.into_iter().map(|(_, lid)| lid).collect();
    let raw_preview_text = truncate_chars(text, 12000);

    ParsedChart {
        song_id: song_id.to_string(),
        chart_name: chart_name.to_string(),
        initial_bpm,
        duration_sec,
        lane_names,
        notes,
        bpm_events,
        raw_preview_text,
    }
}

fn extract_token<'a>(line: &'a str, prefix: &str) -> &'a str {
    let body = line.split_once("::").map(|(_, r)| r).unwrap_or(line);
    for part in body.split('/') {
        if let Some(val) = part.trim_start().strip_prefix(prefix) {
            return val.trim();
        }
    }
    ""
}

fn parse_bracket_pair(line: &str, prefix: &str) -> Option<(f64, f64)> {
    let idx = line.find(prefix)?;
    let rest = &line[idx + prefix.len()..];
    let end = rest.find(']')?;
    let inner = &rest[..end];
    let (a, b) = inner.split_once(',')?;
    let num = a.trim().parse::<f64>().ok()?;
    let den = b.trim().parse::<f64>().ok()?;
    if !num.is_finite() || !den.is_finite() {
        return None;
    }
    Some((num, den))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}\n... (생략됨)")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_utf8_bom_and_handles_duplicate_lnk1_and_lanes() {
        let mkv = "\u{FEFF}#MKV::10000\n\
#TPO::VAL:120\n\
#LNE::UID:L0/LID:UP\n\
#LNE::UID:L0/LID:UP\n\
#ARB::MYBPM:999/BPM:150/LEN:[4,1]\n\
#NOT::PTR:L0/VAL:[0,1]/LNK:1\n\
#NOT::PTR:L0/VAL:[1,1]/LNK:1\n\
#NOT::PTR:L0/VAL:[2,1]/LNK:2\n";
        let chart = parse("sg", "04_C", mkv);
        assert_eq!(chart.initial_bpm, 150.0);
        assert_eq!(chart.lane_names.len(), 1);
        assert_eq!(chart.notes.len(), 2);
        assert_eq!(chart.tap_count(), 1);
        assert_eq!(chart.hold_count(), 1);
        assert!((chart.notes[0].time_sec - 0.12).abs() < 1e-9);
        assert!((chart.notes[1].time_sec - 0.52).abs() < 1e-9);
        assert!((chart.notes[1].end_time_sec - 0.92).abs() < 1e-9);
        assert!(!chart.raw_preview_text.starts_with('\u{FEFF}'));
    }

    #[test]
    fn ignores_non_finite_values() {
        let mkv = "\
#MKV::10000
#TPO::VAL:NaN
#LNE::UID:L0/LID:UP
#ARB::BPM:inf/LEN:[NaN,1]
#ARB::BPM:140/LEN:[4,inf]
#NOT::PTR:L0/VAL:[0,1]/LNK:0
#NOT::PTR:L0/VAL:[inf,1]/LNK:0
#NOT::PTR:L0/VAL:[1,1e-320]/LNK:0
";
        let chart = parse("sg", "04_C", mkv);
        assert_eq!(chart.initial_bpm, 140.0);
        assert!(chart.duration_sec.is_finite());
        assert_eq!(chart.notes.len(), 1);
        assert!(chart.notes[0].time_sec.is_finite());
        assert!(chart.notes[0].measure_beat.is_finite());
    }
}
