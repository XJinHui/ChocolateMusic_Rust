//! 网易云音乐源适配器
//!
//! 把 `netease::NetEaseClient` 包装成 [`CloudService`]。
//!
//! # 解析在这一层做
//!
//! netease crate 的强类型方法返回 `ServerResponse { body: serde_json::Value }`
//! —— 就是上游的原始 JSON。解析逻辑从 Flutter 版的 `lib/Cloud/NetEaseCloud.dart`
//! 移植过来，字段路径逐一对照：
//!
//! | 端点 | 取值路径 |
//! | --- | --- |
//! | `/song/detail` | `songs[]` → `id` / `name` / `ar[].name` / `al.*` / `dt` |
//! | `/user/playlist` | `playlist[]` → `id` / `name` / `trackCount` / `coverImgUrl` |
//! | `/artist/album` | `hotAlbums[]` + `artist.name` |
//! | `/artist/detail` | `data.artist` → `cover`（注意不是 `picUrl`） |
//! | `/top/artists` | `artists[]` → `musicSize` / `albumSize` |
//!
//! # ⚠️ 已知能力缺口
//!
//! **音质设置对网易云不生效。** crate 的注释里写明了：上游 `song_url.js`
//! 只读 `br`，完全忽略客户端传的 `level`，所以原实现「音质不可控」。
//! 这里沿用**取最高码率**（`br = 0` → `999000`）这个已验证的行为，
//! 而不是猜一个 br 映射 —— 猜错会导致明明有版权却拿不到地址。

use std::collections::HashMap;

use async_trait::async_trait;
use serde_json::Value;

use chocolate_core::{
    Album, CloudError, CloudService, Music, Playlist, Result, SearchResult, Singer,
};

/// 封面尺寸（与原实现一致）
const COVER_SIZE: &str = "500";

pub struct NeteaseService {
    client: netease::NetEaseClient,

    /// 当前账号的 Cookie（网易云是 Cookie 认证）
    cookie: String,
    /// 当前账号的 userid（取「我的歌单」要用）
    userid: String,

    /// 「我喜欢」歌单的 ID
    collection_list_id: String,
    /// 已收藏歌曲的 ID
    collection_ids: Vec<String>,

    /// 某个 VIP 账号的 Cookie（对应 Dart 的 `vipCookies`）
    ///
    /// ⚠️ Dart 拿它决定取歌地址走哪条路（`chooseMusicQuality`：有 VIP 走
    /// `getMusicUrl`，否则走 `getMatchtMusicUrl`）。但两条路打的是**同一个**
    /// 服务端路由 —— crate 的注释写明「客户端传的 `level` / `unblock` 被服务端
    /// **完全忽略**」—— 所以它在本项目里**不改变任何行为**，只为与 Dart 的状态一致。
    vip_cookie: Option<String>,
}

impl NeteaseService {
    pub fn new(client: netease::NetEaseClient) -> Self {
        Self {
            client,
            cookie: String::new(),
            userid: String::new(),
            collection_list_id: String::new(),
            collection_ids: Vec::new(),
            vip_cookie: None,
        }
    }

    /// 找出一个 VIP 账号并记下它的 Cookie（对应 Dart 的 `getVipCookie()`）
    ///
    /// 逐个账号问 `/vip/info?uid=`，第一个 `redVipAnnualCount != -1` 的就是 VIP
    /// （Dart 的判据：`== -1` 表示不是 VIP）。找到就记下来并返回。
    ///
    /// `accounts` 是 `(cookie, userid)` 列表 —— 由账号层提供，服务自己不知道
    /// 有哪些账号。网络失败**不算错**：拿不到就保持原样。
    pub async fn refresh_vip_cookie(&mut self, accounts: &[(String, String)]) -> Option<String> {
        for (cookie, userid) in accounts {
            if cookie.is_empty() || userid.is_empty() {
                continue;
            }

            let Ok(r) = self.client.vip_info(cookie, userid).await else {
                continue;
            };

            let annual = r
                .body
                .pointer("/data/redVipAnnualCount")
                .and_then(Value::as_i64)
                .unwrap_or(-1);

            if annual != -1 {
                self.vip_cookie = Some(cookie.clone());
                return self.vip_cookie.clone();
            }
        }

        None
    }

    /// 是否已经找到一个 VIP 账号（对应 Dart 的 `vipCookies != ''`）
    pub fn has_vip_cookie(&self) -> bool {
        self.vip_cookie.as_ref().is_some_and(|c| !c.is_empty())
    }

    /// 设置当前账号的凭据
    ///
    /// 由账号层在登录 / 切换账号时调用。
    /// 首次使用前补齐两个服务端下发的身份令牌（`MUSIC_A` / `NMTID`）
    ///
    /// ⚠️ **不调它的话，登录与写操作会被网易云风控拦成 `-462`**
    /// （「请完成验证操作」），客户端拿这个错误码没有任何办法 ——
    /// 必须让请求本身带上那两个令牌。crate 里 `bootstrap` 的注释写得很清楚：
    ///
    /// | 令牌 | 缺了会怎样 |
    /// | --- | --- |
    /// | `MUSIC_A` | `/login/qr/check` → `-462` |
    /// | `NMTID` | `/login/cellphone` → `-462` |
    ///
    /// 两个令牌都存在身份文件里时**一次网络请求都不发**，所以放在
    /// `prepare()`（每条命令都会调）里是安全的。
    pub async fn bootstrap(&mut self) -> Vec<String> {
        self.client.bootstrap().await
    }

    pub fn set_account(&mut self, cookie: String, userid: String) {
        self.cookie = cookie;
        self.userid = userid;
    }

    /// 续一次 Cookie，返回新的 Cookie 串
    ///
    /// 对应 Dart `NetEaseCloud.refreshToken()` → `/login/refresh`：把响应里的
    /// Cookie 写回账号。Dart 在**每次 `login()` 成功之后**都会调一次，而
    /// `login()` 每次启动都会跑 —— 所以用户永远碰不到 Cookie 过期。
    ///
    /// ⚠️ Dart 只在 `loginType == 1`（手机登录）时调：扫码登录的 Cookie 是
    /// 长效的，不需要续。判据由调用方给（见 `CloudState::login_active`）。
    ///
    /// 失败返回 `None`（网络抖动 / 风控），调用方保持原样。
    pub async fn refresh_login_cookie(&mut self) -> Option<String> {
        if self.cookie.is_empty() {
            return None;
        }

        let r = match self.client.login_refresh(&self.cookie).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[netease] 续期 cookie 失败（保持原凭据）：{e}");
                return None;
            }
        };

        // 与扫码 / 短信登录两条路径取法一致（`commands/login.rs` 也是这么拼的）
        let cookie = r.cookies.join("; ");
        if cookie.trim().is_empty() {
            eprintln!("[netease] 续期 cookie 返回空，保持原值");
            return None;
        }

        self.cookie = cookie.clone();
        Some(cookie)
    }

    /// 底层客户端（逃生口：扫码登录、广告免费听等网易云专属能力）
    #[allow(dead_code)]
    pub fn client_mut(&mut self) -> &mut netease::NetEaseClient {
        &mut self.client
    }

    /// 领一轮免费试听时长（对应 Dart `getFreeDuration()` 的一次循环体）
    ///
    /// 三步：`/ad/get` 拿广告 → `/ad/listening/rights/gain` 领取 →
    /// `/ad/listening/rights` 查剩余。返回剩余毫秒数（拿不到就是 0）。
    ///
    /// ⚠️ **只做一轮**。Dart 那边是个 `while (true)` 的无限循环、每轮之间
    /// `sleep 15s`，而且是 fire-and-forget（不占锁）。这里不能照搬 ——
    /// 本方法会被 `cloud_claim_daily` 调用，而那条命令持有 `CloudState` 的锁，
    /// 在里面 sleep 会把**所有**命令堵死。循环交给前端按节奏调。
    ///
    /// 未登录 / 拿不到广告 id 时返回 `Ok(0)`，不当成错误 —— 免费时长是
    /// 锦上添花，失败不该让调用方弹错。
    pub async fn claim_free_listening(&self) -> Result<u64> {
        // ① 广告。响应被 crate 重建过：`{ code, ads, message, extra }`
        let raw = self
            .client
            .raw_request("/ad/get".into(), HashMap::new(), self.cookie.clone())
            .await
            .map_err(err)?;
        let ads: Value = serde_json::from_str(&raw).map_err(|e| CloudError::Json(e.to_string()))?;

        // ⚠️ Dart 读的是 `ads['400002_0']['id']`，不是 `extra.reqId`
        let req_uid = ads
            .pointer("/ads/400002_0/id")
            .map(|v| match v {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => String::new(),
            })
            .unwrap_or_default();

        if req_uid.is_empty() {
            return Ok(0);
        }

        // ② 领取
        let mut query = HashMap::new();
        query.insert("reqUid".to_string(), req_uid);
        self.client
            .raw_request(
                "/ad/listening/rights/gain".into(),
                query,
                self.cookie.clone(),
            )
            .await
            .map_err(err)?;

        // ③ 查剩余（毫秒）
        let raw = self
            .client
            .raw_request(
                "/ad/listening/rights".into(),
                HashMap::new(),
                self.cookie.clone(),
            )
            .await
            .map_err(err)?;
        let rights: Value =
            serde_json::from_str(&raw).map_err(|e| CloudError::Json(e.to_string()))?;

        Ok(rights
            .pointer("/data/rightsRemainingTime")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(0) as u64)
    }

    // ========================================================
    //  内部
    // ========================================================

    /// 校验响应的 `code`，非 200 视为上游失败
    ///
    /// 与 Dart 侧的 `response.data['code'] != 200` 判据一致。
    fn check(r: &netease::ServerResponse) -> Result<()> {
        check_code(&r.body)
    }

    /// 拉歌单列表，返回 `(是否为我喜欢, 歌单)`
    ///
    /// 网易云的「我喜欢」在歌单列表里是 `specialType == 5`（老账号可能没有这个字段，
    /// 名字形如 `<昵称>喜欢的音乐`，两者都认）。
    async fn raw_playlists(&self) -> Result<Vec<(bool, Playlist)>> {
        let r = self
            .client
            .user_playlist(&self.cookie, &self.userid, 300)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let list = r
            .body
            .get("playlist")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        Ok(list
            .iter()
            .map(|p| {
                let is_favorite = p.get("specialType").and_then(Value::as_i64) == Some(5)
                    || p.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.ends_with("喜欢的音乐"));

                let mut playlist = parse_playlist(p);

                // ⚠️ 把「我喜欢」的名字**统一掉**。
                //
                // 上游给的名字是「<昵称>喜欢的音乐」（比如「光珲喜欢的音乐」），
                // 而左侧导航项写的是「我喜欢」—— 不改的话点导航进歌单页，
                // 标题会是那个长名字，跟导航项对不上。
                //
                // Dart 那边也是这么改的：`NetEaseCloud.dart` 里
                // `if (i['name'] == this.userData.nickname + '喜欢的音乐') { name = '我喜欢'; }`。
                // 这里用 `is_favorite` 做判据，比 Dart 拼昵称更稳
                // （昵称里有特殊字符时 Dart 那个等值比较会失配）。
                //
                // ⚠️ 另外两个源也是「我喜欢」：Navidrome 直接写死
                //    （`crates/subsonic/src/parse.rs`），酷狗靠前缀匹配。
                if is_favorite {
                    playlist.name = "我喜欢".into();
                }

                (is_favorite, playlist)
            })
            .collect())
    }

    /// 拉「我喜欢」里的歌曲 ID
    async fn raw_collection_ids(&self) -> Result<Vec<String>> {
        let r = self
            .client
            .playlist_track_all(&self.cookie, &self.collection_list_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        Ok(r.body
            .get("songs")
            .and_then(Value::as_array)
            .map(|songs| songs.iter().map(|s| id_of(s.get("id"))).collect())
            .unwrap_or_default())
    }

    /// 从若干 ID 取完整歌曲信息（`/song/detail`）
    ///
    /// 网易云的模式是「先拿 ID 再补详情」，所以这是几乎所有列表接口的收尾。
    async fn details(&self, ids: &[String]) -> Result<Vec<Music>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let r = self
            .client
            .song_detail(&self.cookie, ids)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        Ok(r.body
            .get("songs")
            .and_then(Value::as_array)
            .map(|songs| songs.iter().map(parse_music).collect())
            .unwrap_or_default())
    }

    /// 打散后取前 `num` 个（与原实现的 `shuffle` 行为一致）
    fn shuffle_take(items: &[Value], num: usize) -> Vec<&Value> {
        use rand::seq::SliceRandom;

        let mut v: Vec<&Value> = items.iter().collect();
        v.shuffle(&mut rand::thread_rng());
        v.truncate(num);
        v
    }
}

// ============================================================
//  解析（纯函数，可单测）
// ============================================================

/// JSON 里的 ID 可能是数字也可能是字符串，统一取成 `String`
fn id_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn str_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

/// 音质档位 → 码率（bps）
///
/// 与 Dart `NetEaseCloud.chooseMusicQuality` 的
/// `['128000', '320000', '999000']` 逐值一致。
///
/// # ⚠️ 这里曾经传的是「档位名」而不是码率
///
/// 原实现传的是 `standard` / `exhigh` / `lossless`。但上游
/// `song_url.js` 只读 `br`（`parseInt(query.br || 999000)`）——
/// 档位名喂给 `parseInt` 得到 `NaN`，于是**永远走默认的 999000**，
/// 设置里的音质档位形同虚设。
///
/// Flutter 侧已改成传真实码率（`br=128000/320000/999000`），crate 的
/// `raw::dispatch` 也一直会把 `br` 转下去（`u32_or(query, "br", 999_000)`），
/// 所以只要这里给对值，整条链路就通了。
///
/// ⚠️ 档位 2 给的 `999000` 就是「不过滤，要账号权限内最好的」——
/// 与上游默认值相同，也就是改动前的行为。
fn quality_bitrate(quality: u32) -> u32 {
    match quality {
        0 => 128_000,
        1 => 320_000,
        _ => 999_000,
    }
}

fn int_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        // 有些端点把计数当字符串给
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

/// 附加封面尺寸参数（与原实现的 `getCover` 一致）
fn cover(url: &str, size: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    format!("{url}?param={size}y{size}")
}

/// 把 `artists[]` / `ar[]` 的歌手名用顿号连起来
fn join_artists(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.get("name").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("、")
        })
        .unwrap_or_default()
}

/// `/song/detail` 的一个 `songs[]` 元素
///
/// ⚠️ `dt` 已经是**毫秒**，与我们的模型一致，不需要换算（酷狗那边才是秒）。
fn parse_music(v: &Value) -> Music {
    let al = v.get("al");

    Music {
        id: id_of(v.get("id")),
        name: str_of(v.get("name")),
        singer: join_artists(v, "ar"),
        singer_id: v
            .get("ar")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .map(|a| id_of(a.get("id")))
            .unwrap_or_default(),
        album: al.map(|a| str_of(a.get("name"))).unwrap_or_default(),
        album_id: al.map(|a| id_of(a.get("id"))).unwrap_or_default(),
        time: int_of(v.get("dt")),
        cover: cover(
            &al.map(|a| str_of(a.get("picUrl"))).unwrap_or_default(),
            COVER_SIZE,
        ),
    }
}

/// `/user/playlist` 的一个 `playlist[]` 元素
///
/// ⚠️ 封面字段**两个接口不一样**：`/user/playlist` 与 `/playlist/detail` 用
/// `coverImgUrl`，而 `/recommend/resource`（推荐歌单）用 `picUrl`。
/// 只认前者的话推荐歌单全是白板（Dart 那边两个接口分别取的也是这两个字段）。
fn parse_playlist(v: &Value) -> Playlist {
    let raw = match str_of(v.get("coverImgUrl")) {
        s if !s.is_empty() => s,
        _ => str_of(v.get("picUrl")),
    };

    Playlist {
        name: str_of(v.get("name")),
        list_id: id_of(v.get("id")),
        // 网易云不区分读写 ID
        numeric_id: String::new(),
        audio_count: int_of(v.get("trackCount")),
        cover: cover(&raw, COVER_SIZE),
    }
}

/// `/top/artists` 的一个 `artists[]` 元素
fn parse_singer(v: &Value) -> Singer {
    Singer {
        singer: str_of(v.get("name")),
        singer_id: id_of(v.get("id")),
        cover: cover(&str_of(v.get("picUrl")), COVER_SIZE),
        audio_count: int_of(v.get("musicSize")),
        album_count: int_of(v.get("albumSize")),
    }
}

/// `/artist/detail` 的 `data.artist`
///
/// ⚠️ 这里的封面字段叫 `cover`，不是别处的 `picUrl`。
fn parse_singer_detail(v: &Value) -> Singer {
    Singer {
        singer: str_of(v.get("name")),
        singer_id: id_of(v.get("id")),
        cover: cover(&str_of(v.get("cover")), COVER_SIZE),
        audio_count: int_of(v.get("musicSize")),
        album_count: int_of(v.get("albumSize")),
    }
}

/// `/album` 与 `/artist/album` 的专辑元素（含 `picUrl`）
fn parse_album(v: &Value, fallback_singer: &str) -> Album {
    let singer = {
        let joined = join_artists(v, "artists");
        if joined.is_empty() {
            fallback_singer.to_string()
        } else {
            joined
        }
    };

    Album {
        album: str_of(v.get("name")),
        album_id: id_of(v.get("id")),
        singer,
        cover: cover(&str_of(v.get("picUrl")), COVER_SIZE),
        audio_count: int_of(v.get("size")),
    }
}

/// `code != 200` 即上游失败
///
/// ⚠️ **两种响应形态都要认**：
///
/// | 形态 | 出现在哪 |
/// | --- | --- |
/// | `{ code, ... }` | 大多数接口 |
/// | `{ status, body: { code } }` | 加了一层信封的接口，比如 `/playlist/tracks`（加歌 / 删歌） |
///
/// 只读顶层 `code` 的话，后者会拿到 `None` → 判成失败 —— 而**操作其实已经成功**。
/// 用户看到的是「添加失败」，重新打开却发现加进去了。
/// Dart 那边两种形态都判（`NetEaseCloud.dart:1399-1410`）。
fn check_code(body: &Value) -> Result<()> {
    let top = body.get("code").and_then(Value::as_i64);

    let ok = match top {
        Some(c) => c == 200,
        None => {
            let status = body.get("status").and_then(Value::as_i64);
            let inner = body.pointer("/body/code").and_then(Value::as_i64);
            status == Some(200) && inner == Some(200)
        }
    };

    if ok {
        return Ok(());
    }

    let message = body
        .get("message")
        .or_else(|| body.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("上游返回失败")
        .to_string();

    Err(CloudError::Api {
        message,
        code: top.or_else(|| body.pointer("/body/code").and_then(Value::as_i64)),
        status: 502,
        body: body.to_string(),
    })
}

fn err(e: netease::Error) -> CloudError {
    use netease::Error as E;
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
impl CloudService for NeteaseService {
    fn source_name(&self) -> &'static str {
        "网易云"
    }

    async fn login(&mut self) -> Result<bool> {
        if self.cookie.is_empty() {
            return Ok(false);
        }

        let r = self.client.login_status(&self.cookie).await.map_err(err)?;

        // `/login/status` 未登录时 `data.account` 为 null（code 仍可能是 200）
        Ok(r.body
            .pointer("/data/account")
            .map(|a| !a.is_null())
            .unwrap_or(false))
    }

    fn favorite_playlist_id(&self) -> String {
        self.collection_list_id.clone()
    }

    fn favorite_ids(&self) -> Vec<String> {
        self.collection_ids.clone()
    }

    // ---------- 歌单 ----------

    async fn prepare(&mut self) -> Result<()> {
        for note in self.bootstrap().await {
            println!("[netease] {note}");
        }
        Ok(())
    }

    async fn get_playlists(&mut self) -> Result<Vec<Playlist>> {
        let list = self.raw_playlists().await?;

        // 记下「我喜欢」的 ID，收藏功能要用
        if let Some((_, p)) = list.iter().find(|(fav, _)| *fav) {
            self.collection_list_id = p.list_id.clone();
        }

        // 顺带把收藏歌曲的 ID 拉出来 —— 歌曲列表要靠它显示收藏状态。
        // 失败不影响歌单列表本身，所以只记日志不抛错。
        if self.collection_ids.is_empty() && !self.collection_list_id.is_empty() {
            match self.raw_collection_ids().await {
                Ok(ids) => self.collection_ids = ids,
                Err(e) => eprintln!("[netease] 拉取收藏歌曲失败（不影响歌单列表）: {e}"),
            }
        }

        Ok(list.into_iter().map(|(_, p)| p).collect())
    }

    async fn get_playlist_music(&self, list_id: &str) -> Result<Vec<Music>> {
        let r = self
            .client
            .playlist_track_all(&self.cookie, list_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let ids: Vec<String> = r
            .body
            .get("songs")
            .and_then(Value::as_array)
            .map(|songs| songs.iter().map(|s| id_of(s.get("id"))).collect())
            .unwrap_or_default();

        self.details(&ids).await
    }

    async fn create_playlist(&mut self, name: &str) -> Result<bool> {
        let r = self
            .client
            .playlist_create(&self.cookie, name)
            .await
            .map_err(err)?;
        Self::check(&r)?;
        Ok(true)
    }

    async fn delete_playlist(&mut self, list_id: &str) -> Result<bool> {
        let r = self
            .client
            .playlist_delete(&self.cookie, list_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;
        Ok(true)
    }

    async fn add_music_to_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        let r = self
            .client
            .playlist_tracks(&self.cookie, "add", list_id, &[music_id.to_string()])
            .await
            .map_err(err)?;
        Self::check(&r)?;

        if list_id == self.collection_list_id && !self.collection_ids.iter().any(|i| i == music_id)
        {
            self.collection_ids.push(music_id.to_string());
        }
        Ok(true)
    }

    async fn delete_music_from_playlist(&mut self, list_id: &str, music_id: &str) -> Result<bool> {
        let r = self
            .client
            .playlist_tracks(&self.cookie, "del", list_id, &[music_id.to_string()])
            .await
            .map_err(err)?;
        Self::check(&r)?;

        if list_id == self.collection_list_id {
            self.collection_ids.retain(|i| i != music_id);
        }
        Ok(true)
    }

    // ---------- 推荐 ----------

    async fn get_recommend_musics(&self, num: usize) -> Result<Vec<Music>> {
        let r = self
            .client
            .recommend_songs(&self.cookie)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        // 需要登录；未登录时 dailySongs 缺失，返回空而不是报错
        let Some(songs) = r.body.pointer("/data/dailySongs").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };

        let ids: Vec<String> = Self::shuffle_take(songs, num)
            .into_iter()
            .map(|s| id_of(s.get("id")))
            .collect();

        self.details(&ids).await
    }

    async fn get_recommend_singers(&self, num: usize) -> Result<Vec<Singer>> {
        let r = self
            .client
            .top_artists(&self.cookie, 100)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let Some(artists) = r.body.get("artists").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };

        Ok(Self::shuffle_take(artists, num)
            .into_iter()
            .map(parse_singer)
            .collect())
    }

    async fn get_recommend_playlists(&self, num: usize) -> Result<Vec<Playlist>> {
        let r = self
            .client
            .recommend_resource(&self.cookie)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let Some(list) = r.body.get("recommend").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };

        Ok(Self::shuffle_take(list, num)
            .into_iter()
            .map(parse_playlist)
            .collect())
    }

    async fn get_recommend_albums(&self, num: usize) -> Result<Vec<Album>> {
        // 网易云的「新碟上架」不在客户端用的 29 条路由里，不做
        let _ = num;
        Err(CloudError::unsupported("推荐专辑"))
    }

    // ---------- 搜索与详情 ----------

    async fn search(&self, keyword: &str) -> Result<SearchResult> {
        // 三个类型各查一次，并发（与 Dart 侧的 Future.wait 一致）
        let (songs, artists, albums) = tokio::join!(
            self.client.search(&self.cookie, keyword, 1, 50),
            self.client.search(&self.cookie, keyword, 100, 5),
            self.client.search(&self.cookie, keyword, 10, 10),
        );

        let songs = songs.map_err(err)?;
        let artists = artists.map_err(err)?;
        let albums = albums.map_err(err)?;

        Self::check(&songs)?;
        Self::check(&artists)?;
        Self::check(&albums)?;

        // 歌曲要再补一次详情（搜索只给 ID）
        let ids: Vec<String> = songs
            .body
            .pointer("/result/songs")
            .and_then(Value::as_array)
            .map(|s| s.iter().map(|x| id_of(x.get("id"))).collect())
            .unwrap_or_default();

        let music = self.details(&ids).await?;

        let singer = artists
            .body
            .pointer("/result/artists")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(parse_singer).collect())
            .unwrap_or_default();

        let album = albums
            .body
            .pointer("/result/albums")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|x| parse_album(x, "")).collect())
            .unwrap_or_default();

        Ok(SearchResult {
            music,
            singer,
            album,
        })
    }

    async fn get_singer_music(&self, singer_id: &str) -> Result<Vec<Music>> {
        let r = self
            .client
            .artist_songs(&self.cookie, singer_id, 200, 0)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let ids: Vec<String> = r
            .body
            .get("songs")
            .and_then(Value::as_array)
            .map(|s| s.iter().map(|x| id_of(x.get("id"))).collect())
            .unwrap_or_default();

        self.details(&ids).await
    }

    async fn get_singer_albums(&self, singer_id: &str) -> Result<Vec<Album>> {
        let r = self
            .client
            .artist_album(&self.cookie, singer_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        // `/artist/album` 的专辑元素里没有歌手名，要从顶层 `artist.name` 取
        let artist_name = str_of(r.body.get("artist").and_then(|a| a.get("name")));

        Ok(r.body
            .get("hotAlbums")
            .and_then(Value::as_array)
            .map(|albums| {
                albums
                    .iter()
                    .map(|a| parse_album(a, &artist_name))
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn get_singer_detail(&self, singer_id: &str) -> Result<Singer> {
        let r = self
            .client
            .artist_detail(&self.cookie, singer_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        r.body
            .pointer("/data/artist")
            .map(parse_singer_detail)
            .ok_or_else(|| CloudError::Api {
                message: "歌手详情缺失".into(),
                code: None,
                status: 502,
                body: r.body.to_string(),
            })
    }

    async fn get_album_music(&self, album_id: &str) -> Result<Vec<Music>> {
        let r = self
            .client
            .album(&self.cookie, album_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        let ids: Vec<String> = r
            .body
            .get("songs")
            .and_then(Value::as_array)
            .map(|s| s.iter().map(|x| id_of(x.get("id"))).collect())
            .unwrap_or_default();

        self.details(&ids).await
    }

    async fn get_album_detail(&self, album_id: &str) -> Result<Album> {
        let r = self
            .client
            .album(&self.cookie, album_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        r.body
            .get("album")
            .map(|a| parse_album(a, ""))
            .ok_or_else(|| CloudError::Api {
                message: "专辑详情缺失".into(),
                code: None,
                status: 502,
                body: r.body.to_string(),
            })
    }

    async fn get_musics_details(&self, ids: &[String]) -> Result<Vec<Music>> {
        self.details(ids).await
    }

    // ---------- 播放 ----------

    async fn get_music_url(&self, music_id: &str, quality: u32) -> Result<String> {
        let br = quality_bitrate(quality);

        let r = self
            .client
            .song_url(&self.cookie, &[music_id.to_string()], br)
            .await
            .map_err(err)?;

        Ok(str_of(r.body.pointer("/data/0/url")))
    }

    async fn get_lyric(&self, music_id: &str) -> Result<String> {
        let r = self
            .client
            .lyric(&self.cookie, music_id)
            .await
            .map_err(err)?;
        Self::check(&r)?;

        // 原文 + 翻译拼在一起（与原实现一致）
        let mut lyric = str_of(r.body.pointer("/lrc/lyric"));
        let translation = str_of(r.body.pointer("/tlyric/lyric"));
        if !translation.is_empty() {
            lyric.push_str(&translation);
        }
        Ok(lyric)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 音质档位 → 码率，必须与 Dart `chooseMusicQuality` 的
    /// `['128000', '320000', '999000']` 逐值一致
    #[test]
    fn quality_maps_to_bitrate_like_dart() {
        assert_eq!(quality_bitrate(0), 128_000, "标准");
        assert_eq!(quality_bitrate(1), 320_000, "高品");
        assert_eq!(quality_bitrate(2), 999_000, "无损 = 不过滤");

        // ⚠️ 越界值不能回落到 0（那会变成「标准音质」）——
        //    设置文件是用户能直接改的，给个 9 不该让音质掉到最低
        assert_eq!(quality_bitrate(9), 999_000);
    }

    /// 真机：音质档位**真的**改变了上游请求
    ///
    /// 拿账号里的 Cookie，对同一首歌分别以 `br=128000` 和 `br=999000` 请求一次，
    /// 断言**上游回来的 `br` 跟着请求走** —— 这是「设置里的音质到底有没有用」
    /// 最直接的证据。
    ///
    /// ⚠️ 修复前这里请求的永远是 `br=999000`：客户端传的是 `standard` /
    /// `exhigh` / `lossless` 这种档位名，而服务端 `parseInt(query.br || 999000)`
    /// 把 `'standard'` 解析成 `NaN`，于是回落到默认值 —— 两个档位拿到同一个东西。
    ///
    /// 歌从应用自己的 `recommendListDate.json` 里挑（网易云那一档），
    /// 保证是账号当前有权访问的歌。Cookie 也读应用自己的
    /// `data/accountData.json`，与应用运行时同源，**不会打印出来**。
    ///
    /// ```text
    /// CHOC_DATA_DIR=./target/debug/data \
    ///   cargo test -p chocolatemusic quality_changes_upstream_br -- --ignored --nocapture
    /// ```
    #[tokio::test]
    #[ignore = "需要联网 + 已登录的网易云账号；见文档注释"]
    async fn quality_changes_upstream_br() {
        use std::path::Path;

        let dir =
            std::env::var("CHOC_DATA_DIR").expect("请设置 CHOC_DATA_DIR 指向应用的 data 目录");
        let dir = Path::new(&dir);

        // ---- 账号（只取凭据，不打印）----
        let accounts: crate::config::AccountData = serde_json::from_str(
            &std::fs::read_to_string(dir.join("accountData.json")).expect("读 accountData.json"),
        )
        .expect("解析 accountData.json");

        let account = accounts.data.1.first().expect("账号里要有一个网易云账号");
        assert!(!account.cookies.is_empty(), "账号要有 cookie");

        // ---- 先看这个账号的会员等级 ----
        //
        // ⚠️ 这一步是解释「为什么有时看不到音质差异」的关键：非会员账号
        //    在服务端就被压到 128k，客户端传什么 `br` 都拿不到更高的 ——
        //    那种情况下「音质设置无效」根本不是客户端的问题。
        {
            let client = netease::NetEaseClient::new();
            if let Ok(r) = client.vip_info(&account.cookies, &account.userid).await {
                let d = r.body.pointer("/data").cloned().unwrap_or(Value::Null);
                println!(
                    "账号会员状态：redVipLevel={} redVipAnnualCount={} musicPackage={}",
                    d.get("redVipLevel").and_then(Value::as_i64).unwrap_or(-1),
                    d.get("redVipAnnualCount")
                        .and_then(Value::as_i64)
                        .unwrap_or(-1),
                    d.get("musicPackage")
                        .and_then(|v| v.get("vipCode"))
                        .and_then(Value::as_i64)
                        .unwrap_or(-1),
                );
            }
        }

        // ---- 歌曲 ----
        //
        // ⚠️ 选歌这一步很关键：**很多歌这个账号只能拿到 39 秒试听片段**
        //    （响应里有 `freeTrialInfo`），那种情况下服务端对任何 `br` 都回同一个
        //    文件，测不出音质差异。所以要挑一首**能完整播放**的。
        //
        // 优先用「每日推荐」——那是账号当前有权听的歌；拉不到再退回内置候选。
        let mut candidates: Vec<(String, String)> = Vec::new();

        {
            let client = netease::NetEaseClient::new();
            if let Ok(r) = client.recommend_songs(&account.cookies).await
                && let Some(list) = r.body.pointer("/data/dailySongs").and_then(Value::as_array)
            {
                for s in list.iter().take(15) {
                    let id = s.get("id").map(|v| v.to_string()).unwrap_or_default();
                    let name = s.get("name").and_then(Value::as_str).unwrap_or("");
                    let singer = s
                        .pointer("/ar/0/name")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !id.is_empty() {
                        candidates.push((id, format!("{singer} - {name}")));
                    }
                }
            }
            println!("每日推荐拿到 {} 首候选", candidates.len());
        }

        for (id, label) in [
            ("347230", "Beyond - 海阔天空"),
            ("1330348068", "内置候选"),
            ("186016", "内置候选"),
        ] {
            candidates.push((id.to_string(), label.to_string()));
        }

        // ---- 两个档位各请求一次 ----
        let client = netease::NetEaseClient::new();

        let is_full = |v: &serde_json::Value| {
            let d = v.pointer("/data/0");
            let has_url = d
                .and_then(|x| x.get("url"))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            let trial = d
                .and_then(|x| x.get("freeTrialInfo"))
                .is_some_and(|x| !x.is_null());
            has_url && !trial
        };

        let mut picked = None;
        for (id, label) in &candidates {
            let ids = vec![id.clone()];
            let Ok(lo) = client
                .song_url(&account.cookies, &ids, quality_bitrate(0))
                .await
            else {
                continue;
            };

            if is_full(&lo.body) {
                picked = Some((id.clone(), label.clone(), lo));
                break;
            }
        }

        let Some((id, label, lo)) = picked else {
            panic!(
                "候选里没有一首能**完整播放**的歌（{} 首都被判成试听片段）—— \
                 换个有版权的账号再跑",
                candidates.len()
            );
        };
        println!("测的这首歌：{label}（id={id}）");

        let ids = vec![id.clone()];
        let hi = client
            .song_url(&account.cookies, &ids, quality_bitrate(2))
            .await
            .expect("请求最高档");

        let br_of =
            |v: &serde_json::Value| v.pointer("/data/0/br").and_then(Value::as_i64).unwrap_or(0);
        let url_of = |v: &serde_json::Value| str_of(v.pointer("/data/0/url"));

        let (br_lo, br_hi) = (br_of(&lo.body), br_of(&hi.body));

        assert!(!url_of(&lo.body).is_empty(), "标准档应拿到播放地址");

        println!("请求 br=128000 → 上游返回 br={br_lo}");
        println!("请求 br=999000 → 上游返回 br={br_hi}");

        // ⚠️ **决定性断言**。
        //
        // 修复前，客户端交给上游的 `br` 恒为 999000（档位名 `standard` 喂给
        // `parseInt` 得到 `NaN`，服务端回落到默认值），跟设置里选了什么无关 ——
        // 那时这里会拿到 320000（账号上限），断言失败。
        assert_eq!(
            br_lo, 128_000,
            "请求 br=128000，上游却回了 {br_lo} —— \
             说明请求里带的不是设置里的码率，音质参数没生效"
        );
        assert!(
            br_hi >= br_lo,
            "最高档（{br_hi}）不该比标准档（{br_lo}）还低"
        );

        // 再把几个码率扫一遍，把「请求 → 实际拿到」的对应关系打出来。
        // 只打印不断言 —— 账号能拿到多高取决于会员等级（非会员封顶 320k），
        // 但**只要上游跟着请求走**，就说明参数确实生效了。
        for probe in [64_000u32, 128_000, 192_000, 320_000] {
            let r = client
                .song_url(&account.cookies, &ids, probe)
                .await
                .expect("探测档位");

            let d = r.body.pointer("/data/0");
            let got = br_of(&r.body);
            let size = d
                .and_then(|v| v.get("size"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let level = d
                .and_then(|v| v.get("level"))
                .and_then(Value::as_str)
                .unwrap_or("");

            println!(
                "请求 br={probe:<7} → 上游 br={got:<7} level={level:<9} 文件 {:.1} MB",
                size as f64 / 1_048_576.0
            );
        }

        if br_hi != br_lo {
            println!("✓ 标准档与最高档拿到的码率不同 —— 音质设置在播放链路上确实生效");
        } else {
            println!(
                "⚠ 标准档与最高档拿到同一个码率（{br_lo}）—— \
                 这个账号/这首歌的上限就是它，属正常"
            );
        }
    }

    #[test]
    fn parses_song_detail_element() {
        let v = json!({
            "id": 347230,
            "name": "海阔天空",
            "ar": [{"id": 11127, "name": "Beyond"}, {"id": 999, "name": "某人"}],
            "al": {"id": 34034, "name": "乐与怒", "picUrl": "http://p1.music.126.net/x.jpg"},
            "dt": 326000
        });

        let m = parse_music(&v);

        assert_eq!(m.id, "347230", "数字 ID 要转成字符串");
        assert_eq!(m.name, "海阔天空");
        assert_eq!(m.singer, "Beyond、某人", "多歌手用顿号连接");
        assert_eq!(m.singer_id, "11127", "取第一个歌手");
        assert_eq!(m.album, "乐与怒");
        assert_eq!(m.album_id, "34034");
        assert_eq!(m.time, 326000, "dt 已经是毫秒，不应再换算");
        assert_eq!(m.cover, "http://p1.music.126.net/x.jpg?param=500y500");
    }

    /// 缺字段时不能 panic —— 上游经常省略可选字段
    #[test]
    fn parses_song_with_missing_fields() {
        let m = parse_music(&json!({"id": 1, "name": "x"}));

        assert_eq!(m.id, "1");
        assert_eq!(m.singer, "");
        assert_eq!(m.time, 0);
        assert_eq!(m.cover, "");
    }

    #[test]
    fn parses_playlist_and_singer() {
        let p = parse_playlist(&json!({
            "id": 123, "name": "我喜欢的音乐", "trackCount": 42,
            "coverImgUrl": "http://c.jpg"
        }));
        assert_eq!(p.list_id, "123");
        assert!(p.numeric_id.is_empty(), "网易云不区分读写 ID");
        assert_eq!(p.audio_count, 42);

        let s = parse_singer(&json!({
            "id": 6452, "name": "周杰伦", "picUrl": "http://s.jpg",
            "musicSize": 1000, "albumSize": 50
        }));
        assert_eq!(s.singer_id, "6452");
        assert_eq!(s.audio_count, 1000);
        assert_eq!(s.album_count, 50);
    }

    /// 歌手详情用 `cover`，其余地方用 `picUrl` —— 最容易抄错的一处
    #[test]
    fn singer_detail_uses_cover_field() {
        let s = parse_singer_detail(&json!({
            "id": 1, "name": "Beyond", "cover": "http://d.jpg",
            "musicSize": 5, "albumSize": 2
        }));
        assert_eq!(s.cover, "http://d.jpg?param=500y500");
    }

    #[test]
    fn album_falls_back_to_artist_name() {
        // `/artist/album` 的 hotAlbums 里没有 artists 字段
        let a = parse_album(&json!({"id": 1, "name": "专辑", "size": 3}), "Beyond");
        assert_eq!(a.singer, "Beyond");

        // `/album` 里有 artists，应优先用
        let a = parse_album(
            &json!({"id": 1, "name": "专辑", "artists": [{"name": "A"}, {"name": "B"}]}),
            "fallback",
        );
        assert_eq!(a.singer, "A、B");
    }

    #[test]
    fn rejects_non_200_code() {
        assert!(check_code(&json!({"code": 200})).is_ok());

        let e = check_code(&json!({"code": 301, "message": "需要登录"})).unwrap_err();
        assert_eq!(e.api_code(), Some(301));
        assert_eq!(e.api_message(), Some("需要登录"));
    }

    #[test]
    fn missing_code_is_treated_as_failure() {
        // 与 Dart 侧 `response.data['code'] != 200` 的判据一致：没有 code 就算失败
        assert!(check_code(&json!({})).is_err());
    }

    /// `/playlist/tracks` 的信封：顶层没有 `code`，真码在 `body.code` 上
    ///
    /// 这正是「添加 / 收藏总报失败、其实服务端已经改成功了」的那条路径。
    /// Dart 侧两条客户端代码都写死读 `data['body']['code']`。
    #[test]
    fn accepts_playlist_tracks_envelope() {
        assert!(
            check_code(&json!({
                "status": 200,
                "body": { "code": 200, "data": null },
                "cookie": [],
            }))
            .is_ok()
        );

        // 失败时同样是这个形状，靠 body.code 表达
        let e = check_code(&json!({
            "status": 301,
            "body": { "code": 301, "message": "系统错误" },
            "cookie": [],
        }))
        .unwrap_err();
        assert_eq!(e.api_code(), Some(301));
    }

    /// ⚠️ 回归闸门：信封**不能多包一层**
    ///
    /// `crates/netease` 里这个接口曾经返回
    /// `{status:200, body:{status, body, cookie}}`，于是 `body.code` 取到 `null`，
    /// 客户端恒判失败。这条测试钉住「只包一层」。
    #[test]
    fn rejects_double_wrapped_envelope() {
        let over_nested = json!({
            "status": 200,
            "body": {
                "status": 200,
                "body": { "code": 200 },
                "cookie": [],
            },
        });
        assert!(
            check_code(&over_nested).is_err(),
            "多包一层时 body.code 是 null，必须判成失败而不是放过"
        );
    }

    /// 真机验证：对**未登录**也能用的接口跑通解析
    ///
    /// 用 Beyond《海阔天空》（网易云 ID `347230`）当样本，逐字段核对解析结果。
    /// 需要联网，默认跳过：`cargo test -p chocolatemusic -- --ignored`
    #[tokio::test]
    #[ignore = "需要联网；用 cargo test -- --ignored 运行"]
    async fn live_song_detail_round_trip() {
        let dir = std::env::temp_dir().join("chocolate_netease_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = netease::NetEaseClient::with_identity_file(dir.join("netease_identity.json"));
        let svc = NeteaseService::new(client);

        // 未登录也能取歌曲详情
        let music = svc
            .get_musics_details(&["347230".to_string()])
            .await
            .expect("取歌曲详情应成功");

        assert_eq!(music.len(), 1, "应返回一首歌");
        let m = &music[0];

        assert_eq!(m.id, "347230");
        assert!(!m.name.is_empty(), "歌名不应为空");
        assert!(!m.singer.is_empty(), "歌手不应为空");
        assert!(!m.singer_id.is_empty(), "歌手 ID 不应为空");
        assert!(!m.album.is_empty(), "专辑不应为空");
        assert!(
            m.cover.contains("param=500y500"),
            "封面应带上尺寸参数: {}",
            m.cover
        );

        // dt 是毫秒：一首正常的歌在 1~15 分钟之间
        assert!(
            m.time > 60_000 && m.time < 900_000,
            "时长看起来不对（应为毫秒）: {} - {} = {}",
            m.singer,
            m.name,
            m.time
        );

        // 未登录时 /song/url 通常拿不到地址，但**不应该报错**
        let url = svc
            .get_music_url("347230", 0)
            .await
            .expect("取播放地址不应报错");
        println!("播放地址: {url}");
    }

    /// 真机验证：歌手页的歌曲列表**带不带专辑与时长**
    ///
    /// 歌手页、歌单页、专辑页都走同一条路：先拿 ID 列表，再 `/song/detail`
    /// 批量取详情。这里用 Beyond（网易云 ID `11127`，未登录也能看）走一遍，
    /// 确认「专辑 / 时长」两列在真实响应里确实有值。
    ///
    /// 需要联网，默认跳过：`cargo test -p chocolatemusic -- --ignored`
    #[tokio::test]
    #[ignore = "需要联网；用 cargo test -- --ignored 运行"]
    async fn live_singer_music_has_album_and_duration() {
        let dir = std::env::temp_dir().join("chocolate_netease_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = netease::NetEaseClient::with_identity_file(dir.join("netease_identity.json"));
        let svc = NeteaseService::new(client);

        let musics = svc
            .get_singer_music("11127")
            .await
            .expect("取歌手歌曲应成功");
        assert!(!musics.is_empty(), "Beyond 的歌曲列表不应为空");

        let missing_album = musics.iter().filter(|m| m.album.is_empty()).count();
        let missing_time = musics.iter().filter(|m| m.time == 0).count();
        println!(
            "歌手歌曲 {} 首：缺专辑 {} 首，缺时长 {} 首",
            musics.len(),
            missing_album,
            missing_time
        );

        assert_eq!(missing_album, 0, "歌手页的歌曲不该缺专辑");
        assert_eq!(missing_time, 0, "歌手页的歌曲不该缺时长");
    }

    /// 真机验证：搜索（未登录可用）三路并发解析
    #[tokio::test]
    #[ignore = "需要联网；用 cargo test -- --ignored 运行"]
    async fn live_search_round_trip() {
        let dir = std::env::temp_dir().join("chocolate_netease_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = netease::NetEaseClient::with_identity_file(dir.join("netease_identity.json"));
        let svc = NeteaseService::new(client);

        let r = svc.search("海阔天空").await.expect("搜索应成功");

        assert!(!r.music.is_empty(), "应搜到歌曲");
        assert!(!r.singer.is_empty(), "应搜到歌手");
        assert!(!r.album.is_empty(), "应搜到专辑");

        // 歌曲走的是「搜索拿 ID → /song/detail 补全」两步，字段必须补全了
        let first = &r.music[0];
        assert!(!first.album.is_empty(), "歌曲应已补全专辑信息");
        assert!(first.time > 0, "歌曲应已补全时长");

        println!(
            "搜索到 {} 首 / {} 歌手 / {} 专辑；首条: {} - {}",
            r.music.len(),
            r.singer.len(),
            r.album.len(),
            first.singer,
            first.name
        );
    }
}
