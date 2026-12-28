//! 播放状态与推荐缓存的读写
//!
//! 对应 Flutter 版 `FileManage` 里的 `read/writePlaybackState` 与
//! `read/writeRecommendListDate`（`data/playback-state.json` /
//! `data/recommendListDate.json`）。
//!
//! 文件名、键名、编码都与 Dart 一致，共用同一个 `data/` 目录时可以互相读。

use chocolate_core::RecommendList;

use crate::cloud::SourceKind;
use crate::config::PlaybackState;
use crate::state::AppState;

// ============================================================
//  播放状态
// ============================================================

/// 读上次的播放状态
///
/// 与 Dart 一样：文件不存在就写一份默认的，解析失败用默认值但保留原文件。
pub fn playback_get(state: &AppState) -> PlaybackState {
    state.config.playback_state()
}

/// 写播放状态
///
/// ⚠️ 与 Dart 一致：**失败只记日志，不抛给前端**。播放状态是「下次打开时好看一点」
/// 的东西，为它弹一个错误框不值当。
pub fn playback_save(state: &AppState, value: PlaybackState) {
    if let Err(e) = state.config.save_playback_state(&value) {
        eprintln!("[playback] 保存播放状态失败: {e}");
    }
}

// ============================================================
//  推荐缓存
// ============================================================

/// 读某个源的推荐缓存（没有就返回 `null`）
pub fn recommend_cache_get(state: &AppState, source: SourceKind) -> Option<RecommendList> {
    let cache = state.config.recommend_cache();
    let list = cache.get(source.as_index() as usize)?;

    // 三条都空的缓存没有意义（比如刚建的文件），当成没有
    let empty = list.music.is_empty()
        && list.singer.is_empty()
        && list.album.is_empty()
        && list.playlist.is_empty();

    (!empty).then(|| list.clone())
}

/// 写某个源的推荐缓存
///
/// ⚠️ 落盘前由 [`ConfigStore::save_recommend_cache`] 补齐到 3 个元素 ——
/// Dart 的 `recommendListDate` 是定长 3 的，按下标取，短了会越界。
pub fn recommend_cache_save(
    state: &AppState,
    source: SourceKind,
    list: RecommendList,
) -> Result<(), String> {
    let mut cache = state.config.recommend_cache();
    let index = source.as_index() as usize;

    // 补齐到该源的下标（文件可能只有前几个源）
    if cache.len() <= index {
        cache.resize(index + 1, RecommendList::default());
    }
    cache[index] = list;

    state
        .config
        .save_recommend_cache(&cache)
        .map_err(|e| format!("写入推荐缓存失败：{e}"))
}
