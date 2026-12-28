//! 本地曲库
//!
//! 对应 Flutter 版 `MusicManagement.dart`：扫下载目录 → 读元数据 → 存 SQLite。
//!
//! # 表结构与 Dart 一致
//!
//! 两个版本共用同一个 `data/musicLibrary.db`，切来切去不用重建索引：
//!
//! ```sql
//! CREATE TABLE IF NOT EXISTS MUSIC (
//!   id INTEGER PRIMARY KEY AUTOINCREMENT,
//!   name TEXT NOT NULL,
//!   singer TEXT NOT NULL,
//!   bitrate INTEGER,        -- 存的是**音质档位** 0/1/2，不是真的码率
//!   filePath TEXT NOT NULL,
//!   album TEXT,
//!   time INT,
//!   mimeType TEXT,
//!   cover TEXT
//! )
//! ```
//!
//! ⚠️ `bitrate` 这一列名不副实：Dart 的 `addMusicData` 把**档位**（0/1/2）
//! 算出来存进这一列，不是码率本身。列名保持不动是为了兼容已有库文件。
//!
//! # 增量同步只做「增」和「删」
//!
//! 与 Dart 一致：磁盘有库里没有就插入，库里有磁盘没有就删除，
//! **两边都有就不管**（不比对修改时间）。文件内容变了要重扫，得先把那一行删掉。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chocolate_core::Music;
use rusqlite::{Connection, params};

use crate::download::AUDIO_EXTS;

// 曲库中仍只存原来的备用封面 URL。按需读取可见行的内嵌图片，兼容旧索引。
pub const COVER_PREFIX: &str = "embedded-cover:";

#[derive(serde::Serialize, serde::Deserialize)]
pub struct LocalCover {
    pub path: PathBuf,
    pub fallback: String,
    modified: Option<std::time::SystemTime>,
}

impl LocalCover {
    fn key(path: &str, fallback: String) -> String {
        let source = Self {
            path: path.into(),
            fallback,
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
        };
        serde_json::to_string(&source)
            .map(|json| format!("{COVER_PREFIX}{json}"))
            .unwrap_or(source.fallback)
    }
}

pub fn embedded_cover(path: &Path) -> Option<Vec<u8>> {
    if !has_ext(path, AUDIO_EXTS) {
        return None;
    }
    crate::download::read_cover(path)
}

/// 建表 SQL —— 与 Dart 的 `SQL_CREATE_TABLE` 逐字一致
const CREATE_TABLE: &str = "
CREATE TABLE IF NOT EXISTS MUSIC (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  singer TEXT NOT NULL,
  bitrate INTEGER,
  filePath TEXT NOT NULL,
  album TEXT,
  time INT,
  mimeType TEXT,
  cover TEXT
)";

/// 一次扫描的结果
#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    /// 新索引的文件数
    pub added: usize,
    /// 因为文件没了而删掉的行数
    pub removed: usize,
    /// 索引里现有的总数
    pub total: usize,
    /// 找到的歌词文件数
    pub lyrics: usize,
}

/// 本地曲库里的一条命中
///
/// ⚠️ 为什么不是直接返回 [`Music`]：播放要走的是**文件路径**，而 `Music`
/// 模型里没有这个字段（它是各音源共用的模型，还要原样序列化进
/// `recommendListDate.json`，不能为本地场景加字段）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalHit {
    /// 命中的那首歌。`id` 是 `{歌手} - {歌名}` —— 与 Dart 的本地歌 id 一致，
    /// 播放前用它判断「这是不是一首本地歌」。
    pub music: Music,

    /// 音频文件的完整路径，直接交给 `player_open` 就能放
    pub file_path: String,

    /// 这条命中在库里的音质档位（0 标准 / 1 高品 / 2 无损）
    pub tier: u8,
}

pub struct Library {
    conn: Mutex<Connection>,
    /// 歌词文件：文件名主干（已归一化）→ 完整路径
    ///
    /// 与 Dart 的 `lyricPath` 同构。存内存里是因为播放时按歌名查它要够快，
    /// 而歌词文件本来就不多。
    lyrics: Mutex<HashMap<String, String>>,
}

impl Library {
    /// 打开（或新建）曲库
    pub fn open(db_path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let conn = Connection::open(db_path)?;
        conn.execute(CREATE_TABLE, [])?;

        // ⚠️ `user_version = 1` 是 sqflite 留下的记号：Dart 那边
        //    `openDatabase(version: 1)` 会在建库时写上它。这里不写的话，
        //    两个版本轮流开同一个库文件时，sqflite 会把它当成「版本 0 的新库」
        //    再跑一遍 `onCreate`。建表语句是 `IF NOT EXISTS` 所以不会坏，
        //    但没必要让它白跑一趟。
        conn.pragma_update(None, "user_version", 1)?;

        Ok(Self {
            conn: Mutex::new(conn),
            lyrics: Mutex::new(HashMap::new()),
        })
    }

    /// 扫一遍下载目录，与索引对齐
    ///
    /// ⚠️ 这是**同步阻塞**的：要遍历目录、逐个读音频头。文件多时可能几百毫秒，
    /// 所以只在启动与切换下载地址时调，不要在播放路径上调。
    pub fn scan(&self, dir: &Path) -> rusqlite::Result<ScanReport> {
        let mut report = ScanReport::default();

        // ① 歌词：`{下载目录}/Lyric/*.lrc`
        let lyric_dir = dir.join("Lyric");
        let mut lyrics = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(&lyric_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() || !has_ext(&path, &["lrc"]) {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    lyrics.insert(normalize_separator(stem), path.display().to_string());
                }
            }
        }
        report.lyrics = lyrics.len();
        *self.lyrics.lock().expect("歌词表锁中毒") = lyrics;

        // ② 音频文件（不递归，与 Dart 一致）
        let mut on_disk: HashMap<String, PathBuf> = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && has_ext(&path, AUDIO_EXTS) {
                    on_disk.insert(normalize_separator(&path.display().to_string()), path);
                }
            }
        }

        // ③ 库里已有的
        let mut in_db: HashMap<String, String> = HashMap::new();
        {
            let conn = self.conn.lock().expect("曲库锁中毒");
            let mut stmt = conn.prepare("SELECT filePath FROM MUSIC")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                let path = row?;
                in_db.insert(normalize_separator(&path), path);
            }
        }

        // ④ 库里有、磁盘没有 → 删
        {
            let conn = self.conn.lock().expect("曲库锁中毒");
            for (key, path) in &in_db {
                if !on_disk.contains_key(key) {
                    conn.execute("DELETE FROM MUSIC WHERE filePath = ?", params![path])?;
                    report.removed += 1;
                }
            }
        }

        // ⑤ 磁盘有、库里没有 → 插
        {
            let conn = self.conn.lock().expect("曲库锁中毒");
            for (key, path) in &on_disk {
                if in_db.contains_key(key) {
                    continue;
                }

                let Some(local) = read_music(path) else {
                    // 读不出元数据就按文件名兜底，与 Dart 一致
                    eprintln!("[library] 读不出元数据，跳过：{}", path.display());
                    continue;
                };

                conn.execute(
                    "INSERT INTO MUSIC (name, singer, bitrate, filePath, album, time, mimeType, cover)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        local.name,
                        local.singer,
                        local.tier as i64,
                        path.display().to_string(),
                        local.album,
                        local.time,
                        local.mime,
                        "",
                    ],
                )?;
                report.added += 1;
            }
        }

        report.total = self.count()?;
        Ok(report)
    }

    /// 索引里的全部本地歌曲
    pub fn musics(&self) -> rusqlite::Result<Vec<Music>> {
        let conn = self.conn.lock().expect("曲库锁中毒");
        let mut stmt = conn
            .prepare("SELECT name, singer, album, time, cover, filePath FROM MUSIC ORDER BY id")?;

        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                row.get::<_, String>(5)?,
            ))
        })?;

        let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        // 读取文件修改时间时不占用曲库锁，网络盘较慢时也能响应播放查询。
        drop(stmt);
        drop(conn);
        Ok(rows
            .into_iter()
            .map(|(name, singer, album, time, cover, file_path)| {
                let artwork = LocalCover::key(&file_path, cover);
                local_music(&name, &singer, &album, time, &artwork)
            })
            .collect())
    }

    /// 新下载或同名音质升级时刷新这一行，避免再次遍历整个下载目录。
    pub(crate) fn index_download(
        &self,
        path: &Path,
        music: &Music,
        embedded: bool,
    ) -> rusqlite::Result<()> {
        let meta = read_music(path);
        let ms = meta
            .as_ref()
            .map(|m| m.time)
            .filter(|t| *t > 0)
            .unwrap_or(music.time);
        let tier = meta.as_ref().map_or(0, |m| m.tier);
        let album = if music.album.is_empty() {
            meta.as_ref().map_or("", |m| m.album.as_str())
        } else {
            &music.album
        };
        let art = if embedded { "" } else { &music.cover };
        let path = path.display().to_string();
        let mime = meta.as_ref().map_or("", |m| m.mime.as_str());
        let values = params![music.name, music.singer, tier, path, album, ms, mime, art];
        let conn = self.conn.lock().expect("曲库锁中毒");
        if conn.execute(
            "UPDATE MUSIC SET name=?1, singer=?2, bitrate=?3, album=?5, time=?6, mimeType=?7, cover=?8 WHERE filePath=?4",
            values,
        )? == 0 {
            conn.execute(
                "INSERT INTO MUSIC (name,singer,bitrate,filePath,album,time,mimeType,cover)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                values,
            )?;
        }
        Ok(())
    }

    /// 按歌名 + 歌手找一首（对应 Dart 的 `searchMusicData`）
    ///
    /// 同一首有多个文件时取**档位最高**的那个。
    ///
    /// ⚠️ Dart 那边拿到最高档位之后还有一句 `if (data['bitrate'] < qualityTier)
    /// return null` —— 但它比的是**档位**（0/1/2）与调用方传进来的档位，
    /// 而那一列存的正是档位，所以 `最高档 < 想要档` 时才为真，语义是对的。
    /// 这里照做。
    pub fn find(&self, name: &str, singer: &str, tier: u8) -> rusqlite::Result<Option<LocalHit>> {
        let conn = self.conn.lock().expect("曲库锁中毒");
        let mut stmt = conn.prepare(
            "SELECT name, singer, album, time, cover, filePath, bitrate
             FROM MUSIC WHERE name = ?1 AND singer = ?2",
        )?;

        let rows = stmt.query_map(params![name, singer], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                row.get::<_, String>(5)?,
                row.get::<_, Option<i64>>(6)?.unwrap_or(0),
            ))
        })?;

        let mut best: Option<(i64, LocalHit)> = None;
        for row in rows {
            let (name, singer, album, time, cover, file_path, stored_tier) = row?;
            let hit = LocalHit {
                music: local_music(&name, &singer, &album, time, &cover),
                file_path,
                tier: stored_tier.clamp(0, 2) as u8,
            };

            if best.as_ref().is_none_or(|(t, _)| stored_tier > *t) {
                best = Some((stored_tier, hit));
            }
        }

        Ok(best.and_then(|(stored_tier, hit)| {
            if stored_tier < tier as i64 {
                None
            } else {
                Some(hit)
            }
        }))
    }

    /// 给刚下完的文件补上**在线**拿到的专辑名与封面
    ///
    /// 对应 Dart 的 `addMusicData(name, singer, path, album:, cover:)` ——
    /// 那边下载时把**在线**的专辑名和封面 URL 一起写进 `MUSIC` 表，
    /// 所以本地下载页里刚下完的歌**有封面**。
    ///
    /// 这边 `scan` 只能从音频文件里读元数据（很多文件压根没内嵌封面），
    /// 所以下完之后单独补一刀。
    ///
    /// ⚠️ 只补**空着的**字段 —— 已经有的（用户自己塞的图、上次补过的、文件里
    /// 内嵌的封面）不覆盖。Dart 那边是无条件覆盖，但那边根本不读文件内嵌元数据，
    /// 这里的扫描会读，覆盖会把更好的信息冲掉。
    pub fn fill_online_meta(
        &self,
        file_path: &str,
        album: &str,
        cover: &str,
    ) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("曲库锁中毒");
        conn.execute(
            "UPDATE MUSIC
                SET album = CASE
                        WHEN (album IS NULL OR album = '') AND ?2 <> '' THEN ?2
                        ELSE album END,
                    cover = CASE
                        WHEN (cover IS NULL OR cover = '') AND ?3 <> '' THEN ?3
                        ELSE cover END
              WHERE filePath = ?1",
            params![file_path, album, cover],
        )
    }

    /// 某首歌的歌词文件路径（按 `{歌手} - {歌名}` 找）
    pub fn lyric_path(&self, singer: &str, name: &str) -> Option<String> {
        let key = normalize_separator(&format!("{singer} - {name}"));
        self.lyrics.lock().expect("歌词表锁中毒").get(&key).cloned()
    }

    fn count(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("曲库锁中毒");
        conn.query_row("SELECT COUNT(*) FROM MUSIC", [], |row| row.get::<_, i64>(0))
            .map(|n| n as usize)
    }
}

/// 从音频文件读出来的东西
struct LocalMeta {
    name: String,
    singer: String,
    album: String,
    /// 时长（毫秒）
    time: i64,
    /// 音质档位 0/1/2
    tier: u8,
    /// MIME 类型
    mime: String,
}

/// 扫描时跳过图片数据，列表显示时才按需读取。
fn read_music(path: &Path) -> Option<LocalMeta> {
    // 文件名先给出兜底值：`{歌手} - {歌名}`，第一段是歌手，其余合并回歌名
    let stem = path.file_stem()?.to_str()?;
    let (filename_singer, filename_name) = split_stem(stem);

    let tagged = lofty::probe::Probe::open(path)
        .ok()?
        .options(lofty::config::ParseOptions::new().read_cover_art(false))
        .read()
        .ok()?;

    // `primary_tag` / `first_tag` 来自 `TaggedFileExt`，`title` / `artist` / `album`
    // 来自 `Accessor` —— 两个 trait 都得在作用域里
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::Accessor;

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let non_empty =
        |s: Option<std::borrow::Cow<'_, str>>| s.map(|v| v.to_string()).filter(|v| !v.is_empty());

    let artist = tag.and_then(|t| non_empty(t.artist()));
    let title = tag.and_then(|t| non_empty(t.title()));
    // 下载时为 Windows 文件名替换的符号和歌手名中的连字符可从标签无损还原。
    let (singer, name) = match (artist, title) {
        (Some(artist), Some(title)) if crate::download::track_stem(&artist, &title) == stem => {
            (artist, title)
        }
        (artist, title) => pick_name(filename_singer, filename_name, artist, title),
    };

    let album = tag
        .and_then(|t| t.album())
        .map(|s| s.to_string())
        .unwrap_or_default();

    let (time, tier) = {
        let props = tagged.properties();
        let ms = props.duration().as_millis() as i64;

        // ⚠️ lofty 给的是 **kbps**，而 Dart 的阈值是按 **bps** 写的
        // （128000 / 320000 / 500000），所以要乘 1000
        let bps = props.audio_bitrate().map(|k| k as i64 * 1000).unwrap_or(0);
        (ms, tier_of(bps))
    };

    Some(LocalMeta {
        name,
        singer,
        album,
        time,
        tier,
        mime: mime_of(path),
    })
}

/// 决定入库的歌手 / 歌名：**文件名优先，标签只补空**
///
/// Dart 的 `addMusicData` 里 name / singer **一律**用调用方传进来的值（也就是
/// 从文件名拆出来的），标签里的 `title` / `artist` 从头到尾没被消费过 ——
/// `getAudioMetadata` 虽然把它们读出来了，但 `addMusicData` 只取
/// album / cover / bitrate / time / mimeType。
///
/// 这里照做，只多留一条退路：文件名里**没有** `-` 分隔符时（用户自己往目录里丢
/// 的文件），按 Dart 的写法会存成 `name = ""`，本地下载页上就是一行空白 ——
/// 那种情况改用标签里的值。
///
/// ⚠️ 优先级反了是有实际后果的：本地歌的 `id`、`Library::find`（「已下载」判定）
/// 与 `lyric_path`（本地歌词）全都建立在 `{歌手} - {歌名}` 上。库里存标签值、
/// 文件却按在线元数据命名的话，`find` 永远匹配不上 —— **每点一次下载都会重下
/// 一遍整首**，本地 `.lrc` 也永远找不到。
fn pick_name(
    filename_singer: String,
    filename_name: String,
    tag_artist: Option<String>,
    tag_title: Option<String>,
) -> (String, String) {
    let name = if filename_name.is_empty() {
        tag_title.unwrap_or(filename_name)
    } else {
        filename_name
    };

    let singer = if filename_singer.is_empty() {
        tag_artist.unwrap_or(filename_singer)
    } else {
        filename_singer
    };

    (singer, name)
}

/// 码率 → 音质档位（阈值与 Dart 的 `addMusicData` 一致）
fn tier_of(bps: i64) -> u8 {
    if (128_000..320_000).contains(&bps) {
        0
    } else if (320_000..500_000).contains(&bps) {
        1
    } else {
        2
    }
}

/// 从文件名拆出歌手与歌名
///
/// `{歌手} - {歌名}`：第一段是歌手，**其余部分合并回歌名**（歌名里可能有 `-`）。
/// 没有分隔符时整段当歌名，歌手留空。
fn split_stem(stem: &str) -> (String, String) {
    let parts: Vec<&str> = stem.split('-').collect();

    let singer = parts
        .first()
        .map(|s| s.trim())
        .unwrap_or_default()
        .to_string();
    let name = if parts.len() > 1 {
        parts[1..].join("-").trim().to_string()
    } else {
        String::new()
    };

    (singer, name)
}

/// 与 Dart 的 `normalizeSeparator` 一致
///
/// 把文件名里的 `\s*-\s*` 统一成 ` - `（目录部分不动），
/// 这样 `周杰伦-稻香` 与 `周杰伦 - 稻香` 会被认成同一个文件。
fn normalize_separator(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        None => squash_dashes(path),
        Some(i) => format!("{}{}", &path[..=i], squash_dashes(&path[i + 1..])),
    }
}

/// 把 `-` 两侧的空格压成一个
fn squash_dashes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '-' {
            // 去掉已经写进去的尾部空格
            while out.ends_with(' ') {
                out.pop();
            }
            out.push_str(" - ");
            i += 1;
            while i < chars.len() && chars[i] == ' ' {
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }

    out
}

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| exts.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// 文件头嗅探出的 MIME（对应 Dart 的 `FileType.fromBuffer`）
fn mime_of(path: &Path) -> String {
    infer::get_from_path(path)
        .ok()
        .flatten()
        .map(|k| k.mime_type().to_string())
        .unwrap_or_default()
}

/// 拼出统一的 `Music` 模型
///
/// ⚠️ `id` 用 `{歌手} - {歌名}`（与 Dart 一致），**不是**文件路径 ——
/// 本地歌曲的 id 就是这么来的，播放队列与「正在播放」判断都靠它。
fn local_music(name: &str, singer: &str, album: &str, time: i64, cover: &str) -> Music {
    Music {
        id: format!("{singer} - {name}"),
        name: name.to_string(),
        singer: singer.to_string(),
        singer_id: String::new(),
        album: album.to_string(),
        album_id: String::new(),
        time,
        cover: cover.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_singer_and_name() {
        assert_eq!(
            split_stem("周杰伦 - 稻香"),
            ("周杰伦".into(), "稻香".into())
        );
        // 歌名里有 `-` 时，后面的都要合并回歌名
        assert_eq!(
            split_stem("Beyond - 海阔天空 - Live"),
            ("Beyond".into(), "海阔天空 - Live".into())
        );
        // 没有分隔符：整段当歌名
        assert_eq!(split_stem("未知曲目"), ("未知曲目".into(), String::new()));
    }

    /// 入库的歌手 / 歌名以**文件名**为准，标签只补空
    ///
    /// 反了的话 `Library::find`（「已下载」判定）与 `lyric_path`（本地歌词）
    /// 会永远匹配不上 —— 详见 [`pick_name`] 的注释。
    #[test]
    fn filename_wins_over_embedded_tags() {
        // 文件叫 `周杰伦 - 稻香`，标签里写的是另一个歌手 / 歌名 —— 以文件名为准
        assert_eq!(
            pick_name(
                "周杰伦".into(),
                "稻香".into(),
                Some("Jay Chou".into()),
                Some("Rice Aroma".into()),
            ),
            ("周杰伦".into(), "稻香".into())
        );

        // 文件是用户自己丢进来的（没有 `-` 分隔符）→ 歌名从标签补
        assert_eq!(
            pick_name(
                "未知曲目".into(),
                String::new(),
                Some("某人".into()),
                Some("某首歌".into()),
            ),
            ("未知曲目".into(), "某首歌".into())
        );

        // 没有标签时保持文件名拆出来的结果
        assert_eq!(
            pick_name("Beyond".into(), "海阔天空".into(), None, None),
            ("Beyond".into(), "海阔天空".into())
        );
    }

    #[test]
    fn normalizes_separators() {
        assert_eq!(squash_dashes("周杰伦-稻香"), "周杰伦 - 稻香");
        assert_eq!(squash_dashes("周杰伦  -  稻香"), "周杰伦 - 稻香");
        assert_eq!(squash_dashes("周杰伦 - 稻香"), "周杰伦 - 稻香");
        assert_eq!(squash_dashes("海阔天空 - Live"), "海阔天空 - Live");
    }

    /// 目录部分不该被动，否则不同目录下的同名文件会被认成一个
    #[test]
    fn keeps_directory_untouched() {
        assert_eq!(
            normalize_separator(r"D:\Music\周杰伦-稻香.mp3"),
            r"D:\Music\周杰伦 - 稻香.mp3"
        );
    }

    /// 阈值与 Dart 的 `addMusicData` 逐值对齐
    #[test]
    fn tiers_match_dart() {
        assert_eq!(tier_of(128_000), 0);
        assert_eq!(tier_of(192_000), 0);
        assert_eq!(tier_of(319_999), 0);
        assert_eq!(tier_of(320_000), 1);
        assert_eq!(tier_of(499_999), 1);
        assert_eq!(tier_of(500_000), 2);
        // 无损（flac）常常报不出码率，落到 2 —— 与 Dart 的 `else` 分支一致
        assert_eq!(tier_of(0), 2);
    }

    #[test]
    fn local_music_id_matches_dart() {
        let m = local_music("稻香", "周杰伦", "魔杰座", 223_000, "");
        assert_eq!(m.id, "周杰伦 - 稻香");
        assert_eq!(m.time, 223_000, "时长原样透传，不做单位换算");
    }

    /// 建表 SQL 与 Dart 一致 —— 两边共用同一个库文件
    #[test]
    fn schema_is_shared_with_dart() {
        let dir = std::env::temp_dir().join("chocolate_library_test_schema");
        let _ = std::fs::remove_dir_all(&dir);

        let lib = Library::open(&dir.join("musicLibrary.db")).unwrap();
        let conn = lib.conn.lock().unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(MUSIC)").unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();

        assert_eq!(
            cols,
            vec![
                "id", "name", "singer", "bitrate", "filePath", "album", "time", "mimeType", "cover"
            ]
        );

        drop(stmt);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 直接打开 Flutter 版**真实产出**的库，确认能读出它写的行
    ///
    /// 建表 SQL 一致只是纸上谈兵 —— 真正要证明的是「用户原来那个
    /// `musicLibrary.db` 不用重建索引就能直接用」。
    ///
    /// ```text
    /// FLUTTER_DATA_DIR=D:/ChocolateMusic/data \
    ///   cargo test -p chocolatemusic opens_flutter_database -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "需要 Flutter 版真实的 data 目录，见注释"]
    fn opens_flutter_database() {
        let dir = PathBuf::from(
            std::env::var("FLUTTER_DATA_DIR")
                .expect("请设置 FLUTTER_DATA_DIR 指向 Flutter 版的 data 目录"),
        );
        let db = dir.join("musicLibrary.db");
        assert!(db.is_file(), "{} 不存在", db.display());

        // ⚠️ 只读打开 —— 这是用户的真实曲库，测试不该动它一个字节
        let conn =
            Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        println!("user_version = {version}");

        let mut stmt = conn
            .prepare("SELECT name, singer, filePath, time, bitrate FROM MUSIC")
            .unwrap();
        let rows: Vec<(String, String, String, i64, i64)> = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();

        println!("读出一共 {} 行", rows.len());
        for (name, singer, path, time, bitrate) in rows.iter().take(10) {
            println!("  {singer} - {name} | {time}ms | 档位 {bitrate} | {path}");
        }

        // 用户这份库现在是空的（还没下过歌），所以不能断言「有行」——
        // 真正要证明的是**列结构读得通**，`SELECT` 不报错就已经说明问题。
        assert_eq!(version, 1, "sqflite 建的库 user_version 就是 1");

        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(MUSIC)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(
            cols,
            vec![
                "id", "name", "singer", "bitrate", "filePath", "album", "time", "mimeType", "cover"
            ],
            "用户库里那张表的列要和这边认得的完全一致"
        );
    }

    /// 扫描：新文件入库、消失的文件出库、两边都有的不动
    #[test]
    fn scan_adds_and_removes() {
        let dir = std::env::temp_dir().join("chocolate_library_test_scan");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Lyric")).unwrap();

        // 造一个能被 lofty 认出来的最小 WAV（44 字节头 + 一点数据）
        let wav = dir.join("周杰伦 - 稻香.wav");
        std::fs::write(&wav, tiny_wav()).unwrap();
        std::fs::write(dir.join("Lyric/周杰伦 - 稻香.lrc"), "[00:01.00]词").unwrap();

        let lib = Library::open(&dir.join("musicLibrary.db")).unwrap();

        let first = lib.scan(&dir).unwrap();
        assert_eq!(first.added, 1, "新文件应入库");
        assert_eq!(first.total, 1);
        assert_eq!(first.lyrics, 1, "歌词应被找到");

        // 再扫一次不该重复插入
        let again = lib.scan(&dir).unwrap();
        assert_eq!(again.added, 0);
        assert_eq!(again.total, 1);

        let musics = lib.musics().unwrap();
        assert_eq!(musics.len(), 1);
        assert_eq!(musics[0].name, "稻香");
        assert_eq!(musics[0].singer, "周杰伦");
        assert_eq!(musics[0].id, "周杰伦 - 稻香");
        assert!(musics[0].time > 0, "时长该读出来");

        assert_eq!(
            lib.lyric_path("周杰伦", "稻香").as_deref(),
            Some(
                dir.join("Lyric")
                    .join("周杰伦 - 稻香.lrc")
                    .display()
                    .to_string()
                    .as_str()
            )
        );

        // 文件没了 → 行也该没
        std::fs::remove_file(&wav).unwrap();
        let third = lib.scan(&dir).unwrap();
        assert_eq!(third.removed, 1);
        assert_eq!(third.total, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 按歌名 + 歌手查，且「已有档位 < 想要档位」时返回 None
    #[test]
    fn find_respects_requested_tier() {
        let dir = std::env::temp_dir().join("chocolate_library_test_find");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(dir.join("周杰伦 - 稻香.wav"), tiny_wav()).unwrap();

        let lib = Library::open(&dir.join("musicLibrary.db")).unwrap();
        lib.scan(&dir).unwrap();

        // 手工把档位改成 0，模拟「只下到标准音质」
        {
            let conn = lib.conn.lock().unwrap();
            conn.execute("UPDATE MUSIC SET bitrate = 0", []).unwrap();
        }

        assert!(
            lib.find("稻香", "周杰伦", 0).unwrap().is_some(),
            "同档位应命中"
        );
        assert!(
            lib.find("稻香", "周杰伦", 1).unwrap().is_none(),
            "档位不够应不命中"
        );
        assert!(lib.find("不存在的歌", "谁", 0).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 命中结果要带**文件路径**和档位 —— 播放与下载都靠它们
    ///
    /// ⚠️ 这是「本地已下载的歌放不出来」那个 bug 的接口侧：播放要的是
    /// 可直接交给 mpv 的路径，而 `Music` 模型里没有这个字段（它是各音源共用的，
    /// 还要原样序列化进 `recommendListDate.json`）。
    #[test]
    fn find_returns_path_and_tier() {
        let dir = std::env::temp_dir().join("chocolate_library_test_find_path");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let audio = dir.join("周杰伦 - 稻香.wav");
        std::fs::write(&audio, tiny_wav()).unwrap();

        let lib = Library::open(&dir.join("musicLibrary.db")).unwrap();
        lib.scan(&dir).unwrap();

        {
            let conn = lib.conn.lock().unwrap();
            conn.execute("UPDATE MUSIC SET bitrate = 2", []).unwrap();
        }

        let hit = lib.find("稻香", "周杰伦", 2).unwrap().expect("应命中");

        assert_eq!(
            hit.file_path,
            audio.display().to_string(),
            "要能直接交给 player_open"
        );
        assert_eq!(hit.tier, 2, "无损");
        assert_eq!(
            hit.music.id, "周杰伦 - 稻香",
            "本地 id 要与 Dart 一致 —— 播放前靠它判断「这是不是一首本地歌」"
        );

        // 序列化成前端认的形状（camelCase）
        let v = serde_json::to_value(&hit).unwrap();
        assert_eq!(v["filePath"], audio.display().to_string());
        assert_eq!(v["tier"], 2);
        assert_eq!(v["music"]["id"], "周杰伦 - 稻香");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 下完之后补写**在线**的专辑名与封面
    ///
    /// 对应 Dart 的 `addMusicData(name, singer, path, album:, cover:)`：
    /// 那边下载时把在线的专辑名与封面 URL 一起写进 `MUSIC` 表，
    /// 所以本地下载页里刚下完的歌有封面。扫描只能读文件内嵌元数据，
    /// 很多文件没内嵌封面，所以下完要单独补一刀。
    #[test]
    fn fills_online_meta_after_download() {
        let dir = std::env::temp_dir().join("chocolate_library_test_fill_meta");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let audio = dir.join("周杰伦 - 稻香.wav");
        std::fs::write(&audio, tiny_wav()).unwrap();

        let lib = Library::open(&dir.join("musicLibrary.db")).unwrap();
        lib.scan(&dir).unwrap();

        // 扫描出来的这条专辑可能是空的、封面一定是空的（WAV 没内嵌封面）
        let before = lib.find("稻香", "周杰伦", 0).unwrap().expect("应命中");
        assert_eq!(before.music.cover, "", "扫描不抽封面");

        let file = audio.display().to_string();
        let n = lib
            .fill_online_meta(&file, "魔杰座", "http://cdn/cover.jpg")
            .unwrap();
        assert_eq!(n, 1, "应更新到那一行");

        let after = lib.find("稻香", "周杰伦", 0).unwrap().expect("应命中");
        assert_eq!(after.music.album, "魔杰座");
        assert_eq!(after.music.cover, "http://cdn/cover.jpg");

        // ⚠️ 再补一次不能让**已有**的值被覆盖（用户自己塞的图 / 文件内嵌的封面）
        lib.fill_online_meta(&file, "别的专辑", "http://cdn/other.jpg")
            .unwrap();
        let again = lib.find("稻香", "周杰伦", 0).unwrap().expect("应命中");
        assert_eq!(again.music.album, "魔杰座", "已有值不该被覆盖");
        assert_eq!(again.music.cover, "http://cdn/cover.jpg");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 一段合法的 8kHz 单声道 8bit 静音 WAV（lofty 能读出时长）
    fn tiny_wav() -> Vec<u8> {
        let samples = 8000u32; // 1 秒
        let data_len = samples; // 8bit 单声道：1 字节一个采样

        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes()); // fmt 块大小
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // 单声道
        out.extend_from_slice(&8000u32.to_le_bytes()); // 采样率
        out.extend_from_slice(&8000u32.to_le_bytes()); // 字节率
        out.extend_from_slice(&1u16.to_le_bytes()); // 块对齐
        out.extend_from_slice(&8u16.to_le_bytes()); // 位深
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend(std::iter::repeat_n(128u8, samples as usize)); // 8bit 静音是 128
        out
    }
}
