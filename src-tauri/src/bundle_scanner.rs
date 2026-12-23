use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::jackets::ListRow;
use crate::mikazuki_parser;
use crate::models::{ChartSlot, ParsedChart, SongEntry};
use crate::titles;
use crate::unity_bundle::{
    AssetValue, SerializedFile, UnityBundle, CLASS_AUDIO_CLIP, CLASS_TEXT_ASSET,
};

pub fn get_default_game_root() -> String {
    let candidates = [
        r"H:\steam\steamapps\common\Sixtar Gate STARGAZER",
        r"C:\Program Files (x86)\Steam\steamapps\common\Sixtar Gate STARGAZER",
        r"D:\SteamLibrary\steamapps\common\Sixtar Gate STARGAZER",
    ];
    for c in candidates {
        if Path::new(c).is_dir() {
            return c.to_string();
        }
    }
    candidates[0].to_string()
}

pub fn normalize_game_root(input: Option<&str>) -> String {
    let raw = input.unwrap_or("").trim().trim_matches('"').trim();
    if raw.is_empty() {
        return get_default_game_root();
    }
    let p = Path::new(raw);
    if p.join("Sixtar Gate STARGAZER_Data").is_dir() {
        return raw.to_string();
    }
    // 사용자가 Data / StreamingAssets / Tracks 하위 폴더를 직접 선택한 경우 상위 보정
    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
        if name.eq_ignore_ascii_case("Tracks") {
            if let Some(root) = p.parent().and_then(Path::parent).and_then(Path::parent) {
                if root.join("Sixtar Gate STARGAZER_Data").is_dir() {
                    return root.to_string_lossy().to_string();
                }
            }
        } else if name.eq_ignore_ascii_case("StreamingAssets") {
            if let Some(root) = p.parent().and_then(Path::parent) {
                if root.join("Sixtar Gate STARGAZER_Data").is_dir() {
                    return root.to_string_lossy().to_string();
                }
            }
        } else if name.eq_ignore_ascii_case("Sixtar Gate STARGAZER_Data") && p.is_dir() {
            if let Some(root) = p.parent() {
                return root.to_string_lossy().to_string();
            }
        }
    }
    raw.to_string()
}

fn format_difficulty_label(chart_name: &str) -> String {
    let upper = chart_name.to_ascii_uppercase();
    if let Some((lv, diff)) = upper.rsplit_once('_') {
        let lv_num = lv.trim_start_matches('0');
        let lv_str = if lv_num.is_empty() { "0" } else { lv_num };
        let diff_name = match diff {
            "C" => "COMET",
            "S" => "SOLAR",
            "V" => "NOVA",
            other => other,
        };
        return format!("{diff_name} Lv.{lv_str} ({chart_name})");
    }
    chart_name.to_string()
}

fn difficulty_rank(chart_name: &str) -> (u8, u32, String) {
    let upper = chart_name.to_ascii_uppercase();
    if let Some((lv, diff)) = upper.rsplit_once('_') {
        let rank = match diff {
            "C" => 0,
            "S" => 1,
            "V" => 2,
            _ => 3,
        };
        let lv_num = lv.parse::<u32>().unwrap_or(99);
        return (rank, lv_num, upper);
    }
    (9, 99, upper)
}

fn parse_jackets_manifest(manifest_path: &Path) -> Option<HashSet<String>> {
    let text = fs::read_to_string(manifest_path).ok()?;
    let body = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let mut set = HashSet::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(asset_path) = trimmed.strip_prefix("- Assets/") {
            let file_name = asset_path.rsplit(['/', '\\']).next().unwrap_or(asset_path);
            let stem = Path::new(file_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(file_name);
            if !stem.is_empty() {
                set.insert(stem.to_ascii_lowercase());
            }
        }
    }
    if set.is_empty() {
        None
    } else {
        Some(set)
    }
}

/// `Sixtar Gate STARGAZER_Data/StreamingAssets/Tracks/*` 번들을 `rayon`으로 병렬 스캔한다.
pub fn scan_songs(game_root: &Path) -> Result<(Vec<SongEntry>, usize), String> {
    let sa_dir = game_root
        .join("Sixtar Gate STARGAZER_Data")
        .join("StreamingAssets");
    let tracks_dir = sa_dir.join("Tracks");
    if !tracks_dir.is_dir() {
        return Err(format!(
            "StreamingAssets\\Tracks 폴더를 찾을 수 없습니다: {}",
            tracks_dir.display()
        ));
    }

    let jackets_bundle_path = sa_dir.join("Common").join("jackets");
    let cover_bundle: Option<String> = if jackets_bundle_path.is_file() {
        Some(jackets_bundle_path.to_string_lossy().to_string())
    } else {
        None
    };
    let jackets_set = parse_jackets_manifest(&sa_dir.join("Common").join("jackets.manifest"));

    let mut bundle_files: Vec<PathBuf> = Vec::new();
    let entries = fs::read_dir(&tracks_dir)
        .map_err(|e| format!("Tracks 폴더 읽기 실패: {e}"))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        // 확장자가 없는 파일만 트랙 번들 대상 (.manifest, .meta 등 제외)
        if p.extension().is_some() {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            // Unity AssetBundleManifest 자체(`Tracks`) 제외
            if name.eq_ignore_ascii_case("Tracks") {
                continue;
            }
        }
        bundle_files.push(p);
    }

    let bundle_count = bundle_files.len();
    if bundle_count == 0 {
        return Ok((Vec::new(), 0));
    }

    let mut songs: Vec<SongEntry> = bundle_files
        .par_iter()
        .filter_map(|file| {
            let song_id = file.file_name()?.to_str()?.to_string();
            let file_str = file.to_string_lossy().to_string();
            let mut manifest_os = OsString::from(file.as_os_str());
            manifest_os.push(".manifest");
            let manifest_path = PathBuf::from(manifest_os);

            let mut charts: Vec<ChartSlot> = Vec::new();
            let mut has_audio = false;

            if manifest_path.is_file() {
                if let Ok(manifest_text) = fs::read_to_string(&manifest_path) {
                    let body = manifest_text.strip_prefix('\u{FEFF}').unwrap_or(&manifest_text);
                    if body.contains("AssetBundleManifest:") {
                        return None;
                    }
                    for line in body.lines() {
                        let trimmed = line.trim();
                        if let Some(asset_path) = trimmed.strip_prefix("- Assets/") {
                            let lower = asset_path.to_ascii_lowercase();
                            if lower.ends_with(".txt") {
                                let file_name = asset_path.rsplit(['/', '\\']).next().unwrap_or(asset_path);
                                let chart_name = Path::new(file_name)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(file_name)
                                    .to_string();
                                charts.push(ChartSlot {
                                    difficulty_label: format_difficulty_label(&chart_name),
                                    name: chart_name,
                                    bundle_path: file_str.clone(),
                                });
                            } else if lower.ends_with(".ogg")
                                || lower.ends_with(".wav")
                                || lower.ends_with(".mp3")
                                || lower.ends_with(".flac")
                            {
                                has_audio = true;
                            }
                        }
                    }
                }
            }

            // `.manifest`가 없거나 읽기 실패/형식 변경으로 차트를 못 찾은 경우 번들 내부를 직접 스캔
            if charts.is_empty() {
                if let Ok(bundle) = UnityBundle::open_assets_only(file) {
                    if let Some(entry) = bundle.main_assets_entry() {
                        if let Some(bytes) = bundle.entry_bytes(entry) {
                            if let Ok(sf) = SerializedFile::parse(bytes) {
                                for obj in sf.objects_of_class(CLASS_TEXT_ASSET) {
                                    if let Some(name) = sf.read_object_name(obj) {
                                        charts.push(ChartSlot {
                                            difficulty_label: format_difficulty_label(&name),
                                            name,
                                            bundle_path: file_str.clone(),
                                        });
                                    }
                                }
                                has_audio = sf.objects_of_class(CLASS_AUDIO_CLIP).next().is_some();
                            }
                        }
                    }
                }
            }

            if charts.is_empty() {
                return None;
            }
            charts.sort_by_key(|a| difficulty_rank(&a.name));

            let has_cover = match (&cover_bundle, &jackets_set) {
                (Some(_), Some(set)) => set.contains(&song_id.to_ascii_lowercase()),
                (Some(_), None) => true,
                (None, _) => false,
            };

            Some(SongEntry {
                id: song_id.clone(),
                title: song_id.clone(),
                bundle_path: file_str.clone(),
                charts,
                cover_bundle_path: if has_cover { cover_bundle.clone() } else { None },
                cover_asset_name: if has_cover { Some(song_id) } else { None },
                audio_bundle_path: if has_audio { Some(file_str) } else { None },
                audio_asset_name: if has_audio {
                    Some("track".to_string())
                } else {
                    None
                },
                has_cover,
                has_audio,
                row: ListRow::default(),
            })
        })
        .collect();
    titles::apply(&mut songs, &sa_dir);

    songs.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok((songs, bundle_count))
}

/// 이미 열린 `UnityBundle`에서 여러 차트 슬롯을 단일 `SerializedFile` 파싱으로 읽는다.
pub fn read_charts_from_bundle(
    bundle: &UnityBundle,
    song: &SongEntry,
    slots: &[(usize, &ChartSlot)],
) -> Vec<(usize, Result<ParsedChart, String>)> {
    let fail_all = |msg: String| -> Vec<(usize, Result<ParsedChart, String>)> {
        slots.iter().map(|&(idx, _)| (idx, Err(msg.clone()))).collect()
    };

    let Some(entry) = bundle.main_assets_entry() else {
        return fail_all("번들에서 SerializedFile을 찾을 수 없습니다.".to_string());
    };
    let Some(bytes) = bundle.entry_bytes(entry) else {
        return fail_all("번들 엔트리 바이트 범위 오류".to_string());
    };
    let sf = match SerializedFile::parse(bytes) {
        Ok(sf) => sf,
        Err(e) => return fail_all(e),
    };

    let mut wanted: HashMap<String, Vec<(usize, &ChartSlot)>> = HashMap::new();
    for &(idx, slot) in slots {
        wanted
            .entry(slot.name.to_ascii_lowercase())
            .or_default()
            .push((idx, slot));
    }

    let mut results: Vec<(usize, Result<ParsedChart, String>)> = Vec::with_capacity(slots.len());
    for obj in sf.objects_of_class(CLASS_TEXT_ASSET) {
        let Some(name) = sf.read_object_name(obj) else {
            continue;
        };
        let Some(targets) = wanted.remove(&name.to_ascii_lowercase()) else {
            continue;
        };
        let parsed_text = sf.read_object(obj).and_then(|val| {
            let raw = val
                .get("m_Script")
                .and_then(AssetValue::as_text_bytes)
                .ok_or_else(|| format!("TextAsset '{name}'에 m_Script가 없습니다."))?;
            Ok(String::from_utf8_lossy(raw).to_string())
        });
        for (idx, slot) in targets {
            let res = parsed_text
                .as_deref()
                .map(|text| mikazuki_parser::parse(&song.id, &slot.name, text))
                .map_err(Clone::clone);
            results.push((idx, res));
        }
        if wanted.is_empty() {
            break;
        }
    }

    for targets in wanted.into_values() {
        for (idx, slot) in targets {
            results.push((
                idx,
                Err(format!(
                    "STARGAZER 차트 '{}'를 찾을 수 없습니다.",
                    slot.name
                )),
            ));
        }
    }
    results
}

/// 여러 차트를 번들 경로별로 묶어 각 번들을 1회만 열고 파싱한다.
pub fn load_charts(song: &SongEntry, slots: &[ChartSlot]) -> Vec<Result<ParsedChart, String>> {
    if slots.is_empty() {
        return Vec::new();
    }
    let mut groups: HashMap<&str, Vec<(usize, &ChartSlot)>> = HashMap::new();
    for (idx, slot) in slots.iter().enumerate() {
        groups
            .entry(slot.bundle_path.as_str())
            .or_default()
            .push((idx, slot));
    }

    let mut out: Vec<Option<Result<ParsedChart, String>>> = (0..slots.len()).map(|_| None).collect();
    for (bundle_path, group) in groups {
        match UnityBundle::open_assets_only(Path::new(bundle_path)) {
            Ok(bundle) => {
                for (idx, res) in read_charts_from_bundle(&bundle, song, &group) {
                    out[idx] = Some(res);
                }
            }
            Err(e) => {
                for (idx, _) in group {
                    out[idx] = Some(Err(e.clone()));
                }
            }
        }
    }

    out.into_iter()
        .map(|item| item.unwrap_or_else(|| Err("차트 로드 결과가 누락되었습니다.".to_string())))
        .collect()
}

#[cfg(test)]
pub fn load_chart(song: &SongEntry, slot: &ChartSlot) -> Result<ParsedChart, String> {
    load_charts(song, std::slice::from_ref(slot))
        .into_iter()
        .next()
        .unwrap_or_else(|| Err(format!("STARGAZER 차트 '{}'를 찾을 수 없습니다.", slot.name)))
}
