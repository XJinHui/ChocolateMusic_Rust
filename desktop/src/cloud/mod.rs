//! 音乐源调度
//!
//! 持有各源的客户端实例，按当前登录的账号决定用哪个。
//! 对应 Flutter 版 `Management.dart` 里 `cloud` / `KuGouCloud` / `NeteasecloudCloud` /
//! `NavidromeCloud` 那几个字段。
//!
//! # 为什么保留全部实例而不是只留激活的那个
//!
//! 每个源的客户端都持有**设备身份**与**本地缓存**（歌单列表、收藏 hash）。
//! 切换账号时如果销毁重建，设备身份要重新注册、缓存全部作废 —— 酷狗的风控
//! 尤其在意设备一致性。所以四个实例常驻，只切「当前用哪个」。

pub mod kugou;
pub mod netease;
pub mod subsonic;

use serde::{Deserialize, Serialize};

use chocolate_core::{CloudError, CloudService, Result};

use crate::config::{AccountData, KugouAccount};

pub use kugou::KugouService;
pub use netease::NeteaseService;
pub use subsonic::SubsonicService;

/// 音乐源种类
///
/// 数值顺序与 Flutter 版 `AccountData.login[0]` 的约定一致
/// （0 酷狗 / 1 网易云 / 2 Navidrome / 3 本地）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Kugou,
    Netease,
    Navidrome,
    Local,
}

impl SourceKind {
    /// 对应 Flutter 版 `AccountData.login[0]` 的数值
    pub fn as_index(self) -> i32 {
        match self {
            Self::Kugou => 0,
            Self::Netease => 1,
            Self::Navidrome => 2,
            Self::Local => 3,
        }
    }

    /// 由 `AccountData.login[0]` 的数值还原
    pub fn from_index(i: i32) -> Option<Self> {
        match i {
            0 => Some(Self::Kugou),
            1 => Some(Self::Netease),
            2 => Some(Self::Navidrome),
            3 => Some(Self::Local),
            _ => None,
        }
    }

    /// 界面上显示的源名
    ///
    /// ⚠️ 这四个字面量必须与各源 `CloudService::source_name()` 一致 ——
    /// `display_name_matches_the_services` 那条测试钉着这件事。
    /// 之所以要有第二份，是因为 [`CloudState::active_name`] 得在**未登录**时也能
    /// 给出名字，而那时拿不到 `&dyn CloudService`（闸门挡着）。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Kugou => "酷狗音乐",
            Self::Netease => "网易云",
            Self::Navidrome => "Navidrome",
            Self::Local => "本地",
        }
    }
}

/// 各源客户端 + 账号数据 + 当前激活的源
pub struct CloudState {
    /// 账号数据（登录状态与各源账号列表）
    ///
    /// 放在这里而不是单独一个锁：切源时两者必须一起变，
    /// 分两个锁既容易死锁，也容易读到不一致的中间态。
    pub accounts: AccountData,

    kugou: KugouService,
    netease: NeteaseService,
    subsonic: SubsonicService,

    active: SourceKind,
}

impl CloudState {
    pub fn new(
        accounts: AccountData,
        kugou: KugouService,
        netease: NeteaseService,
        subsonic: SubsonicService,
    ) -> Self {
        // 有登录记录就用记录里的源，否则默认酷狗
        //
        // ⚠️ 「默认酷狗」只是个**站位**：未登录时 [`active`](Self::active) 会直接返回
        //    `NotLoggedIn`，这个值取不到任何数据。它只影响 `active_kind()` /
        //    `active_name()` 这两个纯本地查询。
        let active = accounts.current_source().unwrap_or(SourceKind::Kugou);

        let mut state = Self {
            accounts,
            kugou,
            netease,
            subsonic,
            active,
        };

        // 把已存账号的凭据灌进各源客户端的本地状态
        state.apply_account_credentials();
        state
    }

    /// 把 `accounts` 里当前账号的凭据同步到各源客户端
    ///
    /// 登录、切换账号、删除账号之后都要调一次，否则客户端还在用上一个账号的
    /// token / cookie。
    ///
    /// ⚠️ **未登录时这里什么都不做**（`index < 0` 直接返回），但各源客户端内部
    /// 仍可能留着上次的凭据 —— 酷狗尤其明显，它的 token 存在身份文件里，
    /// `with_identity_file` 一构造就读了进来。真正拦住这些凭据的是
    /// [`CloudState::active`] 那道登录闸门：未登录时根本发不出请求。
    pub fn apply_account_credentials(&mut self) {
        let [source, index] = self.accounts.login;

        // ⚠️ 不要写 `index.max(0)` —— 那会在「登录态不一致」（源类型有效但下标为 -1）
        //    时**静默取第 0 个账号**，用别人的凭据发请求。宁可什么都不灌。
        if index < 0 {
            return;
        }
        let idx = index as usize;

        match SourceKind::from_index(source) {
            // 网易云：Cookie 认证，凭据要显式传给它
            Some(SourceKind::Netease) => {
                if let Some(a) = self.accounts.data.1.get(idx) {
                    self.netease
                        .set_account(a.cookies.clone(), a.userid.clone());
                }
            }

            // Navidrome：凭据（u/t/p/s/v/c/f/url）由接线层转成 `SubsonicConfig`
            Some(SourceKind::Navidrome) => {
                if let Some(a) = self.accounts.data.2.get(idx) {
                    self.subsonic.set_account(subsonic::config_from(a));
                }
            }

            // 酷狗的凭据在它自己的身份文件里，由 `KuGouClient::with_identity_file`
            // 载入，这里不需要再灌。
            _ => {}
        }
    }

    pub fn active_kind(&self) -> SourceKind {
        self.active
    }

    /// 当前源的显示名 —— **不受登录闸门影响**
    ///
    /// 与 [`active_kind`](Self::active_kind) 一样是纯本地信息：只是「当前选的是哪个源」，
    /// 不是任何用户数据。所以未登录时也该给得出来，不该跟着 [`active`](Self::active)
    /// 一起返回 `NotLoggedIn`。
    pub fn active_name(&self) -> &'static str {
        self.active.display_name()
    }

    /// 切换当前音乐源
    ///
    /// 只改「当前用哪个」，各源客户端实例都保留 —— 它们持有设备身份与本地缓存，
    /// 销毁重建会让酷狗的风控信誉归零。
    pub fn set_active(&mut self, kind: SourceKind) {
        self.active = kind;
        self.apply_account_credentials();
    }

    /// 取当前激活的源，并确保它已准备好发请求
    ///
    /// `prepare` 是幂等的（酷狗只是检查 `dfid` 是否存在），所以每条命令都调一次
    /// 不会有额外开销。
    ///
    /// # ⚠️ 未登录 = 整个云端不可用
    ///
    /// 这是「没有登录就没有数据」的**唯一闸门**。Flutter 版靠的是
    /// `Management.dart` 里那个 `late CloudService cloud` —— 它只在登录成功路径上
    /// 被绑定，未登录时读它是 `LateInitializationError`，所以所有远端数据天然拿不到。
    ///
    /// Rust 这边结构不同：四个源实例**常驻**（它们持有设备身份与本地缓存，销毁重建会
    /// 让酷狗的风控信誉归零），没有「未初始化」这个状态可用。所以把那条保证显式化成
    /// 这一道判断。
    ///
    /// 放在这里而不是每条命令里，是因为所有云端命令都从这一个入口拿服务 ——
    /// 推荐、搜索、歌手、专辑、详情、歌单、收藏、播放地址、歌词、下载全部覆盖。
    ///
    /// ⚠️ **这道闸门同时堵住了身份文件里的凭据**：`data/kugou_identity.json` 里存着
    /// `token` / `userid`，而 `Transport::default_params()` 会把它们塞进每一个请求。
    /// `account_logout` 只改 `accountData.json` 的 `login`，从不碰那个文件 —— 没有这道
    /// 闸门的话，退出登录之后请求照样带着上一个账号的 token 发出去。
    ///
    /// ⚠️ 反过来，**不要去清身份文件里的 account**：`register_device()` 成功后会
    /// `save_session()`（`crates/kugou/src/client.rs`），会把清空后的 account 写回文件，
    /// 等于永久抹掉用户的 token。挡住请求就够了。
    pub async fn active(&mut self) -> Result<&mut dyn CloudService> {
        if !self.accounts.is_logged_in() {
            return Err(CloudError::NotLoggedIn);
        }

        // 尚未接入的源返回可读错误，而不是 panic —— 前端点一下不该让进程挂掉
        let svc: &mut dyn CloudService = match self.active {
            SourceKind::Kugou => &mut self.kugou,
            SourceKind::Netease => &mut self.netease,
            SourceKind::Navidrome => &mut self.subsonic,
            other => return Err(not_wired(other)),
        };

        svc.prepare().await?;
        Ok(svc)
    }

    /// 登录当前账号，并把**续期后的凭据写回** `accounts`
    ///
    /// 对应 Flutter 的 `Management.login()` → 各源 `login()`：那边每个源的
    /// `login()` 末尾都会 `refreshToken()` —— 酷狗续 token、网易云续 Cookie ——
    /// 再由 `updateAccountData()` 落盘。而 `Management.init()` 每次启动都会
    /// 调一次 `login()`，所以那边**永远不会出现「显示已登录、实际已过期」**。
    ///
    /// 这里把「判过期 → 登录 → 续期 → 写回内存」收在一个方法里，调用方只需要
    /// 负责把 `accounts` 存盘。
    ///
    /// 返回 `false` 表示凭据已失效，调用方应清登录态（对应 Dart 的 `initDisplay()`）。
    pub async fn login_active(&mut self) -> Result<bool> {
        let [source, index] = self.accounts.login;

        // ⚠️ 不要 `index.max(0)` —— 那会在「登录态不一致」时**拿别人的凭据去登录**
        if index < 0 {
            return Ok(false);
        }
        let idx = index as usize;

        match SourceKind::from_index(source) {
            Some(SourceKind::Kugou) => {
                // ① token 过期直接判未登录（Dart 的 `t_expire_time < now && != 0`）。
                //    不判的话应用照样显示「已登录」，但所有请求都报上游错误。
                if self
                    .accounts
                    .data
                    .0
                    .get(idx)
                    .is_some_and(|a| a.is_token_expired())
                {
                    println!("[kugou] token 已过期，需要重新登录");
                    return Ok(false);
                }

                self.kugou.prepare().await?;
                let ok = self.kugou.login().await?;

                // ② 成功后续一次 token（Dart `login()` 末尾的 `refreshToken()`）
                if ok
                    && let Some(r) = self.kugou.refresh_login_token().await
                    && let Some(a) = self.accounts.data.0.get_mut(idx)
                {
                    merge_kugou_refresh(a, r);
                }

                Ok(ok)
            }

            Some(SourceKind::Netease) => {
                self.netease.prepare().await?;
                let ok = self.netease.login().await?;

                // ③ 只有手机登录（`loginType == 1`）才续 Cookie —— 扫码登录的
                //    Cookie 是长效的。判据与 Dart 一致。
                let login_type = self.accounts.data.1.get(idx).map_or(0, |a| a.login_type);
                if ok
                    && login_type == 1
                    && let Some(cookie) = self.netease.refresh_login_cookie().await
                    && let Some(a) = self.accounts.data.1.get_mut(idx)
                {
                    a.cookies = cookie;
                }

                Ok(ok)
            }

            Some(SourceKind::Navidrome) => {
                self.subsonic.prepare().await?;
                self.subsonic.login().await
            }

            _ => Ok(false),
        }
    }

    /// 酷狗客户端 —— **逃生口**
    ///
    /// 扫码登录、领 VIP 这类酷狗独有的能力不在统一接口里，需要它们的命令
    /// 从这里拿底层服务。
    pub fn kugou_mut(&mut self) -> &mut KugouService {
        &mut self.kugou
    }

    /// 网易云客户端 —— **逃生口**（扫码登录、广告免费听等）
    pub fn netease_mut(&mut self) -> &mut NeteaseService {
        &mut self.netease
    }

    /// Navidrome 客户端 —— **逃生口**（用户名密码登录）
    pub fn subsonic_mut(&mut self) -> &mut SubsonicService {
        &mut self.subsonic
    }
}

/// 当前源未接入时的统一错误
///
/// 让「尚未实现」在命令层表现为一个可读错误，而不是 panic。
pub fn not_wired(kind: SourceKind) -> CloudError {
    CloudError::unsupported(format!("音乐源 {kind:?} 尚未接入"))
}

/// 把一次 `/login/token` 的结果并进账号
///
/// 逐字段判断非空才覆盖 —— 刷新接口在风控命中时可能回一个半空的对象，
/// 无条件覆盖会把刚拿到的 token / 昵称抹成空串。这与
/// `KuGouClient::apply_login` 的取舍一致。
///
/// `t_expire_time` 例外：它**该**被原样接受（包括 0），因为刷新这件事的意义
/// 就是更新它。
///
/// 扫码登录与「启动时续期」两条路径共用（见 [`CloudState::login_active`]）。
///
/// ⚠️ `::kugou` 前面的两个冒号不能省 —— 本模块里也有一个 `pub mod kugou`，
/// 不加的话 `kugou::LoginResult` 会解析到那个子模块上。
pub(crate) fn merge_kugou_refresh(account: &mut KugouAccount, r: ::kugou::LoginResult) {
    if !r.token.is_empty() {
        account.token = r.token;
    }
    if !r.userid.is_empty() {
        account.userid = r.userid;
    }
    if !r.nickname.is_empty() {
        account.nickname = r.nickname;
    }
    if !r.pic.is_empty() {
        account.cover = r.pic;
    }
    account.t_expire_time = r.t_expire_time;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::accounts::KugouAccount;

    /// 造一个 `CloudState`，身份文件落在**临时目录**
    ///
    /// ⚠️ 不能指到真的 `data/`：`KuGouClient::with_identity_file` 会**写**身份文件
    /// （文件不存在就生成一份），拿真目录跑测试会把用户的设备身份换掉。
    ///
    /// 三个客户端构造时都不联网，`active()` 在闸门处就返回了，也不会走到 `prepare()`。
    fn state(accounts: AccountData, tag: &str) -> CloudState {
        let dir = std::env::temp_dir().join(format!("chocolate_cloud_test_{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        CloudState::new(
            accounts,
            KugouService::new(::kugou::KuGouClient::with_identity_file(
                ::kugou::Platform::Lite,
                dir.join("kugou_identity.json"),
            )),
            NeteaseService::new(::netease::NetEaseClient::with_identity_file(
                dir.join("netease_identity.json"),
            )),
            SubsonicService::new(),
        )
    }

    fn logged_in_kugou() -> AccountData {
        let mut data = AccountData::default();
        data.data.0.push(KugouAccount {
            token: "t".into(),
            userid: "999187607".into(),
            t_expire_time: 0,
            cover: String::new(),
            nickname: "听歌的人".into(),
            dfid: String::new(),
            url: String::new(),
        });
        data.login = [0, 0];
        data
    }

    /// **本文件的核心回归闸门**：未登录时整个云端不可用
    ///
    /// 对应 Flutter 里 `management.cloud` 未绑定 → 读它抛 `LateInitializationError`。
    /// 少了这条，退出登录之后请求仍会带着身份文件里的旧 token 打出去。
    #[tokio::test]
    async fn logged_out_makes_the_whole_cloud_unavailable() {
        let mut s = state(AccountData::default(), "logged_out");

        assert!(
            matches!(s.active().await, Err(CloudError::NotLoggedIn)),
            "未登录时 active() 必须返回 NotLoggedIn"
        );
    }

    /// 「登录态不一致」（源类型有效但下标为 -1）也算未登录
    ///
    /// `AccountData::is_logged_in()` 要求两栏都 `>= 0`。只判 `login[0]` 的话，
    /// 这种半截状态会带着 `data[0][-1]` 的越界风险放行。
    #[tokio::test]
    async fn half_set_login_state_is_still_logged_out() {
        let mut accounts = logged_in_kugou();
        accounts.login = [0, -1];

        let mut s = state(accounts, "half_set");
        assert!(matches!(s.active().await, Err(CloudError::NotLoggedIn)));
    }

    /// 源名是纯本地信息，**不受**登录闸门影响
    ///
    /// 它只是「当前选的是哪个源」，未登录时界面照样要显示得出来。
    #[test]
    fn source_name_survives_the_gate() {
        let s = state(AccountData::default(), "name_logged_out");
        assert_eq!(s.active_name(), "酷狗音乐", "未登录时默认站位是酷狗");
        assert_eq!(s.active_kind(), SourceKind::Kugou);

        let s = state(logged_in_kugou(), "name_logged_in");
        assert_eq!(s.active_name(), "酷狗音乐");
    }

    /// `SourceKind::display_name()` 与各源 `CloudService::source_name()` 必须一致
    ///
    /// 两者是分开写的字面量（`display_name` 得在未登录、拿不到 `&dyn CloudService`
    /// 时也能用），这条测试把重复钉住 —— 改了一边忘了另一边会在这里红。
    ///
    /// ⚠️ `SubsonicService::source_name` 在 `crates/subsonic` 里，那个 crate 不能
    /// 反过来依赖 desktop，所以没法让 `display_name` 直接委托过去。
    #[test]
    fn display_name_matches_the_services() {
        assert_eq!(
            SourceKind::Kugou.display_name(),
            KugouService::new(::kugou::KuGouClient::new(::kugou::Platform::Lite)).source_name()
        );
        assert_eq!(
            SourceKind::Netease.display_name(),
            NeteaseService::new(::netease::NetEaseClient::with_identity_file(
                std::env::temp_dir().join("chocolate_cloud_test_display_name_netease.json"),
            ))
            .source_name()
        );
        assert_eq!(
            SourceKind::Navidrome.display_name(),
            SubsonicService::new().source_name()
        );
    }
}
