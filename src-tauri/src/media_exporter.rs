use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use rayon::prelude::*;

use crate::bms_exporter;
use crate::bundle_scanner;
use crate::models::{ExtractBatchResult, ExtractOptions, SongEntry, SongExportResult};
use crate::unity_bundle::{
    AssetValue, SerializedFile, UnityBundle, CLASS_AUDIO_CLIP, CLASS_TEXTURE2D,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_TEXTURE_DIM: usize = 16_384;
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn sibling_temp_path(target: &Path, ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut os = OsString::from(target.as_os_str());
    os.push(format!(".{}.{}.tmp.{}", std::process::id(), seq, ext));
    PathBuf::from(os)
}

/// 동일 디렉터리 임시 파일에 먼저 기록한 뒤 원자적으로 교체한다.
/// 실패 시 `TempFileGuard`가 임시 파일을 정리해 반쯤 쓰인 파일이 남지 않는다.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or("dat");
    let temp = TempFileGuard(sibling_temp_path(path, ext));
    fs::write(&temp.0, bytes)?;
    fs::rename(&temp.0, path)?;
    Ok(())
}

type CachedBundle = Option<(PathBuf, Arc<UnityBundle>)>;

/// 공용 대용량 자켓 번들(`Common/jackets`, ~180MB) 재사용 캐시
static JACKETS_BUNDLE_CACHE: OnceLock<Mutex<CachedBundle>> = OnceLock::new();

fn open_cached_bundle(path: &Path) -> Result<Arc<UnityBundle>, String> {
    let cache = JACKETS_BUNDLE_CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((ref cached_path, ref arc)) = *guard {
        if cached_path == path {
            return Ok(Arc::clone(arc));
        }
    }
    // 캐시 미스 시 락을 유지해 180MB 자켓 번들이 동시에 두 번 로드되는 것을 막는다.
    let loaded = Arc::new(UnityBundle::open(path)?);
    *guard = Some((path.to_path_buf(), Arc::clone(&loaded)));
    Ok(loaded)
}

fn unique_temp_path(ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "stargazer_bms_rs_{}_{}_{}.{}",
        std::process::id(),
        ts,
        seq,
        ext
    ))
}

/// FFmpeg 탐색
pub fn find_ffmpeg() -> Option<PathBuf> {
    let c_default = PathBuf::from(r"C:\ffmpeg\bin\ffmpeg.exe");
    if c_default.is_file() {
        return Some(c_default);
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join("ffmpeg.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        for sub in [
            r"MuseDashBmsViewer\ffmpeg\ffmpeg.exe",
            r"MuseDashBgmTool\ffmpeg\ffmpeg.exe",
            r"YouTubeTool\ffmpeg\ffmpeg.exe",
        ] {
            let cand = base.join(sub);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Texture2D(Unity) → 상하 반전 RGBA → PNG 바이트
pub fn extract_cover_png(bundle_path: &Path, preferred_asset: Option<&str>) -> Option<Vec<u8>> {
    let bundle = open_cached_bundle(bundle_path).ok()?;
    let entry = bundle.main_assets_entry()?;
    let bytes = bundle.entry_bytes(entry)?;
    let sf = SerializedFile::parse(bytes).ok()?;

    let pref_lower = preferred_asset.unwrap_or("").trim().to_ascii_lowercase();
    let mut chosen_obj = None;

    for obj in sf.objects_of_class(CLASS_TEXTURE2D) {
        let Some(name) = sf.read_object_name(obj) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !pref_lower.is_empty() && lower == pref_lower {
            chosen_obj = Some(obj);
            break;
        }
        if chosen_obj.is_none()
            && (lower.contains("jacket")
                || lower.contains("cover")
                || (!pref_lower.is_empty() && lower.contains(&pref_lower)))
        {
            chosen_obj = Some(obj);
        }
    }

    let obj = chosen_obj?;
    let tex = sf.read_object(obj).ok()?;
    let width = usize::try_from(tex.get("m_Width").and_then(AssetValue::as_i64)?).ok()?;
    let height = usize::try_from(tex.get("m_Height").and_then(AssetValue::as_i64)?).ok()?;
    let width_u32 = u32::try_from(width).ok()?;
    let height_u32 = u32::try_from(height).ok()?;
    if width == 0 || height == 0 || width > MAX_TEXTURE_DIM || height > MAX_TEXTURE_DIM {
        return None;
    }
    let fmt = i32::try_from(tex.get("m_TextureFormat").and_then(AssetValue::as_i64)?).ok()?;

    let inline_bytes = tex
        .get("image data")
        .and_then(AssetValue::as_bytes)
        .filter(|b| !b.is_empty());

    let img_bytes: &[u8] = if let Some(b) = inline_bytes {
        b
    } else {
        let sd = tex.get("m_StreamData")?;
        let offset = sd.get("offset").and_then(AssetValue::as_u64).unwrap_or(0);
        let size = sd.get("size").and_then(AssetValue::as_u64).unwrap_or(0);
        let path = sd.get("path").and_then(AssetValue::as_str).unwrap_or("");
        if size == 0 {
            return None;
        }
        bundle.find_resource_bytes(path, offset, size)?
    };

    let mut rgba = decode_unity_texture(img_bytes, width, height, fmt)?;
    encode_flipped_png_in_place(&mut rgba, width_u32, height_u32)
}

pub fn cover_to_data_url(png_bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    format!("data:image/png;base64,{b64}")
}

fn u32_bgra_to_rgba(pixels: &[u32]) -> Option<Vec<u8>> {
    let out_len = pixels.len().checked_mul(4)?;
    let mut out = Vec::new();
    out.try_reserve_exact(out_len).ok()?;
    for &p in pixels {
        let b = (p & 0xFF) as u8;
        let g = ((p >> 8) & 0xFF) as u8;
        let r = ((p >> 16) & 0xFF) as u8;
        let a = ((p >> 24) & 0xFF) as u8;
        out.extend_from_slice(&[r, g, b, a]);
    }
    Some(out)
}

fn decode_block_texture<E>(
    data: &[u8],
    w: usize,
    h: usize,
    bytes_per_block: usize,
    decoder: impl FnOnce(&[u8], usize, usize, &mut [u32]) -> Result<(), E>,
) -> Option<Vec<u8>> {
    // 거대한 손상 치수로 할당을 시도하기 전에 최소 압축 블록 바이트 수를 검증한다.
    let min_bytes = w
        .div_ceil(4)
        .checked_mul(h.div_ceil(4))?
        .checked_mul(bytes_per_block)?;
    if data.len() < min_bytes {
        return None;
    }
    let count = w.checked_mul(h)?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(count).ok()?;
    buf.resize(count, 0u32);
    decoder(data, w, h, &mut buf).ok()?;
    u32_bgra_to_rgba(&buf)
}

fn decode_unity_texture(data: &[u8], w: usize, h: usize, fmt: i32) -> Option<Vec<u8>> {
    let count = w.checked_mul(h)?;
    match fmt {
        // RGB24
        3 => {
            let need = count.checked_mul(3)?;
            if data.len() < need {
                return None;
            }
            let out_len = count.checked_mul(4)?;
            let mut out = Vec::new();
            out.try_reserve_exact(out_len).ok()?;
            for chunk in data[..need].as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            Some(out)
        }
        // RGBA32
        4 => {
            let need = count.checked_mul(4)?;
            if data.len() < need {
                return None;
            }
            Some(data[..need].to_vec())
        }
        // ARGB32
        5 => {
            let need = count.checked_mul(4)?;
            if data.len() < need {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(need).ok()?;
            for c in data[..need].as_chunks::<4>().0 {
                out.extend_from_slice(&[c[1], c[2], c[3], c[0]]);
            }
            Some(out)
        }
        // BGRA32
        14 => {
            let need = count.checked_mul(4)?;
            if data.len() < need {
                return None;
            }
            let mut out = Vec::new();
            out.try_reserve_exact(need).ok()?;
            for c in data[..need].as_chunks::<4>().0 {
                out.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
            }
            Some(out)
        }
        // DXT1 (BC1)
        10 => decode_block_texture(data, w, h, 8, texture2ddecoder::decode_bc1),
        // DXT5 (BC3)
        12 => decode_block_texture(data, w, h, 16, texture2ddecoder::decode_bc3),
        // BC7
        25 => decode_block_texture(data, w, h, 16, texture2ddecoder::decode_bc7),
        // ETC_RGB4
        34 => decode_block_texture(data, w, h, 8, texture2ddecoder::decode_etc1),
        // ETC2_RGB
        45 => decode_block_texture(data, w, h, 8, texture2ddecoder::decode_etc2_rgb),
        // ETC2_RGBA8
        47 => decode_block_texture(data, w, h, 16, texture2ddecoder::decode_etc2_rgba8),
        _ => None,
    }
}

fn encode_flipped_png_in_place(rgba: &mut [u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let row_bytes = (width as usize).checked_mul(4)?;
    let h = height as usize;
    let total_bytes = row_bytes.checked_mul(h)?;
    if rgba.len() < total_bytes {
        return None;
    }
    let slice = &mut rgba[..total_bytes];
    for y in 0..(h / 2) {
        let top_start = y * row_bytes;
        let bot_start = (h - 1 - y) * row_bytes;
        let (top, bottom) = slice.split_at_mut(bot_start);
        top[top_start..top_start + row_bytes].swap_with_slice(&mut bottom[..row_bytes]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(Cursor::new(&mut out), width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(slice).ok()?;
    }
    Some(out)
}

#[cfg(test)]
fn encode_flipped_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let row_bytes = (width as usize).checked_mul(4)?;
    let total_bytes = row_bytes.checked_mul(height as usize)?;
    if rgba.len() < total_bytes {
        return None;
    }
    let mut buf = rgba[..total_bytes].to_vec();
    encode_flipped_png_in_place(&mut buf, width, height)
}

/// 이미 열린 번들에서 AudioClip FSB5 원시 데이터 추출 (`m_Resource` 우선 + 인라인 `m_AudioData` 폴백)
fn extract_audio_fsb_from_bundle(bundle: &UnityBundle, preferred_asset: Option<&str>) -> Option<Vec<u8>> {
    let entry = bundle.main_assets_entry()?;
    let bytes = bundle.entry_bytes(entry)?;
    let sf = SerializedFile::parse(bytes).ok()?;

    let pref_lower = preferred_asset.unwrap_or("").trim().to_ascii_lowercase();
    let mut fallback: Option<AssetValue> = None;
    let mut chosen: Option<AssetValue> = None;

    for obj in sf.objects_of_class(CLASS_AUDIO_CLIP) {
        let Ok(val) = sf.read_object(obj) else {
            continue;
        };
        let name = val
            .get("m_Name")
            .and_then(AssetValue::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !pref_lower.is_empty() && name == pref_lower {
            chosen = Some(val);
            break;
        }
        if fallback.is_none() {
            fallback = Some(val);
        }
    }

    let clip = chosen.or(fallback)?;
    if let Some(res) = clip.get("m_Resource") {
        let source = res.get("m_Source").and_then(AssetValue::as_str).unwrap_or("");
        let offset = res.get("m_Offset").and_then(AssetValue::as_u64).unwrap_or(0);
        let size = res.get("m_Size").and_then(AssetValue::as_u64).unwrap_or(0);
        if size > 0 {
            if let Some(slice) = bundle.find_resource_bytes(source, offset, size) {
                return Some(slice.to_vec());
            }
        }
    }

    if let Some(audio_data) = clip.get("m_AudioData") {
        if let Some(b) = audio_data.as_bytes() {
            if !b.is_empty() {
                return Some(b.to_vec());
            }
        }
        if let Some(b) = audio_data.get("Array").and_then(AssetValue::as_bytes) {
            if !b.is_empty() {
                return Some(b.to_vec());
            }
        }
    }

    None
}

/// 번들에서 AudioClip FSB5 원시 데이터 추출 (`m_Resource` 우선 + 인라인 `m_AudioData` 폴백)
#[cfg(test)]
pub fn extract_audio_fsb(bundle_path: &Path, preferred_asset: Option<&str>) -> Option<Vec<u8>> {
    let bundle = UnityBundle::open(bundle_path).ok()?;
    extract_audio_fsb_from_bundle(&bundle, preferred_asset)
}

fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    label: &str,
) -> Result<(std::process::ExitStatus, String), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{label} 실행 실패: {e}"))?;

    // 파이프 버퍼 가득 참으로 인한 데드락을 막기 위해 stderr를 별도 스레드에서 끝까지 읽는다.
    let stderr_handle = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.by_ref().take(64 * 1024).read_to_end(&mut buf);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            buf
        })
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_handle.map(|h| h.join());
                    return Err(format!(
                        "{label} 타임아웃 ({}초 초과로 중단)",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_handle.map(|h| h.join());
                return Err(format!("{label} 대기 실패: {e}"));
            }
        }
    };

    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
    Ok((status, stderr))
}

fn convert_fsb_with_ffmpeg(
    ffmpeg: &Path,
    fsb_path: &Path,
    output_path: &Path,
    format: &str,
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(fsb_path)
        .arg("-vn");

    match format {
        "mp3" => {
            cmd.args(["-c:a", "libmp3lame", "-b:a", "320k"]);
        }
        "wav" => {
            cmd.args(["-c:a", "pcm_s16le"]);
        }
        "flac" => {
            cmd.args(["-c:a", "flac"]);
        }
        _ => {
            cmd.args(["-c:a", "libvorbis", "-q:a", "8"]);
        }
    }
    cmd.arg(output_path);

    let (status, stderr) = run_command_with_timeout(&mut cmd, FFMPEG_TIMEOUT, "FFmpeg")?;
    if !status.success() {
        return Err(format!("FFmpeg 변환 실패 ({format}): {stderr}"));
    }
    Ok(())
}

fn embed_audio_tags(path: &Path, song: &SongEntry, cover_png: Option<&[u8]>) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "wav" {
        return Ok(());
    }

    let mut tagged = Probe::open(path)
        .map_err(|e| format!("태그 열기 실패: {e}"))?
        .read()
        .map_err(|e| format!("태그 읽기 실패: {e}"))?;

    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    if let Some(tag) = tagged.primary_tag_mut() {
        tag.set_title(song.title.clone());
        tag.set_album("Sixtar Gate: STARGAZER".to_string());
        if let Some(png_bytes) = cover_png {
            let pic = Picture::new_unchecked(
                PictureType::CoverFront,
                Some(MimeType::Png),
                None,
                png_bytes.to_vec(),
            );
            tag.push_picture(pic);
        }
    }

    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("태그 저장 실패: {e}"))?;
    Ok(())
}

/// 파일·폴더 이름을 Windows/macOS/Linux 모두에서 안전하게 만든다.
/// - 금지 문자(`<>:"/\|?*`)와 제어 문자 → `_`
/// - 120자 제한 후 끝의 공백·마침표 제거, 비면 기본 이름
/// - 예약 장치 이름(CON, PRN, AUX, NUL, COM1-9, LPT1-9; 대소문자·확장자 무관)은 이름 뒤에 `_`
pub fn sanitize_file_name(name: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let mut s: String = name
        .chars()
        .map(|c| {
            if invalid.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if s.chars().count() > 120 {
        s = s.chars().take(120).collect();
    }
    s = s
        .trim()
        .trim_end_matches(['.', ' '])
        .to_string();
    if s.is_empty() {
        s = "untitled".to_string();
    }
    if is_reserved_device_name(&s) {
        let stem_end = s.find('.').unwrap_or(s.len());
        s.insert(stem_end, '_');
    }
    s
}

/// Windows 예약 장치 이름인지 (`con`, `Com7.bms`, `LPT9.txt` 등)
fn is_reserved_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    match (stem.get(..3), stem.get(3..)) {
        (Some("COM" | "LPT"), Some(n)) => {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        }
        _ => false,
    }
}

fn normalize_audio_formats(formats: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for fmt in formats {
        let f = fmt.trim().to_ascii_lowercase();
        if matches!(f.as_str(), "ogg" | "mp3" | "wav" | "flac") && seen.insert(f.clone()) {
            out.push(f);
        }
    }
    out
}

fn write_audio_formats(
    fsb_bytes: &[u8],
    ffmpeg: &Path,
    out_base: &Path,
    formats: &[String],
    tag_song: Option<&SongEntry>,
    cover_png: Option<&[u8]>,
) -> Result<(Vec<String>, Vec<String>), String> {
    if formats.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let temp_fsb = TempFileGuard(unique_temp_path("fsb"));
    fs::write(&temp_fsb.0, fsb_bytes).map_err(|e| format!("임시 FSB 저장 실패: {e}"))?;

    let mut written = Vec::new();
    let mut tag_warnings = Vec::new();
    for f in formats {
        let mut os = OsString::from(out_base.as_os_str());
        os.push(".");
        os.push(f);
        let out_path = PathBuf::from(os);
        let temp_out = TempFileGuard(sibling_temp_path(&out_path, f));
        convert_fsb_with_ffmpeg(ffmpeg, &temp_fsb.0, &temp_out.0, f)?;
        if let Some(song) = tag_song {
            if let Err(e) = embed_audio_tags(&temp_out.0, song, cover_png) {
                tag_warnings.push(format!("음원 태그 임베딩 실패 ({f}): {e}"));
            }
        }
        if !fs::metadata(&temp_out.0).is_ok_and(|m| m.len() > 0) {
            return Err(format!("변환된 음원 파일이 비어 있거나 손상되었습니다 ({f})."));
        }
        fs::rename(&temp_out.0, &out_path).map_err(|e| format!("음원 파일 교체 실패 ({f}): {e}"))?;
        written.push(out_path.to_string_lossy().to_string());
    }
    Ok((written, tag_warnings))
}

fn has_taggable_audio_format(formats: &[String]) -> bool {
    formats.iter().any(|f| {
        matches!(
            f.trim().to_ascii_lowercase().as_str(),
            "ogg" | "mp3" | "flac"
        )
    })
}

fn export_single_song(
    song: &SongEntry,
    out_root: &Path,
    options: &ExtractOptions,
    valid_formats: &[String],
    ffmpeg: Option<&Path>,
    flat_base: Option<String>,
) -> SongExportResult {
    let mut exported_files = Vec::new();
    let mut warnings = Vec::new();
    let mut bms_count = 0usize;

    let (dir, prefix, music_base, cover_name, info_name) = if options.flat_layout {
        let base = flat_base.unwrap_or_else(|| sanitize_file_name(&song.id));
        (
            out_root.to_path_buf(),
            format!("{base}_"),
            base.clone(),
            format!("{base}_cover.png"),
            format!("{base}_info.json"),
        )
    } else {
        let folder_name = flat_base.unwrap_or_else(|| sanitize_file_name(&song.id));
        (
            out_root.join(folder_name),
            String::new(),
            "music".to_string(),
            "cover.png".to_string(),
            "info.json".to_string(),
        )
    };

    let created_dir = !options.flat_layout && !dir.exists();
    if let Err(e) = fs::create_dir_all(&dir) {
        return SongExportResult {
            id: song.id.clone(),
            title: song.title.clone(),
            output_dir: dir.to_string_lossy().to_string(),
            exported_files,
            bms_count: 0,
            warnings,
            error: Some(format!("출력 폴더 생성 실패: {e}")),
        };
    }

    // 1. 커버 PNG (커버 저장 또는 태그 임베딩 가능한 음원이 실제 변환될 때만 로드)
    let need_cover_for_tags = options.embed_tags
        && ffmpeg.is_some()
        && song.audio_bundle_path.is_some()
        && has_taggable_audio_format(valid_formats);
    let mut cover_png: Option<Vec<u8>> = None;
    if options.include_cover || need_cover_for_tags {
        if let Some(cb) = song.cover_bundle_path.as_deref() {
            cover_png = extract_cover_png(Path::new(cb), song.cover_asset_name.as_deref());
        }
        if options.include_cover {
            if let Some(ref png_bytes) = cover_png {
                let p = dir.join(&cover_name);
                match write_atomic(&p, png_bytes) {
                    Ok(()) => exported_files.push(p.to_string_lossy().to_string()),
                    Err(e) => warnings.push(format!("커버 PNG 저장 실패: {e}")),
                }
            } else {
                warnings.push("커버 이미지를 찾지 못했습니다.".into());
            }
        }
    }

    // 음원과 차트가 같은 트랙 번들에 들어 있으면 1회만 열고 재사용한다.
    let need_audio = !valid_formats.is_empty();
    let need_charts = options.include_bms || options.include_info;
    let opened_audio_bundle = if need_audio {
        song.audio_bundle_path
            .as_deref()
            .and_then(|ab| UnityBundle::open(Path::new(ab)).ok().map(|b| (ab, b)))
    } else {
        None
    };

    // 2. 음원 (AudioClip FSB5 → FFmpeg)
    if need_audio {
        if let Some((_, ref bundle)) = opened_audio_bundle {
            if let Some(fsb) = extract_audio_fsb_from_bundle(bundle, song.audio_asset_name.as_deref()) {
                if let Some(ff) = ffmpeg {
                    match write_audio_formats(
                        &fsb,
                        ff,
                        &dir.join(&music_base),
                        valid_formats,
                        if options.embed_tags { Some(song) } else { None },
                        cover_png.as_deref(),
                    ) {
                        Ok((files, tag_warnings)) => {
                            exported_files.extend(files);
                            warnings.extend(tag_warnings);
                        }
                        Err(e) => warnings.push(e),
                    }
                } else {
                    warnings.push("FFmpeg를 찾지 못해 음원 변환을 건너뛰었습니다.".into());
                }
            } else {
                warnings.push("AudioClip FSB5 데이터를 추출하지 못했습니다.".into());
            }
        } else if song.audio_bundle_path.is_some() {
            warnings.push("AudioClip 번들을 열지 못했습니다.".into());
        } else {
            warnings.push("매칭되는 AudioClip 번들이 없습니다.".into());
        }
    }

    // 3. 전 난이도 BMS
    let mut chart_meta = Vec::new();
    if need_charts && !song.charts.is_empty() {
        let mut chart_results: Vec<Option<Result<crate::models::ParsedChart, String>>> =
            (0..song.charts.len()).map(|_| None).collect();
        let mut remaining_indices = Vec::new();
        let mut remaining_slots = Vec::new();

        if let Some((audio_bp, ref bundle)) = opened_audio_bundle {
            let matching: Vec<(usize, &crate::models::ChartSlot)> = song
                .charts
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.bundle_path == audio_bp)
                .collect();
            if !matching.is_empty() {
                for (idx, res) in bundle_scanner::read_charts_from_bundle(bundle, song, &matching) {
                    chart_results[idx] = Some(res);
                }
            }
            for (idx, slot) in song.charts.iter().enumerate() {
                if chart_results[idx].is_none() {
                    remaining_indices.push(idx);
                    remaining_slots.push(slot.clone());
                }
            }
        } else {
            for (idx, slot) in song.charts.iter().enumerate() {
                remaining_indices.push(idx);
                remaining_slots.push(slot.clone());
            }
        }

        if !remaining_slots.is_empty() {
            for (orig_idx, res) in remaining_indices
                .into_iter()
                .zip(bundle_scanner::load_charts(song, &remaining_slots))
            {
                chart_results[orig_idx] = Some(res);
            }
        }

        let mut used = HashSet::new();
        for (slot, res_opt) in song.charts.iter().zip(chart_results) {
            let res = res_opt
                .unwrap_or_else(|| Err("차트 로드 결과가 누락되었습니다.".to_string()));
            match res {
                Ok(chart) => {
                    let bms_out = bms_exporter::to_bms(&chart, Some(&song.title));
                    warnings.extend(
                        bms_out
                            .warnings
                            .iter()
                            .map(|w| format!("차트 '{}': {w}", slot.name)),
                    );
                    if options.include_bms {
                        let base = sanitize_file_name(&slot.name);
                        let mut candidate = format!("{prefix}{base}.bms");
                        let mut dup = 2;
                        while !used.insert(candidate.to_ascii_lowercase()) {
                            candidate = format!("{prefix}{base}_{dup}.bms");
                            dup += 1;
                        }
                        let p = dir.join(&candidate);
                        match write_atomic(&p, bms_out.text.as_bytes()) {
                            Ok(()) => {
                                exported_files.push(p.to_string_lossy().to_string());
                                bms_count += 1;
                            }
                            Err(e) => {
                                warnings.push(format!("차트 '{}' BMS 저장 실패: {e}", slot.name));
                            }
                        }
                    }
                    chart_meta.push(serde_json::json!({
                        "name": slot.name,
                        "difficultyLabel": slot.difficulty_label,
                        "initialBpm": chart.initial_bpm,
                        "durationSec": chart.duration_sec,
                        "laneCount": chart.lane_names.len(),
                        "noteCount": chart.notes.len(),
                        "tapCount": chart.tap_count(),
                        "holdCount": chart.hold_count(),
                        "maxMeasure": bms_out.max_measure,
                    }));
                }
                Err(e) => warnings.push(format!("차트 '{}' 로드 실패: {e}", slot.name)),
            }
        }
    }

    let info_only = !options.include_bms && !options.include_cover && valid_formats.is_empty();

    // 4. info.json (다른 산출물이 있거나 info.json 단독 추출일 때만 기록. 음원·채보가 모두 실패했는데 이 파일 때문에 성공으로 보이면 안 된다)
    if options.include_info && (!exported_files.is_empty() || info_only) {
        let info_obj = serde_json::json!({
            "id": song.id,
            "title": song.title,
            "hasCover": song.has_cover,
            "hasAudio": song.has_audio,
            "charts": chart_meta,
        });
        match serde_json::to_string_pretty(&info_obj) {
            Ok(json) => {
                let p = dir.join(&info_name);
                match write_atomic(&p, json.as_bytes()) {
                    Ok(()) => exported_files.push(p.to_string_lossy().to_string()),
                    Err(e) => warnings.push(format!("info.json 저장 실패: {e}")),
                }
            }
            Err(e) => warnings.push(format!("info.json 직렬화 실패: {e}")),
        }
    }

    if exported_files.is_empty() {
        if created_dir {
            let _ = fs::remove_dir(&dir);
        }
        return SongExportResult {
            id: song.id.clone(),
            title: song.title.clone(),
            output_dir: dir.to_string_lossy().to_string(),
            exported_files,
            bms_count: 0,
            warnings: warnings.clone(),
            error: Some(if warnings.is_empty() {
                "추출할 파일이 없습니다.".into()
            } else {
                warnings.join("; ")
            }),
        };
    }

    SongExportResult {
        id: song.id.clone(),
        title: song.title.clone(),
        output_dir: dir.to_string_lossy().to_string(),
        exported_files,
        bms_count,
        warnings,
        error: None,
    }
}

pub fn export_batch(
    songs: &[SongEntry],
    out_root: &Path,
    options: &ExtractOptions,
) -> ExtractBatchResult {
    let started = Instant::now();
    let ffmpeg = find_ffmpeg();
    let valid_formats = normalize_audio_formats(&options.formats);

    // 평탄/폴더 레이아웃 모두 곡 이름을 한 번의 추출 안에서 대소문자 무시로 중복 제거한다.
    let mut flat_names: Vec<Option<String>> = vec![None; songs.len()];
    let mut used = HashSet::new();
    for (i, s) in songs.iter().enumerate() {
        let base = sanitize_file_name(&s.id);
        let mut cand = base.clone();
        let mut n = 2;
        while !used.insert(cand.to_ascii_lowercase()) {
            cand = format!("{base} ({n})");
            n += 1;
        }
        flat_names[i] = Some(cand);
    }

    // 병렬 추출 전 공용 자켓 번들 1회 선로드 (실제 커버가 필요한 경우에만)
    let need_any_cover = options.include_cover
        || (options.embed_tags
            && ffmpeg.is_some()
            && has_taggable_audio_format(&valid_formats)
            && songs.iter().any(|s| s.audio_bundle_path.is_some()));
    if need_any_cover {
        if let Some(cb) = songs.iter().find_map(|s| s.cover_bundle_path.as_deref()) {
            let _ = open_cached_bundle(Path::new(cb));
        }
    }

    let results: Vec<SongExportResult> = songs
        .par_iter()
        .enumerate()
        .map(|(i, s)| {
            export_single_song(
                s,
                out_root,
                options,
                &valid_formats,
                ffmpeg.as_deref(),
                flat_names[i].clone(),
            )
        })
        .collect();

    let succeeded = results.iter().filter(|r| r.error.is_none()).count();
    let failed = results.len() - succeeded;

    ExtractBatchResult {
        total: results.len(),
        succeeded,
        failed,
        duration_ms: started.elapsed().as_millis(),
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_handles_reserved_device_names_case_insensitively() {
        for n in [
            "CON", "prn", "Aux", "nul", "CONIN$", "conout$", "COM1", "com5", "Com9", "LPT1",
            "lpt3", "LPT9",
        ] {
            let s = sanitize_file_name(n);
            assert_ne!(s.to_ascii_uppercase(), n.to_ascii_uppercase(), "{n}");
            assert!(!is_reserved_device_name(&s), "{n} -> {s}");
        }
        assert_eq!(sanitize_file_name("com7.bms"), "com7_.bms");
        assert_eq!(sanitize_file_name("COM10"), "COM10");
        assert_eq!(sanitize_file_name("CONSOLE"), "CONSOLE");
        assert_eq!(sanitize_file_name("a:b?c*"), "a_b_c_");
        assert_eq!(sanitize_file_name("  trailing. . "), "trailing");
        assert_eq!(sanitize_file_name("..."), "untitled");
        assert_eq!(sanitize_file_name(&"가".repeat(200)).chars().count(), 120);
    }

    #[test]
    fn texture_decode_and_png_reject_overflow_and_short_data() {
        assert!(decode_unity_texture(&[0u8; 4], usize::MAX, 2, 4).is_none());
        assert!(decode_unity_texture(&[0u8; 4], 4096, 4096, 10).is_none());
        assert!(decode_unity_texture(&[0u8; 4], 4096, 4096, 25).is_none());
        assert!(encode_flipped_png(&[0u8; 4], u32::MAX, 2).is_none());
        assert!(encode_flipped_png(&[0u8; 12], 2, 2).is_none());
    }

    #[test]
    fn encode_flipped_png_in_place_reverses_rows_and_checks_taggable_formats() {
        // 1x3 RGBA: top=R, mid=G, bot=B -> flipped: top=B, mid=G, bot=R
        let mut rgba = vec![
            255, 0, 0, 255,
            0, 255, 0, 255,
            0, 0, 255, 255,
        ];
        let png = encode_flipped_png_in_place(&mut rgba, 1, 3).expect("PNG 인코딩");
        assert!(!png.is_empty());
        assert_eq!(
            rgba,
            vec![
                0, 0, 255, 255,
                0, 255, 0, 255,
                255, 0, 0, 255,
            ]
        );
        assert!(has_taggable_audio_format(&["OGG".into()]));
        assert!(has_taggable_audio_format(&["mp3".into()]));
        assert!(has_taggable_audio_format(&["flac".into()]));
        assert!(!has_taggable_audio_format(&["wav".into()]));
        assert!(!has_taggable_audio_format(&[]));
        assert_eq!(
            normalize_audio_formats(&["OGG".into(), " ogg ".into(), "aac".into(), "FLAC".into()]),
            vec!["ogg", "flac"]
        );
    }

    #[test]
    fn write_atomic_creates_replaces_and_leaves_no_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "stargazer-atomic-{}-{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("sample.bms");
        write_atomic(&target, b"first").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"first");
        write_atomic(&target, b"second").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"second");
        // 대상이 디렉터리면 교체 실패 후 임시 파일이 남지 않아야 한다.
        let dir_target = dir.join("occupied_dir");
        fs::create_dir_all(&dir_target).unwrap();
        assert!(write_atomic(&dir_target, b"data").is_err());
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.contains(".tmp.")), "{names:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn run_command_with_timeout_handles_success_and_kills_hung_process() {
        use std::os::windows::process::CommandExt;
        let mut ok_cmd = Command::new("cmd");
        ok_cmd.creation_flags(0x08000000).args(["/C", "exit", "0"]);
        let (status, _) = run_command_with_timeout(&mut ok_cmd, Duration::from_secs(5), "cmd").unwrap();
        assert!(status.success());

        let mut slow_cmd = Command::new("ping");
        slow_cmd
            .creation_flags(0x08000000)
            .args(["-n", "6", "127.0.0.1"]);
        let err = run_command_with_timeout(&mut slow_cmd, Duration::from_millis(100), "ping")
            .unwrap_err();
        assert!(err.contains("타임아웃"), "{err}");
    }
}
