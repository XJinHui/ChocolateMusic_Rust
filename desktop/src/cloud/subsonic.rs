//! Navidrome 音乐源接线
//!
//! [`CloudService`] 的实现**整个在 `crates/subsonic`** —— 它是纯库，只依赖
//! `chocolate-core`，不能反过来依赖 desktop。所以这个模块只做两件 desktop
//! 侧的事：
//!
//! 1. 把 crate 的 [`SubsonicService`] 重新导出，让 `cloud::` 命名空间下四个源
//!    看起来一致；
//! 2. 把账号层的 [`NavidromeAccount`] 转成 crate 的 [`SubsonicConfig`] ——
//!    凭据结构的转换放在接线层，避免 crate 依赖 desktop。
//!
//! [`CloudService`]: chocolate_core::CloudService

pub use ::subsonic::{SubsonicConfig, SubsonicService};

use crate::config::accounts::NavidromeAccount;

/// `NavidromeAccount` → `SubsonicConfig`
///
/// 字段一一对应（两边都沿用 Subsonic 的短名，见各自定义）。
pub fn config_from(account: &NavidromeAccount) -> SubsonicConfig {
    SubsonicConfig {
        user: account.u.clone(),
        token: account.t.clone(),
        password: account.p.clone(),
        salt: account.s.clone(),
        version: account.v.clone(),
        client: account.c.clone(),
        format: account.f.clone(),
        url: account.url.clone(),
        name: account.name.clone(),
    }
}
