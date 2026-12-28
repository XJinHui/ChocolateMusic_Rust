//! 下载、写入音频标签并更新本地曲库。
use std::{path::PathBuf, time::Duration};

use crate::download::{self, Progress};
use crate::state::AppState;
use chocolate_core::{CloudError, CloudService, Music};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum DownloadOutcome {
    Downloaded {
        path: String,
        lyrics: bool,
        sidecar: bool,
        cover: bool,
        tagged: bool,
    },
    Exists {
        path: String,
    },
    Cancelled,
}

pub async fn download_music(
    on_progress: impl Fn(Progress),
    state: &AppState,
    music: Music,
    quality: Option<u32>,
) -> Result<DownloadOutcome, CloudError> {
    download_with_cancel(on_progress, state, music, quality, std::future::pending()).await
}

/// 取消仅在网络请求阶段生效，避免歌曲已落盘而界面显示取消。
pub async fn download_with_cancel(
    on_progress: impl Fn(Progress),
    state: &AppState,
    music: Music,
    quality: Option<u32>,
    cancel: impl Future<Output = ()>,
) -> Result<DownloadOutcome, CloudError> {
    let dir = download_dir(state);
    let tier = quality.unwrap_or(0).min(2) as u8;
    let existing = match state.library() {
        Ok(lib) => lib
            .find(&music.name, &music.singer, tier)
            .ok()
            .flatten()
            .map(|hit| PathBuf::from(hit.file_path)),
        Err(_) => download::existing_file(&dir, &music),
    };
    if let Some(path) = existing.filter(|p| p.is_file()) {
        return Ok(DownloadOutcome::Exists {
            path: path.display().to_string(),
        });
    }

    let receive = async {
        let url = {
            let mut cloud = state.cloud().lock().await;
            cloud
                .active()
                .await?
                .get_music_url(&music.id, tier.into())
                .await?
        };
        if url.is_empty() {
            return Err(CloudError::invalid("当前音质不可下载，请更换音质重试"));
        }
        let audio = async {
            let file = state.downloader.receive(&url, &dir, &on_progress).await?;
            on_progress(Progress::Metadata);
            Ok(file)
        };
        let metadata = async {
            let (cover, lyrics) = tokio::join!(
                state.downloader.cover(&music.cover),
                tokio::time::timeout(Duration::from_secs(12), fetch_lyric(state, &music))
            );
            Ok((cover, lyrics.ok().flatten()))
        };
        tokio::try_join!(audio, metadata)
    };
    let (source, (cover, lyrics)) = tokio::select! {
        biased;
        _ = cancel => return Ok(DownloadOutcome::Cancelled),
        result = receive => result?,
    };

    on_progress(Progress::Writing);
    let track = music.clone();
    let saved = tokio::task::spawn_blocking(move || {
        download::save_track(source, &dir, &track, cover.as_deref(), lyrics.as_deref())
    })
    .await
    .map_err(|e| CloudError::Io(format!("写入歌曲失败：{e}")))??;

    on_progress(Progress::Indexing);
    if let Ok(lib) = state.library()
        && let Err(e) = lib.index_download(&saved.path, &music, saved.cover)
    {
        eprintln!("[download] 索引更新失败，下一次扫描时重试：{e}");
    }
    Ok(DownloadOutcome::Downloaded {
        path: saved.path.display().to_string(),
        lyrics: saved.lyrics,
        sidecar: saved.sidecar,
        cover: saved.cover,
        tagged: saved.tagged,
    })
}

/// 当前生效的下载目录
///
/// 设置里填了就用它，空串表示跟随默认（exe 同级的 `Music/`）。
///
/// 本地曲库也扫这个目录，所以是 `pub(crate)`。
pub fn download_dir(state: &AppState) -> PathBuf {
    let configured = state.config.setting().download_path;
    if configured.trim().is_empty() {
        state.paths.music_dir.clone()
    } else {
        PathBuf::from(configured)
    }
}

/// 取歌词；失败就返回 None（调用方不把它当下载失败）
async fn fetch_lyric(state: &AppState, music: &Music) -> Option<String> {
    let mut cloud = state.cloud().lock().await;
    let svc: &dyn CloudService = cloud.active().await.ok()?;
    svc.get_lyric(&music.id).await.ok()
}
