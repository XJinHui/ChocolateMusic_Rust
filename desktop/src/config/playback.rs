//! 播放状态（`data/playback-state.json`）
//!
//! 对应 Flutter 版 `Type.dart` 的 `PlaybackState` + `FileManage.read/writePlaybackState`。
//!
//! ⚠️ 字段与 Dart **逐个对齐**（连 `time` 是格式化后的字符串这种细节都一样），
//! 文件名也一致（是连字符的 `playback-state.json`）：两个版本共用同一个
//! `data/` 目录时，这个文件可以互相读。
//! Dart 的启动流程是「有文件就读，没有就写一份默认的」，然后
//! `playbackState.play = false` —— 即**恢复上次那首歌但不自动播放**。
use serde::{Deserialize, Serialize};

/// 上次的播放状态
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaybackState {
    pub name: String,
    pub singer: String,
    pub singer_id: String,
    pub album: String,
    pub album_id: String,
    /// ⚠️ 格式化后的时长（`"00:00"`），**不是毫秒** —— Dart 存的就是这个
    pub time: String,
    pub cover: String,
    pub like: bool,
    pub id: String,
    /// 上次退出时是否在播；启动恢复时会强制置 false
    pub play: bool,
    pub playlist_id: String,
    /// 0 歌单 / 1 专辑 / 2 歌手
    pub playlist_type: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 Dart 的 `toJson()` 逐字段对齐 —— 两个版本要能互相读这个文件
    #[test]
    fn json_shape_matches_dart() {
        let s = PlaybackState {
            name: "海阔天空".into(),
            singer: "Beyond".into(),
            singer_id: "11127".into(),
            album: "乐与怒".into(),
            album_id: "34209".into(),
            time: "05:26".into(),
            cover: "http://x/1.jpg".into(),
            like: true,
            id: "347230".into(),
            play: false,
            playlist_id: "Download".into(),
            playlist_type: 0,
        };

        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["name"], "海阔天空");
        assert_eq!(v["singerId"], "11127");
        assert_eq!(v["albumId"], "34209");
        assert_eq!(v["time"], "05:26");
        assert_eq!(v["playlistId"], "Download");
        assert_eq!(v["playlistType"], 0);
        assert_eq!(v["like"], true);
        assert_eq!(v["play"], false);

        // 12 个字段，一个不多一个不少
        assert_eq!(v.as_object().unwrap().len(), 12);
    }

    #[test]
    fn missing_fields_fall_back_to_default() {
        // Dart 写的文件里字段齐全，但旧文件 / 手改过的文件不该让解析整个失败
        let s: PlaybackState = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(s.name, "x");
        assert_eq!(s.id, "");
    }
}
