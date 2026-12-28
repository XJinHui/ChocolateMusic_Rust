//! [`CloudService`] 的 Navidrome 实现
//!
//! 逐方法对照 Dart 的 `Navidrome.dart`。端点与取值路径：
//!
//! | 方法 | 端点 | 取值路径 |
//! | --- | --- | --- |
//! | `login` | `/ping.view` | `status` |
//! | `get_playlists` | `/getPlaylists.view` + 逐个 `/getPlaylist.view` | `playlists.playlist[]` / `playlist.*` |
//! | `get_playlist_music` | `/getStarred2.view` 或 `/getPlaylist.view` | `starred2.song[]` / `playlist.entry[]` |
//! | `get_recommend_musics` | `/getRandomSongs.view` | `randomSongs.song[]` |
//! | `get_recommend_singers` | `/getArtists.view` | `artists.index[].artist[]` |
//! | `get_recommend_albums` | `/getAlbumList2.view?type=random` | `albumList2.album[]` |
//! | `search` | `/search3.view` | `searchResult3.{song,artist,album}[]` |
//! | `get_singer_music` / `get_singer_albums` | `/getArtist.view` + `/getAlbum.view` | `artist.album[]` / `album.song[]` |
//! | `get_musics_details` | `/getSong.view` | `song.*` |
//! | `get_lyric` | `/getLyricsBySongId.view` | `lyricsList.structuredLyrics[0].line[]` |
//!
//! 没覆盖的（走 trait 默认的 [`CloudError::Unsupported`]）对应 Dart 里的空实现
//! `{}`：`getRecommendPlaylists` / `getSingerDetails` / `getAlbumDetails`。
//! `get_album_music` 是例外 —— Dart 实现了 `getAlbumMusic`（`/getAlbum.view`），
//! 且 `getSingerMusic` 依赖它，所以这里也覆盖（否则专辑页会对 Navidrome 失效）。

use async_trait::async_trait;
use serde_json::Value;

use chocolate_core::{
    Album, CloudError, CloudService, Music, Playlist, Result, SearchResult, Singer,
};

use crate::client::Client;
use crate::parse::{
    album_list, format_lyric, id_of, index_singer_list, list_of, music_list, parse_music,
    parse_playlist, singer_list, starred_playlist, starred_song_ids,
};
use crate::SubsonicConfig;

/// Navidrome 的客户端实例
///
/// 持有连接池、当前凭据，以及「我喜欢」的本地缓存。
pub struct SubsonicService {
    client: Client,

    /// 「我喜欢」歌单 ID（Subsonic 固定为 `starred`）
    collection_list_id: String,
    /// 已收藏歌曲的 ID
    collection_ids: Vec<String>,
}

impl SubsonicService {
    /// 空配置的服务 —— 凭据由 [`Self::set_account`] 灌入
    pub fn new() -> Self {
        Self {
            client: Client::new(SubsonicConfig::default()),
            collection_list_id: crate::STARRED.to_string(),
            collection_ids: Vec::new(),
        }
    }

    /// 设置当前账号的凭据
    ///
    /// 由账号层在登录 / 切换账号时调用（对应 Dart `login()` 里的 `this.params = …`）。
    /// 换账号时清掉收藏缓存，否则会显示上一个账号的收藏状态。
    pub fn set_account(&mut self, config: SubsonicConfig) {
        self.client.set_config(config);
        self.collection_ids.clear();
    }

    // ========================================================
    //  内部
    // ========================================================

    /// 专辑内的歌曲（`/getAlbum.view`，对应 Dart `getAlbumMusic`）
    async fn album_music(&self, album_id: &str) -> Result<Vec<Music>> {
        let r = self
            .client
            .get("getAlbum.view", &[("id", album_id)])
            .await?;

        Ok(music_list(
            r.pointer("/album/song"),
            self.client.config(),
        ))
    }

    /// 「我喜欢」里带封面的歌曲 ID（对应 Dart `getCollectionList`）
    async fn fetch_starred_ids(&self) -> Result<Vec<String>> {
        let r = self.client.get("getStarred2.view", &[]).await?;
        Ok(starred_song_ids(r.pointer("/starred2/song")))
    }

    /// 歌单详情（对应 Dart `getPlaylistDetails`）
    ///
    /// 返回 `Ok(None)` 表示响应里没有可用的歌单对象（Dart 返回 `null`）。
    async fn playlist_details(&self, list_id: &str) -> Result<Option<Playlist>> {
        if list_id == crate::STARRED {
            let r = self.client.get("getStarred2.view", &[]).await?;
            return Ok(Some(starred_playlist(
                r.pointer("/starred2/song"),
                self.client.config(),
            )));
        }

        let r = self
            .client
            .get("getPlaylist.view", &[("id", list_id)])
            .await?;

        match r.get("playlist") {
            Some(p) if p.is_object() => {
                Ok(Some(parse_playlist(p, list_id, self.client.config())))
            }
            _ => Ok(None),
        }
    }
}

// ============================================================
//  CloudService
// ============================================================

#[async_trait]
impl CloudService for SubsonicService {
    fn source_name(&self) -> &'static str {
        "Navidrome"
    }

    async fn login(&mut self) -> Result<bool> {
        // 没有配置（未登录 / 未灌凭据）直接判否
        if self.client.config().url.is_empty() || self.client.config().user.is_empty() {
            return Ok(false);
        }

        // Subsonic 没有登录接口，拿凭据打一次 `/ping.view`
        match self.client.get("ping.view", &[]).await {
            Ok(_) => Ok(true),
            // 上游以 `status: failed` 拒绝凭据 —— 视为「未登录」，不抛错
            Err(CloudError::Api { .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn favorite_playlist_id(&self) -> String {
        self.collection_list_id.clone()
    }

    fn favorite_ids(&self) -> Vec<String> {
        self.collection_ids.clone()
    }

    // ---------- 歌单 ----------

    async fn get_playlists(&mut self) -> Result<Vec<Playlist>> {
        let r = self.client.get("getPlaylists.view", &[]).await?;

        // 「我喜欢」永远排第一（Dart 的 `playlistIds = ['starred', …]`）
        let mut list_ids = vec![crate::STARRED.to_string()];
        list_ids.extend(
            list_of(r.pointer("/playlists/playlist"))
                .into_iter()
                .map(|p| id_of(p.get("id"))),
        );

        // ⚠️ **并发扇出**，对应 Dart 的
        //    `Future.wait(playlistIds.map((id) => getPlaylistDetails(id)))`。
        //    串行的话 N 个歌单就是 N 次串行往返 —— 30 个歌单的账号启动会明显变慢。
        let results =
            futures::future::join_all(list_ids.iter().map(|id| self.playlist_details(id))).await;

        let mut playlists = Vec::new();
        for (id, r) in list_ids.iter().zip(results) {
            match r {
                Ok(Some(p)) => playlists.push(p),
                Ok(None) => {}
                // 单个歌单详情失败不该让整个列表失败（Dart 也是逐个 try/catch）
                Err(e) => eprintln!("[subsonic] 歌单 {id} 详情失败（跳过）: {e}"),
            }
        }

        // 顺带刷新「我喜欢」的歌曲 ID —— 收藏状态要靠它。失败不影响歌单列表。
        match self.fetch_starred_ids().await {
            Ok(ids) => self.collection_ids = ids,
            Err(e) => eprintln!("[subsonic] 拉取收藏歌曲失败（不影响歌单列表）: {e}"),
        }

        Ok(playlists)
    }

    async fn get_playlist_music(&self, list_id: &str) -> Result<Vec<Music>> {
        if list_id == crate::STARRED {
            let r = self.client.get("getStarred2.view", &[]).await?;
            Ok(music_list(r.pointer("/starred2/song"), self.client.config()))
        } else {
            let r = self
                .client
                .get("getPlaylist.view", &[("id", list_id)])
                .await?;
            Ok(music_list(r.pointer("/playlist/entry"), self.client.config()))
        }
    }

    async fn create_playlist(&mut self, name: &str) -> Result<bool> {
        self.client
            .get("createPlaylist.view", &[("name", name)])
            .await?;
        Ok(true)
    }

    async fn delete_playlist(&mut self, list_id: &str) -> Result<bool> {
        // 「我喜欢」是订阅视图，删不掉（与 Dart 一致的拒绝）
        if list_id == crate::STARRED {
            return Ok(false);
        }

        self.client
            .get("deletePlaylist.view", &[("id", list_id)])
            .await?;
        Ok(true)
    }

    async fn add_music_to_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        // 已在歌单里就不再重复加（与 Dart 一致：先查一次）
        if self
            .get_playlist_music(list_id)
            .await?
            .iter()
            .any(|m| m.id == music_id)
        {
            return Ok(true);
        }

        if list_id == crate::STARRED {
            self.client.get("star.view", &[("id", music_id)]).await?;
            if !self.collection_ids.iter().any(|i| i == music_id) {
                self.collection_ids.push(music_id.to_string());
            }
        } else {
            self.client
                .get(
                    "updatePlaylist.view",
                    &[("playlistId", list_id), ("songIdToAdd", music_id)],
                )
                .await?;
        }

        Ok(true)
    }

    async fn delete_music_from_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        if list_id == crate::STARRED {
            self.client.get("unstar.view", &[("id", music_id)]).await?;
            self.collection_ids.retain(|i| i != music_id);
            return Ok(true);
        }

        // ⚠️ `songIndexToRemove` 要的是**歌单内的下标**，不是歌曲 ID。
        //
        // Flutter 版把 `musicId` 直接传了进去（`Navidrome.dart:1038`），对严格的
        // 服务器会失败、对宽松的会删错歌。这里修正为「先取歌单，按 ID 找下标」。
        let Some(index) = self
            .get_playlist_music(list_id)
            .await?
            .iter()
            .position(|m| m.id == music_id)
        else {
            // 歌本来就不在歌单里 —— 目标已达成，不算失败
            return Ok(false);
        };

        let index = index.to_string();
        self.client
            .get(
                "updatePlaylist.view",
                &[
                    ("playlistId", list_id),
                    ("songIndexToRemove", index.as_str()),
                ],
            )
            .await?;

        Ok(true)
    }

    // ---------- 推荐 ----------

    async fn get_recommend_musics(&self, num: usize) -> Result<Vec<Music>> {
        let size = num.to_string();
        let r = self
            .client
            .get("getRandomSongs.view", &[("size", &size)])
            .await?;

        Ok(music_list(
            r.pointer("/randomSongs/song"),
            self.client.config(),
        ))
    }

    async fn get_recommend_singers(&self, num: usize) -> Result<Vec<Singer>> {
        let r = self.client.get("getArtists.view", &[]).await?;

        let mut singers = index_singer_list(r.pointer("/artists/index"), self.client.config());

        // 打散后取前 num 个（与 Dart `…shuffle()` 一致）
        use rand::seq::SliceRandom;
        singers.shuffle(&mut rand::thread_rng());
        singers.truncate(num);

        Ok(singers)
    }

    async fn get_recommend_albums(&self, num: usize) -> Result<Vec<Album>> {
        let size = num.to_string();
        let r = self
            .client
            .get("getAlbumList2.view", &[("type", "random"), ("size", &size)])
            .await?;

        Ok(album_list(
            r.pointer("/albumList2/album"),
            self.client.config(),
        ))
    }

    // ---------- 搜索与详情 ----------

    async fn search(&self, keyword: &str) -> Result<SearchResult> {
        // ⚠️ 显式传三个 `*Count`：Subsonic 规范里它们有默认值（各 20），
        // 但**不能指望每个服务端都实现了默认值** —— 不传的话有的服务端
        // 会把对应的那一类结果整个省掉（表现是「搜索页只有歌手，没有专辑和歌曲」）。
        let r = self
            .client
            .get(
                "search3.view",
                &[
                    ("query", keyword),
                    ("songCount", "50"),
                    ("albumCount", "50"),
                    ("artistCount", "50"),
                ],
            )
            .await?;

        let cfg = self.client.config();

        Ok(SearchResult {
            music: music_list(r.pointer("/searchResult3/song"), cfg),
            singer: singer_list(r.pointer("/searchResult3/artist"), cfg),
            album: album_list(r.pointer("/searchResult3/album"), cfg),
        })
    }

    async fn get_singer_music(&self, singer_id: &str) -> Result<Vec<Music>> {
        // 先拿专辑，再逐个拉歌曲（对应 Dart `getSingerMusic`）
        let albums = self.get_singer_albums(singer_id).await?;

        let mut musics = Vec::new();
        // 并发（对应 Dart `Future.wait(albums.map((item) => getAlbumMusic(...)))`），
        // 但单个专辑失败仍然整体失败 —— 与 `Future.wait` 的语义一致
        let results = futures::future::join_all(
            albums.iter().map(|a| self.album_music(&a.album_id)),
        )
        .await;

        for r in results {
            musics.extend(r?);
        }

        Ok(musics)
    }

    async fn get_singer_albums(&self, singer_id: &str) -> Result<Vec<Album>> {
        let r = self
            .client
            .get("getArtist.view", &[("id", singer_id)])
            .await?;

        Ok(album_list(
            r.pointer("/artist/album"),
            self.client.config(),
        ))
    }

    async fn get_album_music(&self, album_id: &str) -> Result<Vec<Music>> {
        self.album_music(album_id).await
    }

    async fn get_musics_details(&self, ids: &[String]) -> Result<Vec<Music>> {
        // 查询参数要先落到一个能活到 `await` 之后的容器里 ——
        // `client.get` 返回的 future 借用了那个切片，写在闭包里临时数组会先被丢掉。
        let params: Vec<Vec<(&str, &str)>> = ids
            .iter()
            .map(|id| vec![("id", id.as_str())])
            .collect();

        // 并发（对应 Dart `Future.wait(musicIds.map((id) => getMusicDetails(id)))`）
        let results = futures::future::join_all(
            params.iter().map(|p| self.client.get("getSong.view", p)),
        )
        .await;

        let mut musics = Vec::new();
        for r in results {
            let r = r?;
            if let Some(song) = r.get("song").filter(|s| s.is_object()) {
                musics.push(parse_music(song, self.client.config()));
            }
        }

        Ok(musics)
    }

    // ---------- 播放 ----------

    async fn get_music_url(&self, music_id: &str, quality: u32) -> Result<String> {
        // 音质 → maxBitRate，与 Dart `chooseMusicQuality` 一致：0→128 / 1→320 / 其余不限制
        let bitrate = match quality {
            0 => "128",
            1 => "320",
            _ => "",
        };

        Ok(self.client.config().stream_url(music_id, bitrate))
    }

    async fn get_lyric(&self, music_id: &str) -> Result<String> {
        let r = self
            .client
            .get("getLyricsBySongId.view", &[("id", music_id)])
            .await?;

        // 没有结构化歌词（无歌词 / 老服务器）不算错误，返回空串
        let lines = r
            .pointer("/lyricsList/structuredLyrics")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|first| first.get("line"));

        Ok(format_lyric(lines))
    }
}
