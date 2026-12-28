//! 统一音乐源查询、推荐和歌单操作。

use chocolate_core::{
    Album, CloudError, CloudService, Music, Playlist, RecommendList, SearchResult, Singer,
};

use crate::cloud::SourceKind;
use crate::state::AppState;

/// 推荐接口统一返回的条数上限
const RECOMMEND_NUM: usize = 12;

// ============================================================
//  源信息
// ============================================================

/// 当前激活的音乐源
pub async fn cloud_active_source(state: &AppState) -> Result<SourceKind, CloudError> {
    Ok(state.cloud().lock().await.active_kind())
}

/// 当前音乐源的显示名
///
/// ⚠️ 走 [`CloudState::active_name`] 而不是 `active()` —— 源名是纯本地信息，
/// 未登录时也该给得出来（`active()` 会被登录闸门挡住）。
pub async fn cloud_source_name(state: &AppState) -> Result<String, CloudError> {
    Ok(state.cloud().lock().await.active_name().to_string())
}

/// 「我喜欢」歌单的 ID
///
/// 各源的「我喜欢」是特殊歌单，ID 只有在拉过歌单列表之后才知道
/// （酷狗是 `global_collection_id`，网易云叫「<昵称>喜欢的音乐」，Subsonic 固定为 `starred`）。
/// 所以调用前通常要先 `cloud_playlists()` 一次。
pub async fn cloud_favorite_playlist_id(state: &AppState) -> Result<String, CloudError> {
    let mut cloud = state.cloud().lock().await;
    Ok(cloud.active().await?.favorite_playlist_id())
}

/// 已收藏歌曲的 ID 列表
///
/// 界面用它判断某一首是否已收藏（红心是实心还是空心）。
pub async fn cloud_favorite_ids(state: &AppState) -> Result<Vec<String>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    Ok(cloud.active().await?.favorite_ids())
}

/// 切换当前音乐源
///
/// **不需要已登录账号** —— 只改「当前用哪个源」这一个本地字段，不发任何请求。
/// 「用某个已存账号登录并切过去」走 `account_switch`。
///
/// ⚠️ 切过去之后**不代表能拿到数据**：未登录时 [`CloudState::active`] 的登录闸门
/// 会挡住后续每一条云端命令。真正决定有没有数据的是登录态，不是这里选的源。
///
/// 尚未接入的源也能切过去，只是后续调用会返回 `Unsupported`。
pub async fn cloud_set_source(
    state: &AppState,
    source: SourceKind,
) -> Result<SourceKind, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.set_active(source);
    Ok(cloud.active_kind())
}

// ============================================================
//  推荐
// ============================================================

/// 推荐内容（歌曲 / 歌手 / 歌单 / 专辑）
///
/// 四个请求**并发**发出。某个源没有某类推荐（如酷狗没有推荐专辑）不算错误，
/// 对应字段返回空数组 —— 否则整个推荐页会因为一个可选能力缺失而白屏。
pub async fn cloud_recommend(
    state: &AppState,
    num: Option<u32>,
) -> Result<RecommendList, CloudError> {
    let n = num.map(|v| v as usize).unwrap_or(RECOMMEND_NUM);

    let mut cloud = state.cloud().lock().await;
    let svc: &dyn CloudService = cloud.active().await?;

    let (music, singer, playlist, album) = tokio::join!(
        svc.get_recommend_musics(n),
        svc.get_recommend_singers(n),
        svc.get_recommend_playlists(n),
        svc.get_recommend_albums(n),
    );

    let out = RecommendList {
        music: tolerate_unsupported(music)?,
        singer: tolerate_unsupported(singer)?,
        playlist: tolerate_unsupported(playlist)?,
        album: tolerate_unsupported(album)?,
    };

    println!(
        "[cloud] recommend ok: {} 首 / {} 歌手 / {} 歌单 / {} 专辑",
        out.music.len(),
        out.singer.len(),
        out.playlist.len(),
        out.album.len()
    );

    Ok(out)
}

/// 只刷「推荐歌手」一段
///
/// 对应 Flutter 版 `Management.createrRecommendSingers(type: 1)` ——
/// 推荐页标题栏那个刷新按钮按段刷新，**只打这一个上游接口**，
/// 不像 [`cloud_recommend`] 那样四个一起打。
///
/// 「这个源没有推荐歌手」返回空数组（与 [`cloud_recommend`] 同一套容忍规则）。
pub async fn cloud_recommend_singers(
    state: &AppState,
    num: Option<u32>,
) -> Result<Vec<Singer>, CloudError> {
    let n = num.map(|v| v as usize).unwrap_or(RECOMMEND_NUM);

    let mut cloud = state.cloud().lock().await;
    tolerate_unsupported(cloud.active().await?.get_recommend_singers(n).await)
}

/// 只刷「推荐歌单」一段（对应 `Management.createrRecommendPlaylists(type: 1)`）
pub async fn cloud_recommend_playlists(
    state: &AppState,
    num: Option<u32>,
) -> Result<Vec<Playlist>, CloudError> {
    let n = num.map(|v| v as usize).unwrap_or(RECOMMEND_NUM);

    let mut cloud = state.cloud().lock().await;
    tolerate_unsupported(cloud.active().await?.get_recommend_playlists(n).await)
}

/// 只刷「推荐专辑」一段（对应 `Management.createrRecommendAlbums(type: 1)`）
pub async fn cloud_recommend_albums(
    state: &AppState,
    num: Option<u32>,
) -> Result<Vec<Album>, CloudError> {
    let n = num.map(|v| v as usize).unwrap_or(RECOMMEND_NUM);

    let mut cloud = state.cloud().lock().await;
    tolerate_unsupported(cloud.active().await?.get_recommend_albums(n).await)
}

// ============================================================
//  搜索与详情
// ============================================================

/// 综合搜索
///
/// ⚠️ **需要登录**：未登录时 [`CloudState::active`] 的登录闸门直接返回
/// `NotLoggedIn`，请求根本发不出去。
///
/// （闸门加上之前，这里会一路打到上游、拿回 `error_code 152 Parameter Error` ——
/// 上游按 query 里的凭据判风控，而那时凭据来自身份文件里的旧 token。）
pub async fn cloud_search(state: &AppState, keyword: String) -> Result<SearchResult, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.search(&keyword).await
}

/// 歌手的歌曲
pub async fn cloud_singer_music(
    state: &AppState,
    singer_id: String,
) -> Result<Vec<Music>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_singer_music(&singer_id).await
}

/// 歌手的专辑
pub async fn cloud_singer_albums(
    state: &AppState,
    singer_id: String,
) -> Result<Vec<Album>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_singer_albums(&singer_id).await
}

/// 歌手详情
pub async fn cloud_singer_detail(
    state: &AppState,
    singer_id: String,
) -> Result<Singer, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_singer_detail(&singer_id).await
}

/// 专辑内的歌曲
pub async fn cloud_album_music(
    state: &AppState,
    album_id: String,
) -> Result<Vec<Music>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_album_music(&album_id).await
}

/// 专辑详情
pub async fn cloud_album_detail(state: &AppState, album_id: String) -> Result<Album, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_album_detail(&album_id).await
}

/// 批量取歌曲详情
pub async fn cloud_musics_details(
    state: &AppState,
    ids: Vec<String>,
) -> Result<Vec<Music>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_musics_details(&ids).await
}

// ============================================================
//  歌单
// ============================================================

/// 我的歌单
pub async fn cloud_playlists(state: &AppState) -> Result<Vec<Playlist>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_playlists().await
}

/// 歌单内的歌曲
pub async fn cloud_playlist_music(
    state: &AppState,
    list_id: String,
) -> Result<Vec<Music>, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_playlist_music(&list_id).await
}

/// 新建歌单
pub async fn cloud_create_playlist(state: &AppState, name: String) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.create_playlist(&name).await
}

/// 删除歌单
pub async fn cloud_delete_playlist(state: &AppState, list_id: String) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.delete_playlist(&list_id).await
}

/// 往歌单加歌
pub async fn cloud_add_to_playlist(
    state: &AppState,
    list_id: String,
    music_id: String,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud
        .active()
        .await?
        .add_music_to_playlist(&list_id, &music_id)
        .await
}

/// 从歌单移除歌曲
pub async fn cloud_remove_from_playlist(
    state: &AppState,
    list_id: String,
    music_id: String,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud
        .active()
        .await?
        .delete_music_from_playlist(&list_id, &music_id)
        .await
}

// ============================================================
//  播放
// ============================================================

/// 取播放地址
///
/// `quality`：0 标准 / 1 高品质 / 2 无损。返回空串表示拿不到
/// （无版权 / 需 VIP / 未登录）。
pub async fn cloud_music_url(
    state: &AppState,
    music_id: String,
    quality: Option<u32>,
) -> Result<String, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud
        .active()
        .await?
        .get_music_url(&music_id, quality.unwrap_or(0))
        .await
}

/// 取歌词（LRC 文本）
pub async fn cloud_lyric(state: &AppState, music_id: String) -> Result<String, CloudError> {
    let mut cloud = state.cloud().lock().await;
    cloud.active().await?.get_lyric(&music_id).await
}

// ============================================================
//  每日奖励
// ============================================================

/// 一轮领取的结果（前端只用来打日志）
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimReport {
    /// 实际执行的源
    pub source: String,
    /// 酷狗：每日领取
    pub daily: bool,
    /// 酷狗：升级
    pub upgrade: bool,
    /// 酷狗：广告换时长这一轮
    pub ad: bool,
    /// 网易云：领取后的剩余免费试听毫秒数
    pub free_ms: u64,
    /// 失败原因（成功就是空串）—— 每日奖励失败**不报错**，但得能查
    pub error: String,
}

impl ClaimReport {
    fn skipped(source: &str) -> Self {
        Self {
            source: source.to_string(),
            daily: false,
            upgrade: false,
            ad: false,
            free_ms: 0,
            error: String::new(),
        }
    }
}

/// 记一步的结果：成功返回 true，失败把原因攒进 `errors` 并返回 false
///
/// 每日奖励的每一步都失败得**互不影响** —— 比如酷狗的「今天次数已用光」
/// 不该让后面两步不跑。
///
/// 泛型是为了同时接住 `kugou::Error` 与 [`CloudError`] —— 两边都有 `Display`。
fn record<E: std::fmt::Display>(
    errors: &mut Vec<String>,
    name: &str,
    r: std::result::Result<(), E>,
) -> bool {
    match r {
        Ok(()) => true,
        Err(e) => {
            errors.push(format!("{name}: {e}"));
            false
        }
    }
}

/// 每日奖励：酷狗的每日 VIP / 网易云的免费试听时长
///
/// 对应 Dart 的 `KuGou.getVip()`（登录后调一次）与
/// `NetEaseCloud.getFreeDuration()`（无限循环、每轮间隔 15 秒）。
///
/// # ⚠️ 一次调用只做一轮，循环由前端驱动
///
/// 这里持有 `CloudState` 的锁。Dart 那边是 fire-and-forget 的 `while` 循环
/// （不占任何锁，所以能一直跑）；照搬到 Rust 里，`sleep(15s)` 会把**所有**
/// 命令堵死 —— 界面直接卡住。所以循环放到前端：按节奏多调几次这条命令，
/// 每次锁只被占几百毫秒。
///
/// 失败**不报错** —— 每日奖励拿不到不该让调用方弹错误框，只回报哪一步没成。
pub async fn cloud_claim_daily(state: &AppState) -> Result<ClaimReport, CloudError> {
    let mut cloud = state.cloud().lock().await;

    // ⚠️ 这条命令**不经过** `CloudState::active()`（它要 `kugou_mut()` 那个逃生口），
    //    所以登录闸门得在这里自己加一道 —— 否则未登录时它会拿身份文件里的旧 token
    //    去打上游，白占着 `CloudState` 的锁。
    //
    // 与 Flutter 一致：`KuGou.getVip()` / `NetEaseCloud.getFreeDuration()` 都是在
    // `getData()` 里调的，而 `getData()` 只在登录成功路径上跑。
    if !cloud.accounts.is_logged_in() {
        return Ok(ClaimReport::skipped("未登录"));
    }

    match cloud.active_kind() {
        SourceKind::Kugou => {
            let client = cloud.kugou_mut().client_mut();

            let mut errors: Vec<String> = Vec::new();
            let daily = record(&mut errors, "每日领取", client.claim_daily_vip().await);
            let upgrade = record(&mut errors, "升级", client.upgrade_vip().await);
            // 广告换时长：每次只做一轮（`claim_ad_vip` 那版要跑两分钟）
            let ad = record(&mut errors, "广告换时长", client.claim_ad_vip_once().await);

            Ok(ClaimReport {
                source: "kugou".into(),
                daily,
                upgrade,
                ad,
                free_ms: 0,
                error: errors.join("; "),
            })
        }
        SourceKind::Netease => {
            // 先把账号列表摘出来 —— 下面要可变借用服务，不能再借 accounts
            let accounts: Vec<(String, String)> = cloud
                .accounts
                .data
                .1
                .iter()
                .map(|a| (a.cookies.clone(), a.userid.clone()))
                .collect();

            // ① 找出 VIP 账号并记下它的 Cookie（对应 Dart `getVipCookie()`）
            cloud.netease_mut().refresh_vip_cookie(&accounts).await;
            if cloud.netease_mut().has_vip_cookie() {
                println!("[netease] 已记录 VIP 账号的 cookie（对应 Dart 的 vipCookies）");
            }

            // ② 领一轮免费试听时长
            let (free_ms, error) = match cloud.netease_mut().claim_free_listening().await {
                Ok(ms) => (ms, String::new()),
                Err(e) => (0, e.to_string()),
            };

            Ok(ClaimReport {
                source: "netease".into(),
                free_ms,
                daily: false,
                upgrade: false,
                ad: false,
                error,
            })
        }
        other => Ok(ClaimReport::skipped(&format!("{other:?}"))),
    }
}

// ============================================================
//  内部
// ============================================================

/// `Unsupported` 视为空列表，其余错误照常上抛
///
/// 「这个源没有推荐专辑」是能力缺失，不是故障 —— 不该让整个推荐页失败。
fn tolerate_unsupported<T>(r: Result<Vec<T>, CloudError>) -> Result<Vec<T>, CloudError> {
    match r {
        Ok(v) => Ok(v),
        Err(CloudError::Unsupported(_)) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}
