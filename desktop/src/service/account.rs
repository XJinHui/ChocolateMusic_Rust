//! 账号命令
//!
//! 对应 Flutter 版 `Management.dart` 的 `switchLogin` / `deleteAccount` / `updateAccount`。
//!
//! # 范围
//!
//! 这里只管**已存账号**的列举 / 切换 / 删除。**交互式登录**（扫码、短信验证码、
//! Navidrome 用户名密码）各源流程完全不同，放在后续的登录命令里。

use serde::Serialize;

use chocolate_core::CloudError;

use crate::cloud::SourceKind;
use crate::config::AccountData;
use crate::state::AppState;

/// 一个已存账号
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountEntry {
    pub source: SourceKind,
    /// 在该源账号列表里的下标
    pub index: usize,
    /// 账号在本源里的**稳定标识**
    ///
    /// 酷狗 / 网易云是 `userid`，Navidrome 是用户名 —— 与 Dart 版
    /// `AccountPage` 里 `_accountId('kugou', account.userid, index)` /
    /// `_accountId('navidrome', account.u, index)` 传进去的是同一个东西。
    ///
    pub uid: String,
    pub nickname: String,
    pub cover: String,
    /// 是否为当前登录的账号
    pub current: bool,
}

/// 账号总览
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountOverview {
    /// 各源已存账号
    pub accounts: Vec<AccountEntry>,
    /// 当前登录的账号（未登录为 `null`）
    pub current: Option<AccountEntry>,
}

/// 列举所有已存账号与当前登录状态
pub async fn account_list(state: &AppState) -> Result<AccountOverview, CloudError> {
    let cloud = state.cloud().lock().await;
    Ok(build_overview(&cloud.accounts))
}

/// 切换当前账号
///
/// 切换后会用该账号已存的凭据尝试登录。返回 `false` 表示凭据已失效
/// （调用方应提示重新登录），但**账号已切换**——与 Flutter 版行为一致。
pub async fn account_switch(
    state: &AppState,
    source: SourceKind,
    index: u32,
) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;

    let idx = index as usize;
    if idx >= account_count(&cloud.accounts, source) {
        return Err(CloudError::invalid(format!(
            "{source:?} 账号下标越界: {idx}"
        )));
    }

    cloud.accounts.login = [source.as_index(), index as i32];
    cloud.set_active(source);

    state
        .config
        .save_account_data(&cloud.accounts)
        .map_err(|e| CloudError::Io(e.to_string()))?;

    // 登录 + 续期（酷狗 token / 网易云 Cookie），并把新凭据写回
    //
    // ⚠️ 这里与 Dart 的取舍一致：**登录失败不当成命令失败** ——
    //    「账号切过去了但凭据过期了」是正常结果，界面提示重新登录即可。
    //    网络异常同理，返回 false 让调用方统一处理。
    let ok = cloud.login_active().await.unwrap_or(false);
    if ok {
        // 续期后的凭据要落盘，否则下次启动还是旧的
        state
            .config
            .save_account_data(&cloud.accounts)
            .map_err(|e| CloudError::Io(e.to_string()))?;
    }

    Ok(ok)
}

/// 校验当前账号的登录态，并顺带续期凭据
///
/// 对应 Flutter `Management.init()` 里那句 `await this.login()`：那边每次启动
/// 都会跑一次，各源 `login()` 末尾再 `refreshToken()` —— 酷狗续 token、
/// 网易云续 Cookie。所以 Flutter 版**永远不会出现「显示已登录、实际已过期」**。
///
/// # 返回值的含义
///
/// | 返回 | 含义 | 调用方该做什么 |
/// | --- | --- | --- |
/// | `Ok(true)` | 凭据有效（可能已续期） | 正常进主界面 |
/// | `Ok(false)` | 凭据**确定**失效（token 过期 / 服务端说未登录） | 清登录态，提示重新登录 |
/// | `Err(_)` | **没能查**（网络断了 / 上游异常） | 保持现状，别把用户踢下线 |
///
/// ⚠️ Dart 那边把后两种混在一起（`catch` 里 `return false`），网络抖一下就会
/// 把人登出。这里分开 —— 用户要修的是「假活」，不是「断网即登出」。
pub async fn account_login(state: &AppState) -> Result<bool, CloudError> {
    let mut cloud = state.cloud().lock().await;

    let ok = cloud.login_active().await?;

    if ok {
        state
            .config
            .save_account_data(&cloud.accounts)
            .map_err(|e| CloudError::Io(e.to_string()))?;
    }

    Ok(ok)
}

/// 退出登录（**不删账号**）
///
/// 对应 Flutter 的 `Management.initDisplay()`：把 `login` 置回 `[-1, -1]`，
/// 账号本身留在列表里，用户还能再切回去。
///
/// Dart 那边这个方法还顺带重置了 `playbackState` 并写盘 —— 那一块属于
/// 「切账号时清掉的播放状态没有落盘」，不在本次范围内。
pub async fn account_logout(state: &AppState) -> Result<AccountOverview, CloudError> {
    let mut cloud = state.cloud().lock().await;

    cloud.accounts.login = [-1, -1];

    state
        .config
        .save_account_data(&cloud.accounts)
        .map_err(|e| CloudError::Io(e.to_string()))?;

    Ok(build_overview(&cloud.accounts))
}

/// 删除一个已存账号
///
/// 删的是当前登录账号时，同时清空登录态（等于退出登录），与 Flutter 版一致。
pub async fn account_delete(
    state: &AppState,
    source: SourceKind,
    index: u32,
) -> Result<AccountOverview, CloudError> {
    let mut cloud = state.cloud().lock().await;

    let idx = index as usize;
    if idx >= account_count(&cloud.accounts, source) {
        return Err(CloudError::invalid(format!(
            "{source:?} 账号下标越界: {idx}"
        )));
    }

    let is_current =
        cloud.accounts.login[0] == source.as_index() && cloud.accounts.login[1] == index as i32;

    // 三个源的账号类型不同（字段完全不一样），只能按源分派 ——
    // 强行抽一个统一容器反而要引入枚举包装，得不偿失。
    match source {
        SourceKind::Kugou => {
            cloud.accounts.data.0.remove(idx);
        }
        SourceKind::Netease => {
            cloud.accounts.data.1.remove(idx);
        }
        SourceKind::Navidrome => {
            cloud.accounts.data.2.remove(idx);
        }
        SourceKind::Local => {}
    }

    if is_current {
        // 删掉的是正在用的账号 —— 退出登录
        cloud.accounts.login = [-1, -1];
    } else if cloud.accounts.login[0] == source.as_index() && cloud.accounts.login[1] > index as i32
    {
        // 删的是当前账号**之前**的条目，下标要前移，否则会指向别人
        cloud.accounts.login[1] -= 1;
    }

    state
        .config
        .save_account_data(&cloud.accounts)
        .map_err(|e| CloudError::Io(e.to_string()))?;

    Ok(build_overview(&cloud.accounts))
}

// ============================================================
//  内部
// ============================================================

fn account_count(data: &AccountData, source: SourceKind) -> usize {
    data.data.len_of(source)
}

pub fn build_overview(data: &AccountData) -> AccountOverview {
    let mut accounts = Vec::new();

    for (i, a) in data.data.0.iter().enumerate() {
        accounts.push(AccountEntry {
            source: SourceKind::Kugou,
            index: i,
            uid: a.userid.clone(),
            nickname: a.nickname.clone(),
            cover: a.cover.clone(),
            current: data.login == [0, i as i32],
        });
    }

    for (i, a) in data.data.1.iter().enumerate() {
        accounts.push(AccountEntry {
            source: SourceKind::Netease,
            index: i,
            uid: a.userid.clone(),
            nickname: a.nickname.clone(),
            cover: a.cover.clone(),
            current: data.login == [1, i as i32],
        });
    }

    for (i, a) in data.data.2.iter().enumerate() {
        accounts.push(AccountEntry {
            source: SourceKind::Navidrome,
            index: i,
            // Dart 那边 Navidrome 的标识用的就是用户名（`account.u`）
            uid: a.u.clone(),
            nickname: a.name.clone(),
            cover: String::new(),
            current: data.login == [2, i as i32],
        });
    }

    let current = accounts.iter().find(|e| e.current).map(|e| AccountEntry {
        source: e.source,
        index: e.index,
        uid: e.uid.clone(),
        nickname: e.nickname.clone(),
        cover: e.cover.clone(),
        current: true,
    });

    AccountOverview { accounts, current }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::accounts::{KugouAccount, NavidromeAccount, NeteaseAccount};

    fn kugou(userid: &str, nickname: &str) -> KugouAccount {
        KugouAccount {
            token: String::new(),
            userid: userid.into(),
            t_expire_time: 0,
            cover: String::new(),
            nickname: nickname.into(),
            dfid: String::new(),
            url: String::new(),
        }
    }

    /// `uid` 必须跟着**账号 ID** 走，不能是昵称 —— 界面拿它当列表 key，
    /// 昵称重复会让账号页的 `{#each}` 撞 key 而中断渲染。
    #[test]
    fn uid_is_the_account_identity_not_the_nickname() {
        let mut data = AccountData::default();

        // 同一源下两个账号，昵称一模一样
        data.data.0.push(kugou("10001", "听歌的人"));
        data.data.0.push(kugou("10002", "听歌的人"));
        data.login = [0, 1];

        let overview = build_overview(&data);
        let uids: Vec<&str> = overview.accounts.iter().map(|a| a.uid.as_str()).collect();
        assert_eq!(uids, vec!["10001", "10002"], "两个账号的 uid 必须不同");
        assert_eq!(overview.accounts[0].nickname, "听歌的人");

        let current = overview.current.expect("当前账号应存在");
        assert_eq!(current.uid, "10002");
        assert_eq!(current.index, 1);
    }

    /// 三个源各自的标识来源：酷狗 / 网易云取 `userid`，Navidrome 取用户名
    #[test]
    fn uid_sources_match_flutter() {
        let mut data = AccountData::default();

        data.data.1.push(NeteaseAccount {
            cookies: String::new(),
            login_type: 1,
            token: String::new(),
            userid: "20001".into(),
            cover: String::new(),
            nickname: "网易云用户".into(),
            url: String::new(),
        });
        data.data.2.push(NavidromeAccount {
            u: "admin".into(),
            name: "家里的服务器".into(),
            url: "http://nas.local".into(),
            ..Default::default()
        });

        let overview = build_overview(&data);
        let by_source: Vec<(SourceKind, &str, &str)> = overview
            .accounts
            .iter()
            .map(|a| (a.source, a.uid.as_str(), a.nickname.as_str()))
            .collect();

        assert_eq!(
            by_source,
            vec![
                (SourceKind::Netease, "20001", "网易云用户"),
                // ⚠️ 标识是用户名，昵称是显示名 —— Dart 那边也是这么分的
                (SourceKind::Navidrome, "admin", "家里的服务器"),
            ]
        );
    }
}
