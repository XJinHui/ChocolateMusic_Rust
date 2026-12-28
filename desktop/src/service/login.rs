//! 登录命令
//!
//! 三条流程：**扫码**（酷狗 / 网易云）、**短信验证码**（酷狗 / 网易云）、
//! **Navidrome 用户名密码**。三者最后都落到同一件事：把账号追加进
//! `accountData.json`，把登录指向它，再让 `CloudState` 用新凭据刷新一次。
//!
//! 对应 Flutter 版 `Management.getQrCode` / `loginByMobile` / `loginByNavidrome`
//! 以及三个云服务适配器里的同名方法。
//!
//! # 为什么登录不放 `CloudService` 里
//!
//! 三条流程各源完全不同（酷狗没有用户名密码、Navidrome 没有扫码），
//! 硬塞进统一接口只会得到一堆 `Unsupported`。所以走 `KugouService::client_mut()`
//! 这类**逃生口**直接调底层客户端。

use serde::Serialize;

use chocolate_core::{CloudError, CloudService};

use crate::cloud::{CloudState, SourceKind};
use crate::config::ConfigStore;
use crate::config::accounts::{KugouAccount, NavidromeAccount, NeteaseAccount};
use crate::state::AppState;

/// 二维码
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrCode {
    /// 轮询时回传的 key
    pub key: String,
    /// `data:image/png;base64,...`；拿不到图时是空串
    pub image: String,
}

/// 二维码轮询结果
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum QrState {
    /// 还没人扫
    Waiting,
    /// 扫了，等手机确认
    Scanned,
    /// 二维码过期了，要重新取
    Expired,
    /// 登录成功（账号已经存好了）
    Confirmed {
        /// 登录到的昵称
        nickname: String,
    },
}

/// 取二维码
///
/// 酷狗要先用设备身份（`register_device`）拿 dfid，否则会被风控拦 ——
/// 与 `CloudService::prepare` 里那段是同一件事，这里复用同一套判断。
pub async fn login_qr_create(state: &AppState, source: SourceKind) -> Result<QrCode, CloudError> {
    let mut cloud = state.cloud().lock().await;
    qr_create(&mut cloud, source).await
}

/// 取二维码的核心逻辑
///
pub async fn qr_create(cloud: &mut CloudState, source: SourceKind) -> Result<QrCode, CloudError> {
    match source {
        SourceKind::Kugou => {
            cloud.kugou_mut().ensure_device().await?;
            let client = cloud.kugou_mut().client_mut();

            let (key, img) = client.qr_key().await.map_err(kugou_err)?;
            Ok(QrCode {
                key,
                image: as_data_url(&img),
            })
        }

        SourceKind::Netease => {
            let client = cloud.netease_mut().client_mut();
            let r = client.qr_key("").await.map_err(netease_err)?;

            let key = r
                .body
                .pointer("/data/unikey")
                .and_then(|v| v.as_str())
                .ok_or_else(|| CloudError::Json(format!("没拿到 unikey：{}", r.body)))?
                .to_string();

            // 二维码图片是**本地生成**的，不发请求
            let img = client
                .qr_create(&key, "web", true)
                .body
                .pointer("/data/qrimg")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();

            Ok(QrCode {
                key,
                image: as_data_url(&img),
            })
        }

        _ => Err(CloudError::unsupported("这个音乐源没有扫码登录")),
    }
}

/// 查一次扫码状态
///
/// 由前端每 2 秒调一次 —— 轮询放前端而不是 Rust，是因为「登录界面关掉就停」
/// 这件事前端最清楚（对应 Dart 里那个以 `loginType == 0` 为继续条件的循环）。
pub async fn login_qr_poll(
    state: &AppState,
    source: SourceKind,
    key: String,
) -> Result<QrState, CloudError> {
    let mut cloud = state.cloud().lock().await;
    qr_poll(&mut cloud, &state.config, source, key).await
}

/// 查一次扫码状态的核心逻辑
pub async fn qr_poll(
    cloud: &mut CloudState,
    config: &ConfigStore,
    source: SourceKind,
    key: String,
) -> Result<QrState, CloudError> {
    match source {
        SourceKind::Kugou => {
            let client = cloud.kugou_mut().client_mut();

            match client.qr_check(&key).await.map_err(kugou_err)? {
                kugou::QrStatus::Expired => Ok(QrState::Expired),
                kugou::QrStatus::Waiting | kugou::QrStatus::Unknown(_) => Ok(QrState::Waiting),
                kugou::QrStatus::Scanned => Ok(QrState::Scanned),
                kugou::QrStatus::Success {
                    token,
                    userid,
                    nickname,
                    pic,
                } => {
                    client.set_login(&token, &userid);

                    // ⚠️ 扫码响应里**没有** `t_expire_time`，必须再打一次
                    // `/login/token` 才拿得到。不补的后果不是「过期时间不准」
                    // 这么轻：落盘的是 0，而 `0 < 现在` 在任何过期判断里都成立，
                    // 这个账号下次启动就成了「已过期」，后续登录全失败。
                    // Dart 那边 `loginByQrCode` 末尾那句 `await this.refreshToken()`
                    // 干的就是这件事。
                    //
                    // 刷新失败（网络抖动 / 风控）不当成登录失败 —— token 本身是好的，
                    // 只是过期时间未知，退回到扫码时拿到的信息。
                    let mut account = KugouAccount {
                        token,
                        userid,
                        t_expire_time: 0,
                        cover: pic,
                        nickname,
                        dfid: client.dfid(),
                        url: String::new(),
                    };

                    match client.refresh_token().await {
                        Ok(r) => crate::cloud::merge_kugou_refresh(&mut account, r),
                        Err(e) => {
                            eprintln!("[kugou] 扫码后刷新 token 失败（t_expire_time 仍为 0）: {e}")
                        }
                    }

                    let nickname = account.nickname.clone();
                    remember(config, cloud, NewAccount::Kugou(account))?;
                    Ok(QrState::Confirmed { nickname })
                }
            }
        }

        SourceKind::Netease => {
            let client = cloud.netease_mut().client_mut();
            let r = client.qr_check("", &key).await.map_err(netease_err)?;

            // ⚠️ 这几个码在 body 里，不在 HTTP 状态里
            match r.body.get("code").and_then(|v| v.as_i64()).unwrap_or(-1) {
                800 => Ok(QrState::Expired),
                802 => Ok(QrState::Scanned),
                // 801 = 等待扫码
                801 => Ok(QrState::Waiting),
                803 => {
                    let cookies = r.cookies.join("; ");
                    if cookies.is_empty() {
                        return Err(CloudError::Invalid("扫码成功但没拿到 cookie".into()));
                    }

                    let account = netease_profile(client, &cookies).await?;
                    let nickname = account.nickname.clone();

                    remember(config, cloud, NewAccount::Netease(account))?;
                    Ok(QrState::Confirmed { nickname })
                }
                other => Err(CloudError::Api {
                    message: format!("扫码状态异常：{other}"),
                    code: Some(other),
                    status: 200,
                    body: r.body.to_string(),
                }),
            }
        }

        _ => Err(CloudError::unsupported("这个音乐源没有扫码登录")),
    }
}

/// 发短信验证码
pub async fn login_send_code(
    state: &AppState,
    source: SourceKind,
    phone: String,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    send_code(&mut cloud, source, phone).await
}

/// 发验证码的核心逻辑
pub async fn send_code(
    cloud: &mut CloudState,
    source: SourceKind,
    phone: String,
) -> Result<bool, CloudError> {
    match source {
        SourceKind::Kugou => {
            cloud
                .kugou_mut()
                .client()
                .send_captcha(&phone)
                .await
                .map_err(kugou_err)?;
            Ok(true)
        }
        SourceKind::Netease => {
            cloud
                .netease_mut()
                .client_mut()
                .captcha_sent("", &phone)
                .await
                .map_err(netease_err)?;
            Ok(true)
        }
        _ => Err(CloudError::unsupported("这个音乐源没有短信验证码登录")),
    }
}

/// 手机号 + 验证码登录
pub async fn login_by_mobile(
    state: &AppState,
    source: SourceKind,
    phone: String,
    code: String,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    by_mobile(&mut cloud, &state.config, source, phone, code).await
}

/// 手机号登录的核心逻辑
pub async fn by_mobile(
    cloud: &mut CloudState,
    config: &ConfigStore,
    source: SourceKind,
    phone: String,
    code: String,
) -> Result<bool, CloudError> {
    match source {
        SourceKind::Kugou => {
            let client = cloud.kugou_mut().client_mut();
            let r = client
                .login_cellphone(&phone, &code)
                .await
                .map_err(kugou_err)?;

            // `apply_login` 会把 token / userid 写进客户端，后续请求才带得上
            client.apply_login(&r);

            let account = KugouAccount {
                token: r.token.clone(),
                userid: r.userid.clone(),
                t_expire_time: r.t_expire_time,
                cover: r.pic.clone(),
                nickname: r.nickname.clone(),
                dfid: client.dfid(),
                url: String::new(),
            };

            remember(config, cloud, NewAccount::Kugou(account))?;
            Ok(true)
        }

        SourceKind::Netease => {
            let client = cloud.netease_mut().client_mut();
            let r = client
                .login_cellphone("", &phone, &code)
                .await
                .map_err(netease_err)?;

            let cookies = r.cookies.join("; ");
            if cookies.is_empty() {
                return Err(CloudError::Invalid("登录成功但没拿到 cookie".into()));
            }

            // 手机号登录的响应里直接带了 profile，不用再问一次
            let body = &r.body;
            let account = NeteaseAccount {
                cookies,
                login_type: 1,
                token: str_at(body, "/token"),
                userid: num_at(body, "/account/id"),
                cover: cover_url(&str_at(body, "/profile/avatarUrl")),
                nickname: str_at(body, "/profile/nickname"),
                url: String::new(),
            };

            remember(config, cloud, NewAccount::Netease(account))?;
            Ok(true)
        }

        _ => Err(CloudError::unsupported("这个音乐源没有短信验证码登录")),
    }
}

/// Navidrome（Subsonic）用户名密码登录
///
/// 校验方式就是拿这套参数打一次 `/ping.view`（见 `SubsonicService::login`），
/// 没有别的登录接口。
pub async fn login_by_navidrome(
    state: &AppState,
    url: String,
    username: String,
    password: String,
    name: String,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;
    by_navidrome(&mut cloud, &state.config, url, username, password, name).await
}

/// Navidrome 登录的核心逻辑
pub async fn by_navidrome(
    cloud: &mut CloudState,
    config: &ConfigStore,
    url: String,
    username: String,
    password: String,
    name: String,
) -> Result<bool, CloudError> {
    // 先按「用户名 + 密码」建一份凭据，用它打 ping
    let mut account = NavidromeAccount {
        u: username,
        p: password,
        name,
        url,
        ..NavidromeAccount::default()
    };

    // ⚠️ 局部变量别叫 `config` —— 会盖住上面那个 `&ConfigStore`
    let sub_config = crate::cloud::subsonic::config_from(&account);
    cloud.subsonic_mut().set_account(sub_config);

    if !cloud.subsonic_mut().login().await.unwrap_or(false) {
        return Err(CloudError::Invalid("连不上，或用户名密码不对".into()));
    }

    // 校验通过：Subsonic 用「盐 + token」比明文密码稳妥，换成那一套再存
    let salt = subsonic::auth::generate_salt();
    let token = subsonic::auth::md5_with_salt(&account.p, &salt);
    account.p = String::new();
    account.s = salt;
    account.t = token;

    remember(config, cloud, NewAccount::Navidrome(account))?;
    Ok(true)
}

// ============================================================
//  内部
// ============================================================

/// 新登录的账号
enum NewAccount {
    Kugou(KugouAccount),
    Netease(NeteaseAccount),
    Navidrome(NavidromeAccount),
}

impl NewAccount {
    fn source(&self) -> SourceKind {
        match self {
            Self::Kugou(_) => SourceKind::Kugou,
            Self::Netease(_) => SourceKind::Netease,
            Self::Navidrome(_) => SourceKind::Navidrome,
        }
    }

    /// 同一个人的身份标识 —— 用来判断「是不是已经有这条账号了」
    fn identity(&self) -> String {
        match self {
            Self::Kugou(a) => a.userid.clone(),
            Self::Netease(a) => a.userid.clone(),
            // Navidrome 同一个用户名可以存在于不同服务器上，得连地址一起比
            Self::Navidrome(a) => format!("{}@{}", a.u, a.url),
        }
    }
}

/// 把新账号记下来：追加（或就地更新）、切过去、落盘
///
/// 返回新账号在该源列表里的下标。
fn remember(
    config: &ConfigStore,
    cloud: &mut CloudState,
    account: NewAccount,
) -> Result<usize, CloudError> {
    let source = account.source();
    let identity = account.identity();

    // 同一个账号重复登录时**就地更新**，不要追加出第二条 ——
    // 否则每次重登都会在账号页多出一行一模一样的。
    let existing = match &account {
        NewAccount::Kugou(_) => cloud
            .accounts
            .data
            .0
            .iter()
            .position(|a| a.userid == identity),
        NewAccount::Netease(_) => cloud
            .accounts
            .data
            .1
            .iter()
            .position(|a| a.userid == identity),
        NewAccount::Navidrome(_) => cloud
            .accounts
            .data
            .2
            .iter()
            .position(|a| format!("{}@{}", a.u, a.url) == identity),
    };

    let index = match (account, existing) {
        (NewAccount::Kugou(a), Some(i)) => {
            cloud.accounts.data.0[i] = a;
            i
        }
        (NewAccount::Kugou(a), None) => {
            cloud.accounts.data.0.push(a);
            cloud.accounts.data.0.len() - 1
        }
        (NewAccount::Netease(a), Some(i)) => {
            cloud.accounts.data.1[i] = a;
            i
        }
        (NewAccount::Netease(a), None) => {
            cloud.accounts.data.1.push(a);
            cloud.accounts.data.1.len() - 1
        }
        (NewAccount::Navidrome(a), Some(i)) => {
            cloud.accounts.data.2[i] = a;
            i
        }
        (NewAccount::Navidrome(a), None) => {
            cloud.accounts.data.2.push(a);
            cloud.accounts.data.2.len() - 1
        }
    };

    cloud.accounts.login = [source.as_index(), index as i32];
    cloud.set_active(source);
    // 让各源的客户端用上新凭据 —— 少了这一步，登录完还是「未登录」状态
    cloud.apply_account_credentials();

    config
        .save_account_data(&cloud.accounts)
        .map_err(|e| CloudError::Io(format!("保存账号失败：{e}")))?;

    Ok(index)
}

/// 网易云扫码成功后拿一次资料
///
/// 扫码的响应里只有 cookie，没有昵称头像 —— 要再问一次 `/nuser/account/get`。
async fn netease_profile(
    client: &mut netease::NetEaseClient,
    cookies: &str,
) -> Result<NeteaseAccount, CloudError> {
    let r = client.user_account(cookies).await.map_err(netease_err)?;
    let body = &r.body;

    Ok(NeteaseAccount {
        cookies: cookies.to_string(),
        login_type: 1,
        token: String::new(),
        userid: num_at(body, "/account/id"),
        cover: cover_url(&str_at(body, "/profile/avatarUrl")),
        nickname: str_at(body, "/profile/nickname"),
        url: String::new(),
    })
}

/// 把裸 base64 补成 data URL
///
/// 酷狗给的是纯 base64，网易云给的是完整 data URL —— 前端只认后者。
fn as_data_url(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    if raw.starts_with("data:") {
        return raw.to_string();
    }
    format!("data:image/png;base64,{raw}")
}

/// 网易云的头像要带尺寸参数（与原实现一致）
fn cover_url(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        format!("{url}?param=500y500")
    }
}

fn str_at(body: &serde_json::Value, pointer: &str) -> String {
    body.pointer(pointer)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

/// 数字字段统一转成字符串（`userid` 在上游是数字，在模型里是字符串）
fn num_at(body: &serde_json::Value, pointer: &str) -> String {
    match body.pointer(pointer) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(v) => v.as_i64().map(|n| n.to_string()).unwrap_or_default(),
        None => String::new(),
    }
}

fn kugou_err(e: kugou::Error) -> CloudError {
    CloudError::Api {
        message: e.to_string(),
        code: None,
        status: 0,
        body: String::new(),
    }
}

fn netease_err(e: netease::Error) -> CloudError {
    CloudError::Api {
        message: e.to_string(),
        code: None,
        status: 0,
        body: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::cloud::{KugouService, NeteaseService, SubsonicService};
    use crate::config::AccountData;
    use crate::paths::AppPaths;

    /// 不带任何账号的调度器 —— 登录测试从「全新状态」开始
    fn cloud() -> CloudState {
        CloudState::new(
            AccountData::default(),
            KugouService::new(kugou::KuGouClient::new(kugou::Platform::Lite)),
            NeteaseService::new(netease::NetEaseClient::new()),
            SubsonicService::new(),
        )
    }

    /// 写到临时目录的配置存储
    fn config(tag: &str) -> ConfigStore {
        let dir = std::env::temp_dir().join(format!("chocolate_login_test_{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        ConfigStore::new(&AppPaths {
            data_dir: dir.clone(),
            music_dir: dir.join("Music"),
            portable: true,
            // 测试不碰系统「文档」目录 —— 免得把真机上那份设备身份导进来
            documents_dir: None,
        })
    }

    /// 酷狗：能取到二维码，且轮询返回一个合法状态
    #[tokio::test]
    #[ignore = "需要联网；cargo test -p chocolatemusic service::login -- --ignored --nocapture"]
    async fn kugou_qr_round_trip() {
        let mut cloud = cloud();

        let qr = qr_create(&mut cloud, SourceKind::Kugou)
            .await
            .expect("取二维码失败");

        println!("酷狗 key = {}，图 {} 字节", qr.key, qr.image.len());
        assert!(!qr.key.is_empty(), "key 不该为空");
        assert!(
            qr.image.starts_with("data:image/png;base64,"),
            "图片该被补成 data URL，实际开头是：{}",
            &qr.image[..qr.image.len().min(40)]
        );
        assert!(qr.image.len() > 500, "二维码图片太小，不像真的");

        let state = qr_poll(&mut cloud, &config("kugou"), SourceKind::Kugou, qr.key)
            .await
            .expect("查扫码状态失败");

        println!("酷狗扫码状态：{state:?}");
        assert!(
            matches!(
                state,
                QrState::Waiting | QrState::Scanned | QrState::Expired
            ),
            "刚取到的码不该直接是 {state:?}"
        );
    }

    /// 网易云：二维码是**本地生成**的（不发请求），所以图一定拿得到
    #[tokio::test]
    #[ignore = "需要联网；cargo test -p chocolatemusic service::login -- --ignored --nocapture"]
    async fn netease_qr_round_trip() {
        let mut cloud = cloud();

        let qr = qr_create(&mut cloud, SourceKind::Netease)
            .await
            .expect("取二维码失败");

        println!("网易云 key = {}，图 {} 字节", qr.key, qr.image.len());
        assert!(!qr.key.is_empty());
        assert!(qr.image.starts_with("data:image/png;base64,"));
        assert!(qr.image.len() > 500);

        let state = qr_poll(&mut cloud, &config("netease"), SourceKind::Netease, qr.key)
            .await
            .expect("查扫码状态失败");

        println!("网易云扫码状态：{state:?}");
        assert!(
            matches!(
                state,
                QrState::Waiting | QrState::Scanned | QrState::Expired
            ),
            "刚取到的码不该直接是 {state:?}"
        );
    }

    /// 没接入扫码的源要给可读错误，而不是 panic
    #[tokio::test]
    async fn qr_is_unsupported_for_navidrome() {
        let mut cloud = cloud();
        let e = qr_create(&mut cloud, SourceKind::Navidrome).await;
        assert!(matches!(e, Err(CloudError::Unsupported(_))), "{e:?}");
    }

    /// Navidrome：连不上要给可读错误，且**不能**把账号存进去
    ///
    /// 打的是本机一个必然拒绝连接的端口，不依赖外网。
    #[tokio::test]
    async fn navidrome_login_fails_cleanly() {
        let mut cloud = cloud();
        let cfg = config("navidrome_fail");

        let r = by_navidrome(
            &mut cloud,
            &cfg,
            "http://127.0.0.1:1".into(),
            "user".into(),
            "pass".into(),
            "本地".into(),
        )
        .await;

        assert!(r.is_err(), "连不上却报告成功了");
        assert!(!cloud.accounts.is_logged_in(), "登录失败不该留下登录态");
        assert!(cloud.accounts.data.2.is_empty(), "登录失败不该把账号存进去");
    }
}
