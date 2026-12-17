use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::mikazuki_parser;
use crate::models::{ChartSlot, ParsedChart, SongEntry};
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
    let raw = input.unwrap_or("").trim();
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
        } else if name.eq_ignore_ascii_case("Sixtar Gate STARGAZER_Data") {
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
    let mut set = HashSet::new();
    for line in text.lines() {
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
    Some(set)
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
            let manifest_path = PathBuf::from(format!("{file_str}.manifest"));

            let mut charts: Vec<ChartSlot> = Vec::new();
            let mut has_audio = false;

            if manifest_path.is_file() {
                if let Ok(manifest_text) = fs::read_to_string(&manifest_path) {
                    if manifest_text.contains("AssetBundleManifest:") {
                        return None;
                    }
                    for line in manifest_text.lines() {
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
                            {
                                has_audio = true;
                            }
                        }
                    }
                }
            } else if let Ok(bundle) = UnityBundle::open_assets_only(file) {
                // `.manifest`가 없는 환경에서는 번들 내부 TextAsset / AudioClip 직접 검사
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

            if charts.is_empty() {
                return None;
            }
            charts.sort_by(|a, b| difficulty_rank(&a.name).cmp(&difficulty_rank(&b.name)));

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
            })
        })
        .collect();

    songs.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
    Ok((songs, bundle_count))
}

fn read_text_asset(bundle_path: &Path, asset_name: &str) -> Result<String, String> {
    let bundle = UnityBundle::open_assets_only(bundle_path)?;
    let entry = bundle
        .main_assets_entry()
        .ok_or_else(|| "번들에서 SerializedFile을 찾을 수 없습니다.".to_string())?;
    let bytes = bundle
        .entry_bytes(entry)
        .ok_or_else(|| "번들 엔트리 바이트 범위 오류".to_string())?;
    let sf = SerializedFile::parse(bytes)?;

    for obj in sf.objects_of_class(CLASS_TEXT_ASSET) {
        let Some(name) = sf.read_object_name(obj) else {
            continue;
        };
        if name.eq_ignore_ascii_case(asset_name) {
            let val = sf.read_object(obj)?;
            let raw = val
                .get("m_Script")
                .and_then(AssetValue::as_text_bytes)
                .ok_or_else(|| format!("TextAsset '{asset_name}'에 m_Script가 없습니다."))?;
            return Ok(String::from_utf8_lossy(raw).to_string());
        }
    }
    Err(format!(
        "STARGAZER 차트 '{asset_name}'를 찾을 수 없습니다."
    ))
}

pub fn load_chart(song: &SongEntry, slot: &ChartSlot) -> Result<ParsedChart, String> {
    let text = read_text_asset(Path::new(&slot.bundle_path), &slot.name)?;
    Ok(mikazuki_parser::parse(&song.id, &slot.name, &text))
}
