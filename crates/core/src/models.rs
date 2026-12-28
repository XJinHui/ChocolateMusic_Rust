//! 跨音乐源的统一模型
//!
//! 字段命名与 Flutter 版 `lib/Type.dart` 一一对应，序列化成 **camelCase** 直接
//! 供前端使用（省掉一层 DTO）。
//!
//! # ⚠️ 时长单位统一为**毫秒**
//!
//! Flutter 版的 `Type.dart` 用的是毫秒（`formatTime(music.time)` 里 `~/ 1000`），
//! 而酷狗上游的 `Duration` 字段是**秒**、网易云的 `dt` 是毫秒。
//! 换算一律在各源的**适配器**里做，模型本身只承载毫秒，UI 侧不再乘除。

use serde::{Deserialize, Serialize};

/// 歌曲
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Music {
    /// 歌曲 ID
    ///
    /// 酷狗是 hash，网易云是数字 id —— 各源含义不同，只在本源内使用。
    pub id: String,
    pub name: String,
    /// 歌手名（多个歌手时按上游给的串原样展示）
    pub singer: String,
    /// 歌手 ID（跳转歌手页用）
    pub singer_id: String,
    pub album: String,
    /// 专辑 ID（跳转专辑页用）
    pub album_id: String,
    /// 时长（**毫秒**）
    pub time: i64,
    /// 封面 URL
    pub cover: String,
}

/// 歌手
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Singer {
    pub singer: String,
    pub singer_id: String,
    pub cover: String,
    pub audio_count: i64,
    pub album_count: i64,
}

/// 专辑
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub album: String,
    pub album_id: String,
    pub singer: String,
    pub cover: String,
    pub audio_count: i64,
}

/// 歌单
///
/// # ⚠️ 两个 ID 不可互换
///
/// 酷狗（以及 Subsonic 的部分接口）区分**读**和**写**两种 ID：
///
/// | 字段 | 用途 |
/// | --- | --- |
/// | [`Playlist::list_id`] | **读**：取歌单歌曲、查详情 |
/// | [`Playlist::numeric_id`] | **写**：删歌单、加歌、删歌 |
///
/// 网易云不区分，`numeric_id` 留空即可。
/// ⚠️ 字段顺序跟着 Dart 的 `Playlist.toJson()` 走（`name / listId / cover /
/// audioCount`），`numeric_id` 排在最后且为空时不写出去 —— 这样落盘形状
/// 与 Flutter 版**逐字节一致**。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub name: String,
    /// 读操作用的 ID（酷狗是 `global_collection_id`）
    pub list_id: String,
    pub cover: String,
    pub audio_count: i64,
    /// 写操作用的数字 ID；不区分读写时为空串
    ///
    /// ⚠️ Dart 的 `Playlist` **没有**这个字段（那边写出来的 JSON 只有
    /// `name/listId/cover/audioCount` 四个键）。空的时候不写出去，
    /// 落盘的文件才和 Flutter 版长得一样。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub numeric_id: String,
}

/// 搜索结果聚合
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub music: Vec<Music>,
    pub singer: Vec<Singer>,
    pub album: Vec<Album>,
}

/// 推荐列表聚合
///
/// 对应 Flutter 版 `Type.dart` 的 `RecommendList`。
/// 酷狗有歌手与歌单、Navidrome 有专辑 —— 各家给不出的字段留空数组即可。
///
/// ⚠️ **字段顺序跟着 Dart 的 `toJson()` 走**（`album / singer / music / playlist`）。
/// serde_json 按声明顺序输出，顺序一致才能让 `recommendListDate.json`
/// 逐字节对得上 —— 这个文件是拿来在两个版本之间直接拷的。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendList {
    pub album: Vec<Album>,
    pub singer: Vec<Singer>,
    pub music: Vec<Music>,
    pub playlist: Vec<Playlist>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_camel_case() {
        let m = Music {
            id: "h".into(),
            name: "歌".into(),
            singer: "手".into(),
            singer_id: "1".into(),
            album: "辑".into(),
            album_id: "2".into(),
            time: 232_000,
            cover: "c".into(),
        };

        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["singerId"], "1");
        assert_eq!(v["albumId"], "2");
        assert_eq!(v["time"], 232_000);
        assert!(v.get("singer_id").is_none(), "不应出现 snake_case 字段");
    }

    #[test]
    fn playlist_numeric_id_defaults_to_empty() {
        // 网易云等不区分读写 ID 的源不会给 numericId，反序列化不该失败
        let p: Playlist = serde_json::from_str(r#"{"name":"n","listId":"l","audioCount":0,"cover":""}"#)
            .unwrap();
        assert_eq!(p.numeric_id, "");
    }

    /// ⚠️ 落盘形状必须和 Dart 的 `Playlist.toJson()` 一样 —— 只有四个键。
    /// `numericId` 是这边内部用的（酷狗区分读/写 ID），Dart 没有这个概念，
    /// 空的时候不能写进文件，否则两个版本的 `data/` 拷来拷去会越滚越大。
    #[test]
    fn playlist_json_shape_matches_dart() {
        let p = Playlist {
            name: "私藏挚爱".into(),
            list_id: "3136952023".into(),
            numeric_id: String::new(),
            audio_count: 55,
            cover: "c".into(),
        };

        let v = serde_json::to_value(&p).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|s| s.as_str()).collect();
        assert_eq!(keys, ["name", "listId", "cover", "audioCount"]);

        // 有值时还是要写出去 —— 酷狗写操作靠它
        let p2 = Playlist {
            numeric_id: "999".into(),
            ..p
        };
        let v2 = serde_json::to_value(&p2).unwrap();
        assert_eq!(v2["numericId"], "999");
    }

    /// 推荐列表的键顺序跟着 Dart 的 `toJson()` 走
    /// （`recommendListDate.json` 是要在两个版本之间直接拷的文件）
    #[test]
    fn recommend_list_key_order_matches_dart() {
        let v = serde_json::to_value(RecommendList::default()).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|s| s.as_str()).collect();
        assert_eq!(keys, ["album", "singer", "music", "playlist"]);
    }
}
