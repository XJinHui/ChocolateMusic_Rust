//! 酷狗音乐源适配器
//!
//! 把 `kugou::KuGouClient` 包装成 [`CloudService`]，并在这一层做两件事：
//!
//! 1. **单位换算** —— 上游 `Duration` 是**秒**，模型统一用**毫秒**；
//! 2. **错误归一** —— `kugou::Error` → [`CloudError`]。

use async_trait::async_trait;
use chocolate_core::{CloudError, CloudService, Result};

use chocolate_core::{Album, Music, Playlist, SearchResult, Singer};

/// 酷狗音乐源
pub struct KugouService {
    client: kugou::KuGouClient,
}

impl KugouService {
    pub fn new(client: kugou::KuGouClient) -> Self {
        Self { client }
    }

    /// 底层客户端 —— **逃生口**
    ///
    /// 扫码登录、短信验证码、领取 VIP 这些是酷狗独有的能力，不在
    /// [`CloudService`] 的统一接口里（硬塞进去只会得到一堆 `Unsupported`）。
    /// 需要它们的命令从这里拿底层客户端。
    // 登录命令尚未实现（Phase 4 配合登录界面）
    #[allow(dead_code)]
    pub fn client(&self) -> &kugou::KuGouClient {
        &self.client
    }

    /// 可变访问底层客户端（同上，逃生口）
    pub fn client_mut(&mut self) -> &mut kugou::KuGouClient {
        &mut self.client
    }

    /// 续一次 token，返回刷新后的账号信息
    ///
    /// 对应 Dart `KuGou.login()` **末尾**那句 `this.refreshToken()` ——
    /// 每次登录成功都会跑一次，把新的 `token` / `t_expire_time` 写回账号。
    /// 不续的话 `t_expire_time` 会一直停在登录那一刻，到期后用户被迫重登。
    ///
    /// 失败返回 `None`（网络抖动 / 风控），调用方保持原样 —— token 本身是好的，
    /// 只是过期时间没更新。
    pub async fn refresh_login_token(&mut self) -> Option<kugou::LoginResult> {
        match self.client.refresh_token().await {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("[kugou] 续期 token 失败（保持原凭据）：{e}");
                None
            }
        }
    }

    /// 确保拿到 `dfid`，没有就注册一次
    ///
    /// ⚠️ 上游这个接口**偶尔会返回 `data: []`**（实测复现过一次，隔一会儿重试就好）。
    /// 不重试的话，首次启动会卡在「没有 dfid」，之后所有接口都被风控拦 ——
    /// 而且下次启动才会再试，用户看到的是「一直没反应」。
    pub async fn ensure_device(&mut self) -> Result<()> {
        if self.client.has_dfid() {
            return Ok(());
        }

        let mut last: Option<kugou::Error> = None;

        for attempt in 1..=2 {
            match self.client.register_device().await {
                Ok(dfid) => {
                    println!(
                        "[kugou] 设备注册完成（dfid 长度 {}，第 {attempt} 次尝试）",
                        dfid.len()
                    );
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("[kugou] 设备注册第 {attempt} 次失败：{e}");
                    last = Some(e);
                }
            }
        }

        Err(err(last.expect("循环至少跑一次，失败时一定有值")))
    }
}

// ============================================================
//  类型转换
// ============================================================

/// ⚠️ `time` 由**秒**换算成**毫秒** —— 这是本层唯一的单位转换点
fn music(m: kugou::Music) -> Music {
    Music {
        id: m.id,
        name: m.name,
        singer: m.singer,
        singer_id: m.singer_id,
        album: m.album,
        album_id: m.album_id,
        time: m.time.saturating_mul(1000),
        cover: m.cover,
    }
}

fn singer(s: kugou::Singer) -> Singer {
    Singer {
        singer: s.singer,
        singer_id: s.singer_id,
        cover: s.cover,
        audio_count: s.audio_count,
        album_count: s.album_count,
    }
}

fn album(a: kugou::Album) -> Album {
    Album {
        album: a.album,
        album_id: a.album_id,
        singer: a.singer,
        cover: a.cover,
        audio_count: a.audio_count,
    }
}

fn playlist(p: kugou::Playlist) -> Playlist {
    Playlist {
        name: p.name,
        list_id: p.list_id,
        // 酷狗区分读写 ID：读用 global_collection_id，写用数字 listid
        numeric_id: p.numeric_id,
        audio_count: p.audio_count,
        cover: p.cover,
    }
}

fn err(e: kugou::Error) -> CloudError {
    use kugou::Error as E;
    match e {
        E::Api {
            message,
            code,
            status,
            body,
        } => CloudError::Api {
            message,
            code,
            status,
            body,
        },
        E::Http(s) => CloudError::Http(s),
        E::Json(s) => CloudError::Json(s),
        E::Crypto(s) => CloudError::Crypto(s),
        E::Io(s) => CloudError::Io(s),
        E::Invalid(s) => CloudError::Invalid(s),
        E::NotLoggedIn => CloudError::NotLoggedIn,
    }
}

// ============================================================
//  CloudService
// ============================================================

#[async_trait]
impl CloudService for KugouService {
    fn source_name(&self) -> &'static str {
        "酷狗音乐"
    }

    async fn prepare(&mut self) -> Result<()> {
        // 首次使用必须先拿 dfid，否则取 URL / 搜索等接口会被风控拦。
        // 注册结果写进身份文件，后续启动直接复用。
        self.ensure_device().await
    }

    // ---------- 账号 ----------

    async fn login(&mut self) -> Result<bool> {
        // `with_identity_file` 已经把身份文件里的凭据读进来了。
        //
        // ⚠️ 这里**只判断凭据是否存在**，不做 token 刷新 —— 刷新要发请求，
        //    失败原因很多（网络 / 风控），不适合藏在「是否登录」这个判断里。
        //
        // ⚠️ 也别在这里加 `t_expire_time` 过期判断：这个服务拿不到账号数据
        //    （凭据在身份文件里，过期时间在 `accountData.json` 里）。
        //    过期判断 + 续期统一走 `CloudState::login_active`。
        Ok(self.client.is_logged_in())
    }

    fn favorite_playlist_id(&self) -> String {
        self.client.favorite_playlist_id()
    }

    fn favorite_ids(&self) -> Vec<String> {
        self.client.favorite_hashes()
    }

    // ---------- 歌单 ----------

    async fn get_playlists(&mut self) -> Result<Vec<Playlist>> {
        let list = self.client.get_playlists().await.map_err(err)?;

        // 顺带把收藏歌单的 hash 拉出来 —— 歌曲列表靠它显示红心。
        //
        // ⚠️ 不拉的话 `favorite_ids()` **永远是空数组**，红心永远是空心、
        //    右键菜单永远显示「收藏」。「我喜欢」那个导航项也不会有内容。
        //    失败不影响歌单列表本身，所以只记日志。
        if self.client.favorite_hashes().is_empty()
            && !self.client.favorite_playlist_id().is_empty()
            && let Err(e) = self.client.get_collection_hashes().await
        {
            eprintln!("[kugou] 拉取收藏歌曲失败（不影响歌单列表）: {e}");
        }

        Ok(list.into_iter().map(playlist).collect())
    }

    async fn get_playlist_music(&self, list_id: &str) -> Result<Vec<Music>> {
        let list = self.client.get_playlist_music(list_id).await.map_err(err)?;
        Ok(list.into_iter().map(music).collect())
    }

    async fn create_playlist(&mut self, name: &str) -> Result<bool> {
        self.client.create_playlist(name).await.map_err(err)?;
        Ok(true)
    }

    async fn delete_playlist(&mut self, list_id: &str) -> Result<bool> {
        self.client.delete_playlist(list_id).await.map_err(err)?;
        Ok(true)
    }

    async fn add_music_to_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        self.client
            .add_music_to_playlist(list_id, music_id)
            .await
            .map_err(err)?;
        Ok(true)
    }

    async fn delete_music_from_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        self.client
            .delete_music_from_playlist(list_id, music_id)
            .await
            .map_err(err)?;
        Ok(true)
    }

    // ---------- 推荐 ----------

    async fn get_recommend_musics(&self, num: usize) -> Result<Vec<Music>> {
        let list = self.client.get_recommend_musics(num).await.map_err(err)?;
        Ok(list.into_iter().map(music).collect())
    }

    async fn get_recommend_singers(&self, num: usize) -> Result<Vec<Singer>> {
        let list = self.client.get_recommend_singers(num).await.map_err(err)?;
        Ok(list.into_iter().map(singer).collect())
    }

    async fn get_recommend_playlists(&self, num: usize) -> Result<Vec<Playlist>> {
        let list = self
            .client
            .get_recommend_playlists(num)
            .await
            .map_err(err)?;
        Ok(list.into_iter().map(playlist).collect())
    }

    // ---------- 搜索与详情 ----------

    async fn search(&self, keyword: &str) -> Result<SearchResult> {
        let r = self
            .client
            .search_with_details(keyword)
            .await
            .map_err(err)?;
        Ok(SearchResult {
            music: r.music.into_iter().map(music).collect(),
            singer: r.singer.into_iter().map(singer).collect(),
            album: r.album.into_iter().map(album).collect(),
        })
    }

    async fn get_singer_music(&self, singer_id: &str) -> Result<Vec<Music>> {
        let list = self.client.get_singer_music(singer_id).await.map_err(err)?;
        Ok(list.into_iter().map(music).collect())
    }

    async fn get_singer_albums(&self, singer_id: &str) -> Result<Vec<Album>> {
        let list = self
            .client
            .get_singer_albums(singer_id)
            .await
            .map_err(err)?;
        Ok(list.into_iter().map(album).collect())
    }

    async fn get_singer_detail(&self, singer_id: &str) -> Result<Singer> {
        let s = self
            .client
            .get_singer_detail(singer_id)
            .await
            .map_err(err)?;
        Ok(singer(s))
    }

    async fn get_album_music(&self, album_id: &str) -> Result<Vec<Music>> {
        let list = self.client.get_album_music(album_id).await.map_err(err)?;
        Ok(list.into_iter().map(music).collect())
    }

    async fn get_album_detail(&self, album_id: &str) -> Result<Album> {
        let a = self.client.get_album_detail(album_id).await.map_err(err)?;
        Ok(album(a))
    }

    async fn get_musics_details(&self, ids: &[String]) -> Result<Vec<Music>> {
        let list = self.client.get_musics_details(ids).await.map_err(err)?;
        Ok(list.into_iter().map(music).collect())
    }

    // ---------- 播放 ----------

    async fn get_music_url(&self, music_id: &str, quality: u32) -> Result<String> {
        self.client
            .choose_music_quality(music_id, quality as usize)
            .await
            .map_err(err)
    }

    async fn get_lyric(&self, music_id: &str) -> Result<String> {
        self.client.get_lyric(music_id).await.map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 上游给的是**秒**，模型要**毫秒** —— 这是最容易静默错 1000 倍的地方
    #[test]
    fn converts_duration_seconds_to_milliseconds() {
        let m = music(kugou::Music {
            id: "h".into(),
            name: "海阔天空".into(),
            singer: "Beyond".into(),
            singer_id: "1".into(),
            album: "乐与怒".into(),
            album_id: "2".into(),
            time: 232,
            cover: "c".into(),
        });

        assert_eq!(m.time, 232_000);
    }

    #[test]
    fn maps_kugou_error_variants() {
        let e = err(kugou::Error::NotLoggedIn);
        assert!(matches!(e, CloudError::NotLoggedIn));

        let e = err(kugou::Error::Invalid("x".into()));
        assert!(matches!(e, CloudError::Invalid(ref s) if s == "x"));
    }

    /// 真机验证：跑通「注册设备 → 取推荐 → 单位正确」
    ///
    /// 需要联网，默认跳过：`cargo test -p chocolatemusic -- --ignored`
    #[tokio::test]
    #[ignore = "需要联网；用 cargo test -- --ignored 运行"]
    async fn live_recommend_round_trip() {
        let dir = std::env::temp_dir().join("chocolate_adapter_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = kugou::KuGouClient::with_identity_file(
            kugou::Platform::Lite,
            dir.join("kugou_identity.json"),
        );
        let mut svc = KugouService::new(client);

        svc.prepare().await.expect("设备注册应成功");

        let music = svc.get_recommend_musics(5).await.expect("取推荐应成功");
        assert!(!music.is_empty(), "推荐歌曲不应为空");

        // 单位必须是毫秒：一首歌不可能只有几十毫秒
        for m in &music {
            assert!(
                m.time == 0 || m.time > 10_000,
                "时长看起来不是毫秒: {} - {} = {}",
                m.singer,
                m.name,
                m.time
            );
        }

        let singers = svc
            .get_recommend_singers(5)
            .await
            .expect("取推荐歌手应成功");
        assert!(!singers.is_empty());

        // 酷狗没有推荐专辑，应返回 Unsupported 而不是崩
        assert!(matches!(
            svc.get_recommend_albums(5).await,
            Err(CloudError::Unsupported(_))
        ));
    }

    /// 真机验证：歌手页的歌曲列表**带不带专辑与时长**
    ///
    /// 歌手页、歌单页、专辑页都走 `get_musics_details`（`/privilege/lite`
    /// 批量取详情 + `/krm/audio` 补 ID）。这里用周杰伦（酷狗歌手 ID `3520`）
    /// 走一遍，把「专辑 / 时长」两列的真实取值打出来。
    ///
    /// 需要联网，默认跳过：`cargo test -p chocolatemusic -- --ignored`
    #[tokio::test]
    #[ignore = "需要联网；用 cargo test -- --ignored 运行"]
    async fn live_singer_music_fields() {
        let dir = std::env::temp_dir().join("chocolate_kugou_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = kugou::KuGouClient::with_identity_file(
            kugou::Platform::Lite,
            dir.join("kugou_identity.json"),
        );
        let mut svc = KugouService::new(client);
        svc.prepare().await.expect("设备注册应成功");

        let musics = svc
            .get_singer_music("3520")
            .await
            .expect("取歌手歌曲应成功");
        assert!(!musics.is_empty(), "周杰伦的歌曲列表不应为空");

        let missing_album = musics.iter().filter(|m| m.album.is_empty()).count();
        let missing_time = musics.iter().filter(|m| m.time == 0).count();
        let missing_cover = musics.iter().filter(|m| m.cover.is_empty()).count();

        println!(
            "歌手歌曲 {} 首：缺专辑 {} 首，缺时长 {} 首，缺封面 {} 首",
            musics.len(),
            missing_album,
            missing_time,
            missing_cover
        );
        for m in musics.iter().take(3) {
            println!(
                "  {} - {} | 专辑={:?} | {}ms",
                m.singer, m.name, m.album, m.time
            );
        }

        assert_eq!(missing_time, 0, "歌手页的歌曲不该缺时长");
    }
}
