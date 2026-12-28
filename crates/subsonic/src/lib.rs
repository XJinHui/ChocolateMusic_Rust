//! # subsonic —— Navidrome / Subsonic API 的本地 Rust 实现
//!
//! 由 Flutter 版 `lib/Cloud/Navidrome.dart`（1162 行）移植：直连服务器的
//! Subsonic REST API，自己完成 query 认证、响应信封拆解与模型适配，不再需要
//! 中间层。暴露 [`SubsonicService`]，实现 [`chocolate_core::CloudService`]。
//!
//! ## 协议速览
//!
//! - 基址是 `{url}/rest`（[`SubsonicConfig::base_url`] 会补上 `/rest`），
//!   端点形如 `/getPlaylists.view`、`/getPlaylist.view?id=…`。
//! - **认证走 query 参数**：`u` 用户名、`t = md5(密码 + 盐)`、`s` 盐、
//!   `v = 1.16.1`、`c = ChocolateMusic`、`f = json`。盐是
//!   `100000..=999999` 的随机整数（[`generate_salt`]）。
//! - 响应统一包在 `subsonic-response` 里：`{"subsonic-response": {"status": "ok"|"failed", …}}`。
//!   非 `ok` 即失败。
//!
//! ## 与 Dart 实现的对照
//!
//! | Dart | 本 crate |
//! | --- | --- |
//! | `generateSalt` / `computeMd5WithSalt` | [`generate_salt`] / [`md5_with_salt`] |
//! | `NavidromeData` | [`SubsonicConfig`] |
//! | `checkLogin` | [`SubsonicService::login`]（打 `/ping.view`） |
//! | `getCover` / `getMusicUrl` | [`SubsonicConfig::cover_url`] / [`SubsonicConfig::stream_url`] |
//! | 各 `getXxx` | [`SubsonicService`] 的 [`CloudService`] 方法 |
//!
//! ## ⚠️ 与原实现的**有意偏离**
//!
//! 1. **时长统一毫秒**。Subsonic 的 `song.duration` 是**秒**，Dart 里是
//!    `duration * 1000`；但 Dart 的 `getMusicDetails`（`/getSong.view`）漏了
//!    `* 1000`，与其余方法不一致。本 crate 一律换算成毫秒（模型约定），
//!    由 [`SubsonicService`] 的 `get_musics_details` 走同一解析函数保证一致。
//! 2. **失败上抛而非吞成空**。Dart 在 HTTP / 业务失败时 `return []` / `false`；
//!    trait 返回 [`chocolate_core::Result`]，所以这里上抛 [`CloudError`]
//!    （与 `netease` 适配器的取舍一致）。唯一例外是 `delete_playlist('starred')`
//!    返回 `Ok(false)` —— 那是「不允许删」而非故障。
//! 3. **错误里不打印凭据**。Dart 会把带密码 / token 的完整 URL 打进日志；
//!    这里只记端点名。
//!
//! ## 手工验证（本 crate 不写联网测试）
//!
//! 没有可用的测试服务器，联网测试只会空跑，故**不写** `#[ignore]` 真机测试。
//! 需要时按下面步骤手工核对（一个本地 Navidrome 即可）：
//!
//! 1. 起一个 Navidrome（`docker run -p 4533:4533 deluan/navidrome`），建好账号、
//!    建几个歌单、收藏几首歌。
//! 2. 生成凭据：`salt = subsonic::generate_salt()`，
//!    `t = subsonic::md5_with_salt(密码, &salt)`，填进 [`SubsonicConfig`]
//!    （`url` 用 `http://localhost:4533`，`base_url()` 会自动补 `/rest`）。
//! 3. 依次调用并核对：`login()`（应 `true`）→ `get_playlists()`（首项是「我喜欢」）
//!    → `get_playlist_music("starred")`（**时长应是毫秒**，一首 4 分钟的歌约
//!    `240000`）→ `search("关键词")` → `get_music_url(id, 0)`（浏览器打开应能播放）
//!    → `get_lyric(id)`（应是 `[mm:ss.cc]` 开头的 LRC）。
//! 4. 负例：把密码改错，`login()` 应返回 `Ok(false)`；把 `url` 改错，
//!    `get_playlists()` 应返回 `Err`。

pub mod auth;
pub mod client;
pub mod parse;
pub mod service;

pub use auth::{generate_salt, md5_with_salt};
pub use service::SubsonicService;

use crate::auth::build_url;

/// 「我喜欢」歌单的固定 ID（Subsonic 约定）
pub(crate) const STARRED: &str = "starred";

/// Navidrome 账号凭据
///
/// 等价于 Flutter 版的 `NavidromeData`（也是 src-tauri 侧 `NavidromeAccount`
/// 的映射目标）。字段名是 Subsonic 协议要求的短名，不是笔误：
/// `u` 用户名、`t = md5(密码 + 盐)`、`p` 明文密码、`s` 盐、`v` 版本、
/// `c` 客户端、`f` 格式。
///
/// # 为什么这里不用 `NavidromeAccount`
///
/// `crates/subsonic` 是纯库，**不能依赖 `src-tauri`**。凭据结构的转换放在接线层
/// （`src-tauri/src/cloud/subsonic.rs`）。
#[derive(Debug, Clone)]
pub struct SubsonicConfig {
    /// `u` 用户名
    pub user: String,
    /// `t` = `md5(密码 + 盐)`（十六进制）
    pub token: String,
    /// `p` 明文密码（Subsonic 允许 `t`+`s` 或 `p` 二选一，原实现两个都发）
    pub password: String,
    /// `s` 盐
    pub salt: String,
    /// `v` API 版本
    pub version: String,
    /// `c` 客户端名
    pub client: String,
    /// `f` 响应格式
    pub format: String,
    /// 服务器地址（可带可不带 `/rest`）
    pub url: String,
    /// 账号显示名
    pub name: String,
}

impl Default for SubsonicConfig {
    fn default() -> Self {
        Self {
            user: String::new(),
            token: String::new(),
            password: String::new(),
            salt: String::new(),
            version: "1.16.1".into(),
            client: "ChocolateMusic".into(),
            format: "json".into(),
            url: String::new(),
            name: String::new(),
        }
    }
}

impl SubsonicConfig {
    /// 七个认证查询参数（顺序与 Dart `NavidromeData.toJson()` 一致）
    pub fn query_pairs(&self) -> [(&str, &str); 7] {
        [
            ("u", &self.user),
            ("t", &self.token),
            ("p", &self.password),
            ("s", &self.salt),
            ("v", &self.version),
            ("c", &self.client),
            ("f", &self.format),
        ]
    }

    /// 规整后的基址：确保以 `/rest` 结尾
    ///
    /// 对应 Dart `addLogin` 的 `if (!mainUrl.contains('/rest')) … '/rest'`。
    pub fn base_url(&self) -> String {
        if self.url.contains("/rest") {
            self.url.clone()
        } else {
            let trimmed = self.url.strip_suffix('/').unwrap_or(&self.url);
            format!("{trimmed}/rest")
        }
    }

    /// 封面地址（对应 Dart `getCover`，尺寸默认 `500`）
    pub fn cover_url(&self, cover_id: &str, size: &str) -> String {
        let mut pairs: Vec<(&str, &str)> = self.query_pairs().to_vec();
        pairs.push(("id", cover_id));
        pairs.push(("size", size));
        build_url(&self.base_url(), "getCoverArt.view", &pairs)
    }

    /// 播放地址（对应 Dart `getMusicUrl`）
    ///
    /// `max_bit_rate` 为空串时表示不限码率。
    pub fn stream_url(&self, music_id: &str, max_bit_rate: &str) -> String {
        let mut pairs: Vec<(&str, &str)> = self.query_pairs().to_vec();
        pairs.push(("id", music_id));
        pairs.push(("maxBitRate", max_bit_rate));
        build_url(&self.base_url(), "stream.view", &pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(url: &str) -> SubsonicConfig {
        SubsonicConfig {
            user: "me".into(),
            token: "abc123".into(),
            password: "pw".into(),
            salt: "100001".into(),
            url: url.into(),
            ..Default::default()
        }
    }

    #[test]
    fn defaults_follow_subsonic_conventions() {
        let c = SubsonicConfig::default();
        assert_eq!(c.version, "1.16.1");
        assert_eq!(c.client, "ChocolateMusic");
        assert_eq!(c.format, "json");
    }

    #[test]
    fn base_url_appends_rest_when_missing() {
        assert_eq!(cfg("http://h:4533").base_url(), "http://h:4533/rest");
        assert_eq!(cfg("http://h:4533/").base_url(), "http://h:4533/rest");
    }

    #[test]
    fn base_url_keeps_existing_rest() {
        assert_eq!(cfg("http://h:4533/rest").base_url(), "http://h:4533/rest");
    }

    #[test]
    fn cover_url_carries_auth_id_and_size() {
        let url = cfg("http://h:4533/rest").cover_url("al-1", "500");
        assert!(url.starts_with("http://h:4533/rest/getCoverArt.view?"), "{url}");
        for kv in ["u=me", "t=abc123", "s=100001", "v=1.16.1", "c=ChocolateMusic", "f=json"] {
            assert!(url.contains(kv), "缺 {kv}: {url}");
        }
        assert!(url.contains("id=al-1"));
        assert!(url.contains("size=500"));
    }

    #[test]
    fn stream_url_carries_id_and_bitrate() {
        let url = cfg("http://h:4533").stream_url("300000001", "320");
        assert!(url.starts_with("http://h:4533/rest/stream.view?"), "{url}");
        assert!(url.contains("id=300000001"));
        assert!(url.contains("maxBitRate=320"));

        // 空串 = 不限码率
        let url = cfg("http://h:4533").stream_url("x", "");
        assert!(url.contains("maxBitRate="), "{url}");
    }
}
