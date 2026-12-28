//! 音乐源统一接口
//!
//! 对应 Flutter 版的 `lib/Cloud/CloudService.dart`。四个源（酷狗 / 网易云 /
//! Navidrome / 本地）各实现一份，上层只跟这个 trait 打交道。
//!
//! # 范围
//!
//! 这个 trait 覆盖**浏览、播放、歌单管理**。**交互式登录不在这里** ——
//! 酷狗是扫码 + 短信、Navidrome 是用户名密码，UI 与流程完全不同，
//! 硬塞进统一接口只会得到一个满是 `Unsupported` 的 trait。
//! 各源的登录命令单独放在 `src-tauri/src/commands/account.rs`。
//!
//! # 默认实现
//!
//! 各家能力不齐（Navidrome 没有「推荐歌单」、本地音乐没有「搜索歌手」），
//! 所以可选能力都给了默认实现，返回 [`CloudError::Unsupported`]。
//! 各源只覆盖自己真正支持的。

use async_trait::async_trait;

use crate::error::{CloudError, Result};
use crate::models::{Album, Music, Playlist, SearchResult, Singer};

/// 一个音乐源
#[async_trait]
pub trait CloudService: Send + Sync {
    /// 源名称，用于界面展示（「酷狗音乐」/「网易云」/「Navidrome」/「本地音乐」）
    fn source_name(&self) -> &'static str;

    /// 发请求前的幂等准备
    ///
    /// 酷狗用它注册设备拿 `dfid` —— 没注册就请求会被风控拦成「本次请求需要验证」。
    /// 其他源没有这一步，用默认实现即可。命令层在分派前统一调用。
    async fn prepare(&mut self) -> Result<()> {
        Ok(())
    }

    // ========================================================
    //  账号
    // ========================================================

    /// 用已存的凭据登录（不发交互式请求）
    ///
    /// 返回 `false` 表示凭据失效，调用方应清空登录态。
    async fn login(&mut self) -> Result<bool>;

    /// 「我喜欢」歌单的 ID
    ///
    /// 返回所有权值而不是 `&str`：各源内部多半是加锁 / 计算出来的，
    /// 给不出稳定的引用，而这点拷贝的代价可以忽略。
    fn favorite_playlist_id(&self) -> String {
        String::new()
    }

    /// 已收藏歌曲的 ID 列表
    fn favorite_ids(&self) -> Vec<String> {
        Vec::new()
    }

    // ========================================================
    //  歌单
    // ========================================================

    /// 我的歌单列表
    ///
    /// 需要 `&mut self`：各源会顺手刷新 token 并更新本地缓存。
    async fn get_playlists(&mut self) -> Result<Vec<Playlist>>;

    /// 歌单内的歌曲
    async fn get_playlist_music(&self, list_id: &str) -> Result<Vec<Music>>;

    /// 新建歌单
    async fn create_playlist(&mut self, name: &str) -> Result<bool> {
        let _ = name;
        Err(CloudError::unsupported("新建歌单"))
    }

    /// 删除歌单
    async fn delete_playlist(&mut self, list_id: &str) -> Result<bool> {
        let _ = list_id;
        Err(CloudError::unsupported("删除歌单"))
    }

    /// 往歌单加歌
    async fn add_music_to_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        let _ = (list_id, music_id);
        Err(CloudError::unsupported("歌单加歌"))
    }

    /// 从歌单移除歌曲
    async fn delete_music_from_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        let _ = (list_id, music_id);
        Err(CloudError::unsupported("歌单移除歌曲"))
    }

    // ========================================================
    //  推荐
    // ========================================================

    /// 每日推荐歌曲
    async fn get_recommend_musics(&self, num: usize) -> Result<Vec<Music>> {
        let _ = num;
        Err(CloudError::unsupported("推荐歌曲"))
    }

    /// 推荐歌手
    async fn get_recommend_singers(&self, num: usize) -> Result<Vec<Singer>> {
        let _ = num;
        Err(CloudError::unsupported("推荐歌手"))
    }

    /// 推荐歌单
    async fn get_recommend_playlists(&self, num: usize) -> Result<Vec<Playlist>> {
        let _ = num;
        Err(CloudError::unsupported("推荐歌单"))
    }

    /// 推荐专辑（Navidrome 用，酷狗 / 网易云走歌单）
    async fn get_recommend_albums(&self, num: usize) -> Result<Vec<Album>> {
        let _ = num;
        Err(CloudError::unsupported("推荐专辑"))
    }

    // ========================================================
    //  搜索与详情
    // ========================================================

    /// 综合搜索
    ///
    /// ⚠️ 酷狗**需要登录**：上游按 query 里的凭据判风控，未登录返回
    /// `error_code 152 Parameter Error`。
    async fn search(&self, keyword: &str) -> Result<SearchResult> {
        let _ = keyword;
        Err(CloudError::unsupported("搜索"))
    }

    /// 歌手的歌曲
    async fn get_singer_music(&self, singer_id: &str) -> Result<Vec<Music>> {
        let _ = singer_id;
        Err(CloudError::unsupported("歌手歌曲"))
    }

    /// 歌手的专辑
    async fn get_singer_albums(&self, singer_id: &str) -> Result<Vec<Album>> {
        let _ = singer_id;
        Err(CloudError::unsupported("歌手专辑"))
    }

    /// 歌手详情
    async fn get_singer_detail(&self, singer_id: &str) -> Result<Singer> {
        let _ = singer_id;
        Err(CloudError::unsupported("歌手详情"))
    }

    /// 专辑内的歌曲
    async fn get_album_music(&self, album_id: &str) -> Result<Vec<Music>> {
        let _ = album_id;
        Err(CloudError::unsupported("专辑歌曲"))
    }

    /// 专辑详情
    async fn get_album_detail(&self, album_id: &str) -> Result<Album> {
        let _ = album_id;
        Err(CloudError::unsupported("专辑详情"))
    }

    /// 批量取歌曲详情
    ///
    /// 歌单里只存了 ID 时用它补全展示信息。
    async fn get_musics_details(&self, ids: &[String]) -> Result<Vec<Music>> {
        let _ = ids;
        Err(CloudError::unsupported("歌曲详情"))
    }

    // ========================================================
    //  播放
    // ========================================================

    /// 取播放地址
    ///
    /// `quality`：0 标准 / 1 高品质 / 2 无损 —— 各源自己映射到上游的取值。
    /// 返回空串表示拿不到（无版权 / 需 VIP / 未登录）。
    async fn get_music_url(&self, music_id: &str, quality: u32) -> Result<String> {
        let _ = (music_id, quality);
        Err(CloudError::unsupported("播放地址"))
    }

    /// 取歌词（LRC 文本，可能含逐字时间轴）
    async fn get_lyric(&self, music_id: &str) -> Result<String> {
        let _ = music_id;
        Err(CloudError::unsupported("歌词"))
    }
}
