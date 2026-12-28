//! 标签写入仅操作临时副本。格式或标签不兼容时保留原始音频。
use super::{CloudError, Music, Path, PathBuf, TempPath, file_stem, save_lyrics, temp_path};
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::{FileType, TaggedFile, TaggedFileExt},
    picture::{Picture, PictureType},
    probe::Probe,
    tag::{Accessor, ItemKey, Tag, TagExt, TagType},
};

pub struct SavedTrack {
    pub path: PathBuf,
    pub tagged: bool,
    pub cover: bool,
    pub lyrics: bool,
    pub sidecar: bool,
}

fn read(path: &Path, artwork: bool) -> Option<TaggedFile> {
    Probe::open(path)
        .ok()?
        .guess_file_type()
        .ok()?
        .options(
            ParseOptions::new()
                .read_properties(false)
                .read_cover_art(artwork),
        )
        .read()
        .ok()
}

fn lyrics_in(file: &TaggedFile) -> Option<&str> {
    [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
        .into_iter()
        .flat_map(|key| file.tags().iter().flat_map(move |tag| tag.get_strings(key)))
        .find(|value| !value.trim().is_empty())
}

pub(crate) fn read_lyrics(path: &Path) -> Option<String> {
    lyrics_in(&read(path, false)?).map(str::to_owned)
}

fn picture_in(file: &TaggedFile) -> Option<&Picture> {
    file.tags()
        .iter()
        .find_map(|tag| tag.get_picture_type(PictureType::CoverFront))
        .or_else(|| file.tags().iter().find_map(|tag| tag.pictures().first()))
}

pub(crate) fn read_cover(path: &Path) -> Option<Vec<u8>> {
    let file = read(path, true)?;
    let picture = picture_in(&file)?;
    (picture.data().len() <= super::MAX_COVER).then(|| picture.data().to_vec())
}

fn front_cover(bytes: &[u8]) -> Option<Picture> {
    // MP4、FLAC 和常见播放器对 JPEG / PNG 的支持最好，其他封面转成 PNG。
    let format = image::guess_format(bytes).ok()?;
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 24_000_000 {
        return None;
    }
    let mut png = std::io::Cursor::new(Vec::new());
    let mut data = if matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        bytes
    } else {
        image::load_from_memory(bytes)
            .ok()?
            .write_to(&mut png, image::ImageFormat::Png)
            .ok()?;
        if png.get_ref().len() > super::MAX_COVER {
            return None;
        }
        png.get_ref().as_slice()
    };
    let mut picture = Picture::from_reader(&mut data).ok()?;
    picture.set_pic_type(PictureType::CoverFront);
    Some(picture)
}

fn extension(kind: FileType) -> Option<&'static str> {
    Some(match kind {
        FileType::Mpeg => "mp3",
        FileType::Flac => "flac",
        FileType::Mp4 => "m4a",
        FileType::Aac => "aac",
        FileType::Vorbis => "ogg",
        FileType::Opus => "opus",
        FileType::Wav => "wav",
        FileType::Ape => "ape",
        _ => return None,
    })
}

fn write_tags(
    path: &Path,
    mut file: TaggedFile,
    music: &Music,
    cover: Option<Picture>,
    lyrics: Option<&str>,
) -> Result<(bool, bool), String> {
    let kind = file.primary_tag_type();
    let mut tag = file.remove(kind).unwrap_or_else(|| Tag::new(kind));
    if !music.name.trim().is_empty() {
        tag.set_title(music.name.clone());
    }
    if !music.singer.trim().is_empty() {
        tag.set_artist(music.singer.clone());
    }
    if !music.album.trim().is_empty() {
        tag.set_album(music.album.clone());
    }
    if let Some(text) = lyrics {
        // ID3v2 用 USLT 存放完整 LRC 文本，保留时间戳与逐行翻译。
        let key = if kind == TagType::Id3v2 {
            ItemKey::UnsyncLyrics
        } else {
            ItemKey::Lyrics
        };
        tag.insert_text(key, text.to_owned());
    }
    let expected_picture = cover.is_some();
    if let Some(picture) = cover {
        if kind == TagType::Mp4Ilst {
            // covr 不区分图片类型。
            tag.remove_picture_type(PictureType::Other);
        }
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(picture);
    }
    tag.save_to_path(path, WriteOptions::default())
        .map_err(|e| e.to_string())?;
    let checked = read(path, true).ok_or("无法读取保存后的音频")?;
    let tags = checked.primary_tag().ok_or("没有找到主标签")?;
    for (expected, actual) in [
        (&music.name, tags.title()),
        (&music.singer, tags.artist()),
        (&music.album, tags.album()),
    ] {
        if !expected.trim().is_empty() && actual.as_deref() != Some(expected.as_str()) {
            return Err("歌曲信息回读不一致".into());
        }
    }
    let has_cover = picture_in(&checked).is_some();
    if expected_picture && !has_cover {
        return Err("封面回读失败".into());
    }
    let stored = lyrics_in(&checked);
    Ok((
        has_cover,
        stored.is_some() && lyrics.is_none_or(|s| stored == Some(s)),
    ))
}

/// 用实际音频头确定文件格式。任何失败都不能提前删除已存在的歌曲。
pub fn save_track(
    source: TempPath,
    dir: &Path,
    music: &Music,
    cover: Option<&[u8]>,
    lyrics: Option<&str>,
) -> Result<SavedTrack, CloudError> {
    let file = read(&source, true);
    // 音乐源没有返回歌词时，为文件原有的歌词也生成 LRC 副本。
    let text = lyrics
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| file.as_ref().and_then(lyrics_in).map(str::to_owned))
        .or_else(|| {
            let path = dir.join("Lyric").join(format!("{}.lrc", file_stem(music)));
            std::fs::read_to_string(path)
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
    let ext = file
        .as_ref()
        .and_then(|f| extension(f.file_type()))
        .or_else(|| {
            let kind = infer::get_from_path(&source).ok()??;
            (kind.extension() == "wma").then_some("wma")
        })
        .ok_or_else(|| CloudError::invalid("无法识别下载的音频格式，请更换音质重试"))?;
    let path = dir.join(format!("{}.{ext}", file_stem(music)));
    let mut saved = SavedTrack {
        path,
        tagged: false,
        cover: false,
        lyrics: false,
        sidecar: false,
    };
    let mut publish = source;
    if let Some(file) = file {
        saved.cover = picture_in(&file).is_some();
        saved.lyrics = text.is_some() && lyrics_in(&file) == text.as_deref();
        let copy = temp_path(dir)?;
        std::fs::copy(&publish, &copy).map_err(|e| CloudError::Io(format!("暂存音频失败：{e}")))?;
        match write_tags(
            &copy,
            file,
            music,
            cover.and_then(front_cover),
            text.as_deref(),
        ) {
            Ok((art, lrc)) => {
                saved.tagged = true;
                saved.cover = art;
                saved.lyrics = lrc;
                publish = copy;
            }
            Err(e) => eprintln!("[download] 无法内嵌标签，保留原音频：{e}"),
        }
    }
    publish
        .persist(&saved.path)
        .map_err(|e| CloudError::Io(format!("保存歌曲失败：{}", e.error)))?;
    if let Some(text) = text {
        saved.sidecar = save_lyrics(dir, music, &text).is_ok();
    }
    Ok(saved)
}
