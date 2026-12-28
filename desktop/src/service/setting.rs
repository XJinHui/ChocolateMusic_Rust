//! 设置读写
//!
//! 对应 Flutter 版 `Management.updateSetting()` / `applyDownloadPath`。
//!
//! ⚠️ `setting.json` 是**用户能直接改的文件**，所以读出来一律先 `clamp_tiers()` ——
//! 手写一个 `qualityTier: 9` 会让界面去取 `['标准','高品','无损'][9]` 拿到 undefined。

use std::path::PathBuf;

use serde::Serialize;

use crate::config::Setting;
use crate::paths::ensure_music_dirs;
use crate::state::AppState;

/// 读设置
pub fn setting_get(state: &AppState) -> Setting {
    let mut setting = state.config.setting();
    setting.clamp_tiers();
    setting
}

/// 整体覆写设置
///
/// 与 Dart 的 `updateSetting()` 一致：整份写回，不做字段级合并。
pub fn setting_update(state: &AppState, setting: Setting) -> Result<Setting, String> {
    let mut setting = setting;
    setting.clamp_tiers();

    state
        .config
        .save_setting(&setting)
        .map_err(|e| format!("写入设置失败：{e}"))?;

    Ok(setting)
}

/// 下载地址的解析结果
///
/// ⚠️ 同样不能漏 `rename_all`：少了它前端读 `info.usingDefault` 会拿到
/// `undefined`，于是「恢复默认」会把默认路径当成**自定义路径**存进去，
/// 那个「默认」角标就再也不出现了。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPathInfo {
    /// 当前**实际生效**的目录
    pub path: String,

    /// 是否跟随默认目录（设置里存的是空串）
    pub using_default: bool,
}

/// 应用新的下载地址
///
/// 传空串表示「恢复默认」。目录不存在会连同 `Lyric` / `.tmp` 一起建出来；
/// 建不出来（路径非法、没有写权限）就返回错误，**不写进设置** ——
/// 与 Flutter 版 `Management.applyDownloadPath` 的返回值语义一致。
pub fn setting_apply_download_path(
    state: &AppState,
    path: String,
) -> Result<DownloadPathInfo, String> {
    let typed = path.trim();
    let using_default = typed.is_empty();

    let target: PathBuf = if using_default {
        state.paths.music_dir.clone()
    } else {
        PathBuf::from(typed)
    };

    ensure_music_dirs(&target)
        .map_err(|e| format!("无法使用该目录（{}）：{e}", target.display()))?;

    // 换过来的目录里可能留着上次下到一半的残骸
    let _ = crate::download::clean_temp(&target);

    let mut setting = state.config.setting();
    // 存空串而不是把默认路径写死进去 —— 以后换了安装位置仍然跟着走
    setting.download_path = if using_default {
        String::new()
    } else {
        typed.to_string()
    };

    state
        .config
        .save_setting(&setting)
        .map_err(|e| format!("写入设置失败：{e}"))?;

    Ok(DownloadPathInfo {
        path: target.display().to_string(),
        using_default,
    })
}
