//! 应用设置（对应 Flutter 版 `data/setting.json`）
//!
//! 字段名与 Dart 的 `Setting.toJson` 逐一对齐（camelCase），所以**两个版本可以
//! 共用同一个文件** —— 迁移期间来回切不会互相读不懂。
//!
//! ⚠️ `#[serde(default)]` 是必需的：Dart 那边以后加字段时，旧文件里没有那一项，
//! 没有这个属性整个解析就会失败（然后按「解析失败」处理，用全套默认值），
//! 用户改过的音质、下载地址就全没了。

use serde::{Deserialize, Serialize};

/// 音质档位：0 标准 / 1 高品 / 2 无损
pub const QUALITY_TIERS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorScheme {
    Original,
    Modern,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMode {
    #[default]
    Automatic,
    Notify,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadMirror {
    #[default]
    Github,
    Ghfast,
    GhProxy,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Setting {
    /// 播放模式：0 顺序 / 1 随机 / 2 单曲循环
    pub play_type: u8,

    /// 音量（0–100）
    pub volume: f64,

    /// 音量开关（Dart 里的 `volumeType`）
    pub volume_type: bool,

    /// 在线播放音质：0 标准 / 1 高品 / 2 无损
    pub quality_tier: u8,

    /// 下载音质：同上
    pub download_quality_tier: u8,

    /// 下载地址；**空串表示跟随默认目录**（exe 同级的 `Music/`）
    pub download_path: String,
    /// 旧配置没有这个字段，首次启动沿用原安装包的配色。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_scheme: Option<ColorScheme>,
    #[serde(skip_serializing_if = "is_default")]
    pub update_mode: UpdateMode,
    #[serde(skip_serializing_if = "is_default")]
    pub update_mirror: DownloadMirror,
}

impl Default for Setting {
    /// 与 Dart 的 `Management._internal()` 逐值一致
    fn default() -> Self {
        Self {
            play_type: 0,
            volume: 100.0,
            // ⚠️ Dart 里默认是 true，不是 false
            volume_type: true,
            quality_tier: 0,
            download_quality_tier: 0,
            download_path: String::new(),
            color_scheme: None,
            update_mode: UpdateMode::default(),
            update_mirror: DownloadMirror::default(),
        }
    }
}

impl Setting {
    /// 把音质档位夹回合法范围
    ///
    /// 前端理论上不会送越界值，但设置文件是**用户能直接改的**，
    /// 一个 `3` 就能让 `[0,1,2]` 之外的索引在界面上崩掉。
    pub fn clamp_tiers(&mut self) {
        self.quality_tier = self.quality_tier.min(QUALITY_TIERS - 1);
        self.download_quality_tier = self.download_quality_tier.min(QUALITY_TIERS - 1);
        self.play_type = self.play_type.min(2);
        self.volume = self.volume.clamp(0.0, 100.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 Dart 的默认值逐项对齐 —— 差一项就会让「第一次运行」的行为两边不一样
    #[test]
    fn defaults_match_dart() {
        let s = Setting::default();
        assert_eq!(s.play_type, 0);
        assert_eq!(s.volume, 100.0);
        assert!(s.volume_type, "Dart 里默认是 true");
        assert_eq!(s.quality_tier, 0);
        assert_eq!(s.download_quality_tier, 0);
        assert_eq!(s.download_path, "");
    }

    /// 字段名必须是 camelCase，否则读不懂 Dart 写的文件
    #[test]
    fn json_keys_are_camel_case() {
        let json = serde_json::to_string(&Setting::default()).unwrap();
        for key in [
            "playType",
            "volume",
            "volumeType",
            "qualityTier",
            "downloadQualityTier",
            "downloadPath",
        ] {
            assert!(json.contains(key), "缺少 {key}：{json}");
        }
    }

    /// Dart 那边以后加字段时，旧文件缺项也要能读 —— 不能整份回落到默认值
    #[test]
    fn missing_fields_fall_back_per_field() {
        let s: Setting = serde_json::from_str(r#"{"volume": 42, "qualityTier": 2}"#).unwrap();
        assert_eq!(s.volume, 42.0, "写了的字段要保住");
        assert_eq!(s.quality_tier, 2);
        assert_eq!(s.download_path, "", "没写的字段用默认值");
    }

    #[test]
    fn clamps_out_of_range_values() {
        let mut s = Setting {
            quality_tier: 9,
            download_quality_tier: 200,
            play_type: 7,
            volume: 999.0,
            ..Setting::default()
        };
        s.clamp_tiers();
        assert_eq!(s.quality_tier, 2);
        assert_eq!(s.download_quality_tier, 2);
        assert_eq!(s.play_type, 2);
        assert_eq!(s.volume, 100.0);
    }
}
