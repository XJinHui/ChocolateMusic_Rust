//! 下载到同一文件系统的临时目录。写入标签并回读后再发布，避免曲库扫到半首歌。
mod tags;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};
use chocolate_core::{CloudError, Music};
use serde::Serialize;
use tempfile::TempPath;
use tokio::io::AsyncWriteExt;

pub use tags::{SavedTrack, save_track};
pub(crate) use tags::{read_cover, read_lyrics};

#[derive(Debug, Clone, Copy, Serialize, Default)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum Progress {
    #[default]
    Preparing,
    Transferring {
        received: u64,
        /// 服务器未提供文件长度时为 0。
        total: u64,
        bytes_per_second: u64,
    },
    Metadata,
    Writing,
    Indexing,
}

impl Progress {
    pub fn cancellable(self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Transferring { .. } | Self::Metadata
        )
    }
}

pub(crate) const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "wma", "ape",
];
const FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const MAX_COVER: usize = 8 * 1024 * 1024;

pub struct Downloader {
    client: reqwest::Client,
}

impl Downloader {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("构建下载客户端失败");
        Self { client }
    }

    pub async fn receive(
        &self,
        url: &str,
        dir: &Path,
        on_progress: impl Fn(Progress),
    ) -> Result<TempPath, CloudError> {
        let temp = temp_path(dir)?;
        fetch_to(&self.client, url, &temp, on_progress).await?;
        Ok(temp)
    }

    pub async fn cover(&self, url: &str) -> Option<Vec<u8>> {
        cover_bytes(&self.client, url).await
    }
}

/// 界面和标签共用同一套封面请求与大小限制。不要将带鉴权参数的 URL 写入歌曲。
pub async fn cover_bytes(client: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    if url.starts_with("data:image/") {
        let (_, data) = url.split_once(";base64,")?;
        if data.len() > MAX_COVER.div_ceil(3) * 4 {
            return None;
        }
        return STANDARD.decode(data).ok().filter(|b| b.len() <= MAX_COVER);
    }
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_COVER as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MAX_COVER {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

impl Default for Downloader {
    fn default() -> Self {
        Self::new()
    }
}

/// 把歌词写到 `Lyric/` 下
pub fn save_lyrics(dir: &Path, music: &Music, lrc: &str) -> Result<PathBuf, CloudError> {
    if lrc.trim().is_empty() {
        return Err(CloudError::invalid("歌词为空"));
    }

    let lyric_dir = dir.join("Lyric");
    std::fs::create_dir_all(&lyric_dir)
        .map_err(|e| CloudError::Io(format!("创建 {} 失败：{e}", lyric_dir.display())))?;

    let path = lyric_dir.join(format!("{}.lrc", file_stem(music)));
    let temp = temp_path(dir)?;
    std::fs::write(&temp, lrc)
        .map_err(|e| CloudError::Io(format!("写入 {} 失败：{e}", path.display())))?;
    temp.persist(&path)
        .map_err(|e| CloudError::Io(format!("保存 {} 失败：{}", path.display(), e.error)))?;

    Ok(path)
}

/// 这首是不是已经下过了；下过就返回那个文件
///
/// ⚠️ 只比**有没有**，不比音质。Dart 的 `searchMusicData` 想比音质，但它拿
/// `bitrate`（比如 128000）去跟档位（0/1/2）比 —— `128000 < 1` 永远是假，
/// 所以实际行为也是「文件存在就算已下载」。这里保持同样的效果，
/// 等本地库（能读到码率）落地后再做真正的音质比较。
pub fn existing_file(dir: &Path, music: &Music) -> Option<PathBuf> {
    let stem = file_stem(music);
    AUDIO_EXTS
        .iter()
        .map(|ext| dir.join(format!("{stem}.{ext}")))
        .find(|p| p.is_file())
}

/// 清掉 `.tmp/` 里的残骸（上次异常退出留下的）
pub fn clean_temp(dir: &Path) -> std::io::Result<usize> {
    let temp_dir = dir.join(".tmp");
    if !temp_dir.is_dir() {
        return Ok(0);
    }

    let mut removed = 0;
    for entry in std::fs::read_dir(temp_dir)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("music_")
            && name.ends_with(".tmp")
            && entry.file_type().map(|t| t.is_file()).unwrap_or(false)
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }

    Ok(removed)
}

/// 文件名主干：`{歌手} - {歌名}`，非法字符换成 `_`
pub fn file_stem(music: &Music) -> String {
    track_stem(&music.singer, &music.name)
}

pub(crate) fn track_stem(singer: &str, name: &str) -> String {
    sanitize(&format!("{singer} - {name}"))
}

/// 把文件名里 Windows 不接受的字符换掉
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if FORBIDDEN.contains(&c) || (c as u32) < 0x20 {
                '_'
            } else {
                c
            }
        })
        .collect();

    // 结尾的点和空格在 Windows 上会被系统悄悄吃掉，导致「存了却找不到」
    cleaned.trim().trim_end_matches(['.', ' ']).to_string()
}

fn temp_path(dir: &Path) -> Result<TempPath, CloudError> {
    let temp_dir = dir.join(".tmp");
    std::fs::create_dir_all(&temp_dir)
        .map_err(|e| CloudError::Io(format!("创建 {} 失败：{e}", temp_dir.display())))?;
    tempfile::Builder::new()
        .prefix("music_")
        .suffix(".tmp")
        .tempfile_in(&temp_dir)
        .map(|f| f.into_temp_path())
        .map_err(|e| CloudError::Io(format!("创建下载临时文件失败：{e}")))
}

/// 流式下载到指定文件
async fn fetch_to(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    on_progress: impl Fn(Progress),
) -> Result<(), CloudError> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| CloudError::Http(format!("请求失败：{}", e.without_url())))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(CloudError::Http(format!("上游返回 {status}")));
    }

    // 上游没给长度就是 0，前端据此显示「不确定进度」
    let total = resp.content_length().unwrap_or(0);

    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| CloudError::Io(format!("创建 {} 失败：{e}", dest.display())))?;

    let mut received: u64 = 0;
    let mut sampled = 0;
    let mut since = Instant::now();
    let mut speed = 0;
    on_progress(Progress::Transferring {
        received,
        total,
        bytes_per_second: 0,
    });

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| CloudError::Http(format!("下载中断：{}", e.without_url())))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|e| CloudError::Io(format!("写入失败：{e}")))?;

        received += chunk.len() as u64;
        // 合并小块，避免高带宽下载让界面每秒重绘数千次。
        let elapsed = since.elapsed();
        if elapsed >= Duration::from_millis(150) || received == total {
            let current = ((received - sampled) as f64 / elapsed.as_secs_f64().max(0.001)) as u64;
            speed = if speed == 0 {
                current
            } else {
                (speed * 2 + current) / 3
            };
            on_progress(Progress::Transferring {
                received,
                total,
                bytes_per_second: speed,
            });
            since = Instant::now();
            sampled = received;
        }
    }

    file.flush()
        .await
        .map_err(|e| CloudError::Io(format!("刷盘失败：{e}")))?;

    if received == 0 {
        return Err(CloudError::Http("上游返回了空内容".into()));
    }
    if total != 0 && received != total {
        return Err(CloudError::Http("音频文件传输不完整".into()));
    }
    if sampled != received {
        on_progress(Progress::Transferring {
            received,
            total,
            bytes_per_second: speed,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music(name: &str, singer: &str) -> Music {
        Music {
            id: "h1".into(),
            name: name.into(),
            singer: singer.into(),
            singer_id: "s1".into(),
            album: "专辑".into(),
            album_id: "a1".into(),
            time: 200_000,
            cover: String::new(),
        }
    }

    #[test]
    fn invalid_payload_does_not_replace_music() {
        let dir = tempfile::tempdir().unwrap();
        let m = music("标题", "歌手");
        let target = dir.path().join("歌手 - 标题.mp3");
        std::fs::write(&target, b"existing").unwrap();
        let temp = temp_path(dir.path()).unwrap();
        std::fs::write(&temp, b"<html>error</html>").unwrap();
        assert!(save_track(temp, dir.path(), &m, None, None).is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"existing");
        assert_eq!(clean_temp(dir.path()).unwrap(), 0);
    }

    #[test]
    #[ignore = "需要本机 FFmpeg，生成静音样本并验证音频与内嵌标签"]
    fn silent_formats_round_trip() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let cover = include_bytes!("../../../static/favicon.png");
        let lrc = "[00:00.01]第一行\n[00:00.50]第二行";
        let mut failed = vec![];
        for ext in ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aac"] {
            let source = dir.path().join(format!("silent.{ext}"));
            let made = Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=44100:cl=stereo",
                    "-t",
                    "1",
                    "-metadata",
                    "genre=Test",
                ])
                .arg(&source)
                .status()
                .unwrap();
            assert!(made.success(), "{ext}");
            let m = music(ext, "测试艺人");
            let temp = temp_path(dir.path()).unwrap();
            std::fs::copy(&source, &temp).unwrap();
            let result = save_track(temp, dir.path(), &m, Some(cover), Some(lrc));
            let saved = match result {
                Ok(saved) => saved,
                Err(e) => {
                    eprintln!("{ext} 写入失败：{e}");
                    failed.push(ext);
                    continue;
                }
            };
            let decode = |path: &Path| {
                let result = Command::new("ffmpeg")
                    .args(["-v", "error", "-i"])
                    .arg(path)
                    .args(["-map", "0:a:0", "-f", "s16le", "-"])
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{ext} {:?}",
                    String::from_utf8_lossy(&result.stderr)
                );
                result.stdout
            };
            let before = decode(&source);
            let after = decode(&saved.path);
            let valid = saved.tagged
                && saved.path.extension().unwrap() == ext
                && saved.sidecar
                && std::fs::read_to_string(dir.path().join(format!("Lyric/测试艺人 - {ext}.lrc")))
                    .as_deref()
                    .ok()
                    == Some(lrc)
                && read_lyrics(&saved.path).as_deref() == Some(lrc)
                && read_cover(&saved.path).as_deref() == Some(cover.as_slice())
                && !after.is_empty()
                && before == after;
            eprintln!(
                "{ext} 标签={} 封面={} 歌词={} PCM={}/{}",
                saved.tagged,
                saved.cover,
                saved.lyrics,
                before.len(),
                after.len()
            );
            if !valid {
                failed.push(ext);
            }
        }
        assert!(failed.is_empty(), "不兼容的音频格式 {failed:?}");
    }

    #[test]
    fn file_stem_matches_dart() {
        assert_eq!(file_stem(&music("海阔天空", "Beyond")), "Beyond - 海阔天空");
    }

    /// 歌名里的非法字符必须换掉 —— 否则 Windows 上直接保存失败
    #[test]
    fn sanitizes_forbidden_characters() {
        let m = music("AC/DC: 现场?版", "某/人");
        let stem = file_stem(&m);
        assert!(!stem.contains('/'), "{stem}");
        assert!(!stem.contains(':'), "{stem}");
        assert!(!stem.contains('?'), "{stem}");
        assert_eq!(stem, "某_人 - AC_DC_ 现场_版");
    }

    /// 结尾的点和空格会被 Windows 悄悄吃掉
    #[test]
    fn trims_trailing_dots_and_spaces() {
        assert_eq!(sanitize("abc. "), "abc");
        assert_eq!(sanitize("  abc  "), "abc");
    }

    #[test]
    fn finds_existing_file_by_any_audio_ext() {
        let dir = std::env::temp_dir().join("chocolate_download_test_existing");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let m = music("稻香", "周杰伦");
        assert!(existing_file(&dir, &m).is_none(), "还没下过");

        std::fs::write(dir.join("周杰伦 - 稻香.flac"), b"x").unwrap();
        let found = existing_file(&dir, &m).expect("应该能找到");
        assert!(found.ends_with("周杰伦 - 稻香.flac"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同名的非音频文件不算「下过」
    #[test]
    fn ignores_non_audio_files() {
        let dir = std::env::temp_dir().join("chocolate_download_test_nonaudio");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(dir.join("周杰伦 - 稻香.txt"), b"x").unwrap();
        assert!(existing_file(&dir, &music("稻香", "周杰伦")).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_lyrics_into_subdir() {
        let dir = std::env::temp_dir().join("chocolate_download_test_lyric");
        let _ = std::fs::remove_dir_all(&dir);

        let path = save_lyrics(&dir, &music("稻香", "周杰伦"), "[00:01.00]词").unwrap();
        assert!(
            path.ends_with("Lyric/周杰伦 - 稻香.lrc") || path.ends_with("Lyric\\周杰伦 - 稻香.lrc")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[00:01.00]词");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 空歌词不该写出一堆空文件
    #[test]
    fn skips_empty_lyrics() {
        let dir = std::env::temp_dir().join("chocolate_download_test_empty_lyric");
        let _ = std::fs::remove_dir_all(&dir);

        assert!(save_lyrics(&dir, &music("稻香", "周杰伦"), "   ").is_err());
        assert!(!dir.join("Lyric").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleans_temp_files() {
        let dir = std::env::temp_dir().join("chocolate_download_test_temp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".tmp")).unwrap();

        std::fs::write(dir.join(".tmp/music_h1_1.tmp"), b"half").unwrap();
        std::fs::write(dir.join(".tmp/music_h1_2.tmp"), b"half").unwrap();

        std::fs::write(dir.join(".tmp/unrelated.tmp"), b"other").unwrap();
        assert_eq!(clean_temp(&dir).unwrap(), 2);
        assert!(dir.join(".tmp/unrelated.tmp").is_file());
        assert_eq!(clean_temp(&dir).unwrap(), 0, "再清一次不该还有");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
