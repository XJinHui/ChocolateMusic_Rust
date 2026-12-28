//! 纯解析函数
//!
//! 全是「JSON → [`chocolate_core`] 模型」的纯函数，不碰网络，可单测。
//! 字段路径逐一对照 Dart 的 `Navidrome.dart`。
//!
//! # ⚠️ 两种「时间」单位不同
//!
//! | 字段 | 单位 | 处理 |
//! | --- | --- | --- |
//! | `song.duration` | **秒** | `× 1000` → 毫秒（模型统一毫秒） |
//! | `structuredLyrics.line[].start` | **毫秒** | `~/ 60000` 取分钟（Dart 原样） |
//!
//! 这是最容易静默错 1000 倍的地方。Dart 的 `getMusicDetails`（`/getSong.view`）
//! 还漏乘了 1000 —— 见 [`parse_music`] 的说明。

use serde_json::Value;

use chocolate_core::{Album, Music, Playlist, Singer};

use crate::SubsonicConfig;

/// 封面尺寸（与 Dart `getCover` 的默认值一致）
pub(crate) const COVER_SIZE: &str = "500";

/// JSON 里的 ID 可能是数字也可能是字符串，统一取成 `String`
pub(crate) fn id_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn str_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

fn int_of(v: Option<&Value>) -> i64 {
    match v {
        // ⚠️ 有的服务把时长序列化成小数（`245.0`），`as_i64()` 对它是 `None` ——
        // 直接 `unwrap_or(0)` 会让时长整列变成 00:00。退一步按 f64 取。
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        // 有的服务把计数当字符串给
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

/// 把可能为「数组 / 单对象 / null」的节点统一成元素列表
///
/// 部分 Subsonic 兼容服务在只有单个元素时把数组塌缩成对象；Dart 的
/// `getPlaylistDetails` 也专门处理了这种情况，这里统一兜住。
pub(crate) fn list_of(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(other @ Value::Object(_)) => vec![other],
        _ => Vec::new(),
    }
}

/// `song.duration` 是**秒**，换算成毫秒
fn duration_ms(v: Option<&Value>) -> i64 {
    int_of(v) * 1000
}

/// 有 `coverArt` 时的封面 URL，否则空串
///
/// 与 Dart 一致：只判 `coverArt != null`（空串也照建 URL）。
fn cover_of(v: &Value, cfg: &SubsonicConfig) -> String {
    let cover_art = v.get("coverArt");
    if cover_art.is_some_and(|c| !c.is_null()) {
        cfg.cover_url(&str_of(cover_art), COVER_SIZE)
    } else {
        String::new()
    }
}

/// 一个歌曲元素
///
/// 覆盖 `/getStarred2`、`/getPlaylist`、`/getAlbum`、`/getRandomSongs`、
/// `/search3`、`/getSong` 里 `song` 节点的字段。
///
/// ⚠️ `duration` 是**秒**，一律 `× 1000`。Dart 的 `getMusicDetails`
/// （`/getSong.view`，Navidrome.dart:720）在这里漏了 `* 1000`，与其余方法
/// 不一致 —— 那是原实现的 bug，这里统一按模型约定换算成毫秒。
pub(crate) fn parse_music(v: &Value, cfg: &SubsonicConfig) -> Music {
    Music {
        id: id_of(v.get("id")),
        name: str_of(v.get("title")),
        singer: str_of(v.get("artist")),
        singer_id: str_of(v.get("artistId")),
        album: str_of(v.get("album")),
        album_id: str_of(v.get("albumId")),
        cover: cover_of(v, cfg),
        time: duration_ms(v.get("duration")),
    }
}

/// 把「数组 / 单对象 / null」的 `song` 节点解析成歌曲列表
pub(crate) fn music_list(node: Option<&Value>, cfg: &SubsonicConfig) -> Vec<Music> {
    list_of(node).into_iter().map(|v| parse_music(v, cfg)).collect()
}

/// 一个歌手元素（`/search3`、`/getArtists` 的 `artist` 节点）
pub(crate) fn parse_singer(v: &Value, cfg: &SubsonicConfig) -> Singer {
    Singer {
        singer: str_of(v.get("name")),
        singer_id: id_of(v.get("id")),
        cover: cover_of(v, cfg),
        audio_count: 0,
        album_count: int_of(v.get("albumCount")),
    }
}

/// `/search3` 的 `searchResult3.artist[]`（平铺的歌手数组）
pub(crate) fn singer_list(node: Option<&Value>, cfg: &SubsonicConfig) -> Vec<Singer> {
    list_of(node).into_iter().map(|v| parse_singer(v, cfg)).collect()
}

/// `/getArtists` 的 `artists.index[]`（每项含一个 `artist[]`）打平成歌手列表
pub(crate) fn index_singer_list(node: Option<&Value>, cfg: &SubsonicConfig) -> Vec<Singer> {
    list_of(node)
        .into_iter()
        .flat_map(|idx| list_of(idx.get("artist")))
        .map(|v| parse_singer(v, cfg))
        .collect()
}

/// 一个专辑元素（`/search3`、`/getAlbumList2`、`/getArtist` 的 `album` 节点）
pub(crate) fn parse_album(v: &Value, cfg: &SubsonicConfig) -> Album {
    Album {
        album: str_of(v.get("name")),
        album_id: id_of(v.get("id")),
        singer: str_of(v.get("artist")),
        cover: cover_of(v, cfg),
        audio_count: 0,
    }
}

/// 把「数组 / 单对象 / null」的 `album` 节点解析成专辑列表
pub(crate) fn album_list(node: Option<&Value>, cfg: &SubsonicConfig) -> Vec<Album> {
    list_of(node).into_iter().map(|v| parse_album(v, cfg)).collect()
}

/// 非「我喜欢」歌单（`/getPlaylist.view` 的 `playlist` 对象）
///
/// 封面取**第一首**歌的 `coverArt`（与 Dart 一致，非空才建 URL）；
/// `list_id` 优先用响应里的 `id`，缺失时回落到请求用的 `fallback_id`。
pub(crate) fn parse_playlist(v: &Value, fallback_id: &str, cfg: &SubsonicConfig) -> Playlist {
    let cover = list_of(v.get("entry"))
        .first()
        .map(|e| str_of(e.get("coverArt")))
        .filter(|c| !c.is_empty())
        .map(|c| cfg.cover_url(&c, COVER_SIZE))
        .unwrap_or_default();

    let id = id_of(v.get("id"));
    Playlist {
        name: str_of(v.get("name")),
        list_id: if id.is_empty() {
            fallback_id.to_string()
        } else {
            id
        },
        // Subsonic 读写用同一个 ID
        numeric_id: String::new(),
        audio_count: int_of(v.get("songCount")),
        cover,
    }
}

/// 「我喜欢」歌单（`/getStarred2` 的 `starred2.song` 节点）
///
/// 数量是**全部**收藏歌曲数（不看封面），封面取第一首的 `coverArt`。
/// 对应 Dart `getPlaylistDetails` 的 `starred` 分支。
pub(crate) fn starred_playlist(node: Option<&Value>, cfg: &SubsonicConfig) -> Playlist {
    let songs = list_of(node);

    let cover = songs
        .first()
        .map(|s| str_of(s.get("coverArt")))
        .filter(|c| !c.is_empty())
        .map(|c| cfg.cover_url(&c, COVER_SIZE))
        .unwrap_or_default();

    Playlist {
        name: "我喜欢".into(),
        list_id: crate::STARRED.into(),
        numeric_id: String::new(),
        audio_count: songs.len() as i64,
        cover,
    }
}

/// 「我喜欢」里**带封面**的歌曲 ID
///
/// 对应 Dart `getCollectionList`：只收 `coverArt != null` 的歌。
pub(crate) fn starred_song_ids(node: Option<&Value>) -> Vec<String> {
    list_of(node)
        .into_iter()
        .filter(|s| s.get("coverArt").is_some_and(|c| !c.is_null()))
        .map(|s| id_of(s.get("id")))
        .collect()
}

/// 把 `structuredLyrics[].line[]` 拼成 LRC 文本
///
/// ⚠️ 每行的 `start` 是**毫秒**（与 `song.duration` 的秒不同）：
/// `mm = start / 60000`、`ss = (start % 60000) / 1000`、`cc = (start % 1000) / 10`，
/// 输出 `[mm:ss.cc]文本\n` —— 与 Dart `getLyric` 完全一致。
pub(crate) fn format_lyric(lines: Option<&Value>) -> String {
    let mut out = String::new();

    for line in list_of(lines) {
        let start = int_of(line.get("start"));
        let minutes = start / 60_000;
        let seconds = (start % 60_000) / 1000;
        let centis = (start % 1000) / 10;

        out.push_str(&format!(
            "[{minutes:02}:{seconds:02}.{centis:02}]{}\n",
            str_of(line.get("value"))
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 时长可能是小数 —— `as_i64()` 对 `245.0` 返回 `None`，
    /// 直接 `unwrap_or(0)` 会让整列时长变成 00:00
    #[test]
    fn duration_accepts_float_seconds() {
        let v: Value = serde_json::from_str(r#"{"duration": 245.0}"#).unwrap();
        assert_eq!(duration_ms(v.get("duration")), 245_000);

        let v: Value = serde_json::from_str(r#"{"duration": 245}"#).unwrap();
        assert_eq!(duration_ms(v.get("duration")), 245_000);

        // 有的服务把计数当字符串给
        let v: Value = serde_json::from_str(r#"{"duration": "245"}"#).unwrap();
        assert_eq!(duration_ms(v.get("duration")), 245_000);

        // 缺字段时给 0，不 panic
        let v: Value = serde_json::from_str("{}").unwrap();
        assert_eq!(duration_ms(v.get("duration")), 0);
    }
    use serde_json::json;

    fn cfg() -> SubsonicConfig {
        SubsonicConfig {
            user: "me".into(),
            token: "tk".into(),
            password: "pw".into(),
            salt: "100001".into(),
            version: "1.16.1".into(),
            client: "ChocolateMusic".into(),
            format: "json".into(),
            url: "http://host:4533/rest".into(),
            name: "家里".into(),
        }
    }

    /// ⚠️ 本 crate 最关键的一条：`duration` 是秒，必须换算成毫秒
    #[test]
    fn duration_seconds_are_converted_to_milliseconds() {
        let m = parse_music(&json!({"id": "1", "duration": 232}), &cfg());
        assert_eq!(m.time, 232_000, "232 秒应为 232000 毫秒");

        let m = parse_music(&json!({"id": "1", "duration": 0}), &cfg());
        assert_eq!(m.time, 0);
    }

    #[test]
    fn parses_a_full_song() {
        let v = json!({
            "id": "300000001",
            "title": "海阔天空",
            "artist": "Beyond",
            "artistId": "200000001",
            "album": "乐与怒",
            "albumId": "100000001",
            "coverArt": "al-100000001",
            "duration": 326,
            "suffix": "mp3"
        });

        let m = parse_music(&v, &cfg());

        assert_eq!(m.id, "300000001");
        assert_eq!(m.name, "海阔天空");
        assert_eq!(m.singer, "Beyond");
        assert_eq!(m.singer_id, "200000001");
        assert_eq!(m.album, "乐与怒");
        assert_eq!(m.album_id, "100000001");
        assert_eq!(m.time, 326_000);
        assert!(m.cover.contains("/getCoverArt.view?"), "封面应指向封面接口: {}", m.cover);
        assert!(m.cover.contains("id=al-100000001"));
        assert!(m.cover.contains("size=500"));
        assert!(m.cover.contains("u=me") && m.cover.contains("t=tk"));
    }

    /// 缺字段不能 panic —— 上游经常省略可选字段
    #[test]
    fn missing_fields_do_not_panic() {
        let m = parse_music(&json!({"id": 7}), &cfg());
        assert_eq!(m.id, "7", "数字 ID 要转成字符串");
        assert_eq!(m.name, "");
        assert_eq!(m.singer_id, "");
        assert_eq!(m.time, 0);
        assert_eq!(m.cover, "", "没有 coverArt 时封面为空");
    }

    #[test]
    fn parses_playlist_with_fallback_id() {
        let v = json!({
            "id": "pl-1",
            "name": "夜跑",
            "songCount": 12,
            "entry": [
                {"id": "s1", "coverArt": "co-1"},
                {"id": "s2"}
            ]
        });
        let p = parse_playlist(&v, "req-id", &cfg());
        assert_eq!(p.name, "夜跑");
        assert_eq!(p.list_id, "pl-1");
        assert_eq!(p.audio_count, 12);
        assert!(p.numeric_id.is_empty(), "Subsonic 不区分读写 ID");
        assert!(p.cover.contains("id=co-1"), "封面取第一首: {}", p.cover);

        // 没有 id 时回落到请求用的 ID
        let p = parse_playlist(&json!({"name": "x", "songCount": 0}), "req-id", &cfg());
        assert_eq!(p.list_id, "req-id");
    }

    #[test]
    fn starred_playlist_counts_all_songs_and_uses_first_cover() {
        let node = json!([
            {"id": "s1", "coverArt": "co-1"},
            {"id": "s2"},
            {"id": "s3", "coverArt": "co-3"}
        ]);
        let p = starred_playlist(Some(&node), &cfg());

        assert_eq!(p.name, "我喜欢");
        assert_eq!(p.list_id, "starred");
        assert_eq!(p.audio_count, 3, "数量是全部收藏歌曲，不看封面");
        assert!(p.cover.contains("id=co-1"), "封面取第一首: {}", p.cover);

        // 空收藏
        let p = starred_playlist(None, &cfg());
        assert_eq!(p.audio_count, 0);
        assert_eq!(p.cover, "");
    }

    #[test]
    fn collection_ids_only_include_songs_with_cover() {
        let node = json!([
            {"id": "a", "coverArt": "co-a"},
            {"id": "b"},
            {"id": "c", "coverArt": "co-c"}
        ]);
        assert_eq!(starred_song_ids(Some(&node)), vec!["a", "c"]);
    }

    #[test]
    fn parses_singer_and_album() {
        let s = parse_singer(
            &json!({"id": "ar-1", "name": "Beyond", "albumCount": 9, "coverArt": "ar-c"}),
            &cfg(),
        );
        assert_eq!(s.singer, "Beyond");
        assert_eq!(s.singer_id, "ar-1");
        assert_eq!(s.album_count, 9);
        assert_eq!(s.audio_count, 0);

        let a = parse_album(
            &json!({"id": "al-1", "name": "乐与怒", "artist": "Beyond", "coverArt": "al-c"}),
            &cfg(),
        );
        assert_eq!(a.album, "乐与怒");
        assert_eq!(a.album_id, "al-1");
        assert_eq!(a.singer, "Beyond");
        assert_eq!(a.audio_count, 0);
    }

    #[test]
    fn flattens_artists_index() {
        let node = json!([
            {"artist": [{"id": "a1", "name": "A", "albumCount": 1}]},
            {"artist": [{"id": "a2", "name": "B", "albumCount": 2}, {"id": "a3", "name": "C", "albumCount": 3}]}
        ]);
        let list = index_singer_list(Some(&node), &cfg());
        assert_eq!(
            list.iter().map(|s| s.singer_id.as_str()).collect::<Vec<_>>(),
            vec!["a1", "a2", "a3"]
        );
    }

    /// `duration`（秒）与歌词 `start`（毫秒）单位不同，各按各的来
    #[test]
    fn formats_lyric_lines_as_lrc() {
        let lines = json!([
            {"start": 0, "value": "第一行"},
            {"start": 12340, "value": "第二行"},
            {"start": 65000, "value": "第三行"}
        ]);
        let lyric = format_lyric(Some(&lines));
        assert_eq!(lyric, "[00:00.00]第一行\n[00:12.34]第二行\n[01:05.00]第三行\n");

        assert_eq!(format_lyric(None), "");
    }

    /// 单元素被塌缩成对象时也要能解析（有的兼容服务会这样）
    #[test]
    fn tolerates_collapsed_single_element() {
        let m = music_list(Some(&json!({"id": "solo", "duration": 10})), &cfg());
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].id, "solo");
        assert_eq!(m[0].time, 10_000);

        assert!(music_list(None, &cfg()).is_empty());
    }
}
