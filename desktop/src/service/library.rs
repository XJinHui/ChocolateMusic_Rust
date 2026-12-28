//! 本地曲库命令
//!
//! 对应 Flutter 版 `MusicManagement.dart` 的 `scanFolder` / `localMusics`
//! 与 `MusicManagement.localMusics` 的读取。

use chocolate_core::{CloudError, Music};

use crate::library::{LocalHit, ScanReport};
use crate::service::download::download_dir;
use crate::state::AppState;

/// 重新扫一遍下载目录，返回这次的增删情况
///
/// 启动时会自动扫一次；用户在设置页改了下载地址、或自己往目录里丢了文件之后，
/// 由前端调这个命令重新扫。
pub async fn library_scan(state: &AppState) -> Result<ScanReport, CloudError> {
    let dir = download_dir(state);
    let lib = state.library()?;

    lib.scan(&dir)
        .map_err(|e| CloudError::Io(format!("扫描本地曲库失败：{e}")))
}

/// 本地曲库里的全部歌曲
pub async fn library_musics(state: &AppState) -> Result<Vec<Music>, CloudError> {
    let lib = state.library()?;

    lib.musics()
        .map_err(|e| CloudError::Io(format!("读取本地曲库失败：{e}")))
}

/// 按歌名 + 歌手查本地有没有这首歌（对应 Dart 的 `searchMusicData`）
///
/// `tier` 是音质档位：本地已有的档位**低于**它时返回 `null`。
///
/// 两个调用方（与 Dart 里 `searchMusicData` 的两处调用对应）：
/// - **播放**：`player` 拿返回的 `filePath` 直接放本地文件，档位不够才回落云端；
/// - **下载**：判断要不要补下更高音质。
pub async fn library_find(
    state: &AppState,
    name: String,
    singer: String,
    tier: u32,
) -> Result<Option<LocalHit>, CloudError> {
    let lib = state.library()?;

    lib.find(&name, &singer, tier.min(2) as u8)
        .map_err(|e| CloudError::Io(format!("查询本地曲库失败：{e}")))
}

/// 保留用户可编辑的独立歌词，单独复制音频文件时自动读取内嵌歌词。
pub async fn library_lyric(
    state: &AppState,
    name: String,
    singer: String,
) -> Result<Option<String>, CloudError> {
    let lib = state.library()?;
    let hit = lib
        .find(&name, &singer, 0)
        .map_err(|e| CloudError::Io(e.to_string()))?;
    let audio = hit.map(|hit| std::path::PathBuf::from(hit.file_path));
    let sidecar = lib
        .lyric_path(&singer, &name)
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let path = audio.as_ref()?;
            Some(
                path.parent()?
                    .join("Lyric")
                    .join(path.file_name()?)
                    .with_extension("lrc"),
            )
        });
    tokio::task::spawn_blocking(move || {
        sidecar
            .and_then(|path| std::fs::read_to_string(path).ok())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| crate::download::read_lyrics(audio.as_deref()?))
    })
    .await
    .map_err(|e| CloudError::Io(format!("读取本地歌词失败：{e}")))
}
