//! 게임의 곡 표(`StreamingAssets/Tables/tracks` 번들의 TextAsset `Tracks`, 탭 표)에서 화면에 나오는 제목·작곡가·난이도를 읽는다.

use std::collections::HashMap;
use std::path::Path;

use crate::jackets::{some_text, AssetFile, JacketRef, ListRow, SongInfo};
use crate::models::SongEntry;

/// 곡 목록에 보일 제목과 자켓을 채운다.
pub fn apply(songs: &mut [SongEntry], streaming_assets_dir: &Path) {
    let titles = load(&streaming_assets_dir.join("Tables").join("tracks"));
    for song in songs {
        let jacket = song
            .cover_bundle_path
            .as_ref()
            .zip(song.cover_asset_name.as_ref())
            .map(|(file, asset)| JacketRef::new(file, asset));
        let found = titles.get(&song.id.to_lowercase()).cloned();
        song.row = ListRow::song(&song.id, &song.title, song.charts.len(), found, jacket);
    }
}

fn load(path: &Path) -> HashMap<String, SongInfo> {
    match AssetFile::open(path).and_then(|mut file| file.read_text("Tracks")) {
        Ok(Some(bytes)) => parse(&String::from_utf8_lossy(&bytes)),
        Ok(None) => HashMap::new(),
        Err(e) => {
            eprintln!("[stargazer] 곡 표를 읽지 못했습니다: {e}"); // 제목 없이 곡 ID로 보여 준다.
            HashMap::new()
        }
    }
}

/// 첫 줄의 열 이름으로 칸을 찾는다. `/#`로 시작하는 줄은 만든 사람이 적은 설명이다.
fn parse(tsv: &str) -> HashMap<String, SongInfo> {
    let mut titles = HashMap::new();
    let mut lines = tsv.trim_start_matches('\u{FEFF}').lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    for line in lines.filter(|line| !line.starts_with("/#")) {
        let cells: Vec<&str> = line.split('\t').collect();
        let cell = |name: &str| some_text(cells.get(head.iter().position(|h| *h == name)?)?);
        let (Some(id), Some(title)) = (cell("ID"), cell("DisplayName")) else {
            continue;
        };
        let levels: Vec<String> = ["LevelCosmic", "LevelStellar", "LevelVoid"]
            .into_iter()
            .filter_map(cell)
            .collect();
        titles.entry(id.to_lowercase()).or_insert(SongInfo {
            title,
            artist: cell("Composer"),
            level: some_text(&levels.join(" / ")),
        });
    }
    titles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_found_by_name() {
        let tsv = "\u{FEFF}ID\tComposer\tDisplayName\tLevelCosmic\tLevelStellar\tLevelVoid\r\n\
                   /#설명\tx\ty\t\t\t\r\n\
                   SongA\t작곡가\t제목\t4\t\t10\r\n\
                   SongB\t\t\t1\t2\t3\r\n\
                   SongC\t\t짧은 줄\r\n";
        let titles = parse(tsv);
        assert_eq!(titles.len(), 2);
        let expected = SongInfo {
            title: "제목".into(),
            artist: Some("작곡가".into()),
            level: Some("4 / 10".into()),
        };
        assert_eq!(titles["songa"], expected);
        assert_eq!(titles["songc"].level, None);
        assert!(parse("").is_empty());
    }

    #[test]
    fn real_songs_have_titles_and_jackets() {
        let root = crate::bundle_scanner::get_default_game_root();
        let root = Path::new(&root);
        if !root.is_dir() {
            return;
        }
        let (songs, _) = crate::bundle_scanner::scan_songs(root).unwrap();
        crate::jackets::check_rows(songs.iter().map(|s| &s.row));
        assert!(songs.iter().filter(|s| s.row.title != s.id).count() * 10 > songs.len() * 9);
    }
}
