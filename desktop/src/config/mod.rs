//! 配置持久化
//!
//! 对应 Flutter 版 `lib/FileManage.dart`：`data/` 下的四个 JSON。
//!
//! # 文件名与编码都跟 Dart 逐字对齐
//!
//! 四个文件的名字、键名、缩进全部照抄 Dart —— 用户可以在两个版本之间
//! 直接拷 `data/` 目录，切过去不用重新登录、不用重设音质。
//!
//! | 文件 | 内容 |
//! | --- | --- |
//! | `setting.json` | 播放模式 / 音量 / 音质 / 下载地址 |
//! | `playback-state.json` | 上次播到哪儿（⚠️ 连字符，不是 camelCase） |
//! | `accountData.json` | 三个源的账号列表 + 当前登录 |
//! | `recommendListDate.json` | 三个源各一份推荐缓存（定长 3 的数组） |
//!
//! ⚠️ Dart 用 `jsonEncode` 写的是**紧凑**格式（`{"a":1}`，冒号后没有空格、
//! 没有换行）。这里也必须紧凑 —— 见 [`save`]。
//!
//! # 数据安全原则
//!
//! **解析失败绝不覆盖原文件。** 宁可这一次用默认值，也不要因为一次解析问题
//! 把用户的账号数据（token / cookie）抹掉 —— 那是要重新登录才能恢复的。
//! 只有「文件确实不存在」才写入默认值。

pub mod accounts;
pub mod playback;
pub mod setting;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use chocolate_core::RecommendList;

use crate::paths::AppPaths;

pub use accounts::{AccountData, KugouAccount};
pub use playback::PlaybackState;
pub use setting::Setting;

/// 音源个数：酷狗 / 网易云 / Navidrome
///
/// ⚠️ Dart 的 `recommendListDate` 初始化就是 `[RecommendList(), RecommendList(),
/// RecommendList()]`，**永远写三个**。这边少写一个，用户切回 Flutter 时
/// `recommendListDate[login[0]]` 就会越界。
pub const SOURCE_COUNT: usize = 3;

/// 播放状态的文件名
///
/// ⚠️ 是**连字符** `playback-state.json`，不是 `playbackState.json` ——
/// Dart 的 `FileManage.readPlaybackState` 里就是这么拼的。这个文件
/// 曾经写错过，见 [`ConfigStore::playback_state`]。
const PLAYBACK_FILE: &str = "playback-state.json";

/// 早期版本写错的文件名（camelCase），读到就顺手搬过来
const PLAYBACK_FILE_LEGACY: &str = "playbackState.json";

/// 配置文件的读写入口
pub struct ConfigStore {
    data_dir: PathBuf,
}

impl ConfigStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            data_dir: paths.data_dir.clone(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.data_dir.join(name)
    }

    // ---- 账号 ----

    pub fn account_data(&self) -> AccountData {
        load_or_init(&self.path("accountData.json"), "账号数据")
    }

    pub fn save_account_data(&self, data: &AccountData) -> std::io::Result<()> {
        save(&self.path("accountData.json"), data)
    }

    // ---- 设置 ----

    pub fn setting(&self) -> Setting {
        load_or_init(&self.path("setting.json"), "设置")
    }

    pub fn save_setting(&self, setting: &Setting) -> std::io::Result<()> {
        save(&self.path("setting.json"), setting)
    }

    // ---- 播放状态 ----

    /// 上次的播放状态（`data/playback-state.json`）
    ///
    /// 顺带把早期版本写错名字的那份（`playbackState.json`）迁过来 —— 那份文件
    /// 只有本项目的旧构建会写，Dart 一直用的是连字符版本。
    pub fn playback_state(&self) -> PlaybackState {
        let path = self.path(PLAYBACK_FILE);

        if !path.exists() {
            let legacy = self.path(PLAYBACK_FILE_LEGACY);
            if legacy.is_file() {
                let state: PlaybackState = load_or_init(&legacy, "播放状态");
                match save(&path, &state) {
                    Ok(()) => {
                        let _ = fs::remove_file(&legacy);
                        println!("[config] 已把 {PLAYBACK_FILE_LEGACY} 改名为 {PLAYBACK_FILE}");
                    }
                    Err(e) => eprintln!("[config] 迁移播放状态失败（继续用旧文件）: {e}"),
                }
                return state;
            }
        }

        load_or_init(&path, "播放状态")
    }

    pub fn save_playback_state(&self, state: &PlaybackState) -> std::io::Result<()> {
        save(&self.path(PLAYBACK_FILE), state)
    }

    // ---- 推荐缓存 ----

    /// 按源缓存的推荐内容（`data/recommendListDate.json`）
    ///
    /// 与 Dart 一样是**按源下标**的数组（0 酷狗 / 1 网易云 / 2 Navidrome），
    /// 且**定长 3** —— 启动时先把缓存填上，网络回来再覆盖，
    /// 推荐页就不用空等一次请求。
    pub fn recommend_cache(&self) -> Vec<RecommendList> {
        let mut cache: Vec<RecommendList> =
            load_or_init(&self.path("recommendListDate.json"), "推荐缓存");
        cache.resize(SOURCE_COUNT, RecommendList::default());
        cache
    }

    pub fn save_recommend_cache(&self, list: &[RecommendList]) -> std::io::Result<()> {
        // 补齐到 3 个再落盘：Dart 那边按下标取，短了会越界
        let mut out = list.to_vec();
        out.resize(SOURCE_COUNT, RecommendList::default());

        save(&self.path("recommendListDate.json"), &out)
    }
}

/// 读 JSON；文件不存在则写入默认值，解析失败则用默认值但**保留原文件**
pub fn load_or_init<T>(path: &Path, label: &str) -> T
where
    T: DeserializeOwned + Default + Serialize,
{
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<T>(&text) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[config] {label} 解析失败，本次使用默认值（原文件保留）: {e}");
                T::default()
            }
        },

        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let v = T::default();
            if let Err(e) = save(path, &v) {
                eprintln!("[config] 写入默认 {label} 失败: {e}");
            }
            v
        }

        Err(e) => {
            eprintln!("[config] 读取 {label} 失败: {e}");
            T::default()
        }
    }
}

/// 写文件：先建目录，再**原子地**整体覆写
///
/// ⚠️ 用**紧凑**格式，不能图好看换成 `to_string_pretty`。Dart 那边是
/// `jsonEncode`，写出来是 `{"playType":1,"volume":71.18}` —— 没有缩进、
/// 冒号后也没有空格。这个文件是要在两个版本之间直接拷的，格式保持一致
/// 才好比对（顺带文件也小一大截：推荐缓存能差出好几倍体积）。
///
/// 中文不转义成 `\uXXXX`，与 Dart 一致 —— serde_json 默认就写原始 UTF-8。
///
/// # ⚠️ 为什么写临时文件再改名
///
/// 直接 `fs::write` 是「先截断再写」：进程在写入中途被杀 / 断电，`accountData.json`
/// 就只剩半截 JSON。下次启动 [`load_or_init`] 会按「解析失败」回落到默认值
/// （账号全空），**再下一次保存就把这份残缺文件彻底覆盖了** —— 上面那条
/// 「解析失败绝不覆盖原文件」的原则会被一次断电整个绕过去。
///
/// 写同目录的 `.tmp` 再 `rename`：rename 在同一卷上是原子的，读者要么看到
/// 旧文件、要么看到完整的新文件，不存在半截状态。`sync_all` 是为了让内容
/// 先于改名落盘（否则断电后可能出现「文件名是新的、内容还是空的」）。
pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let text = serde_json::to_string(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    write_atomically(path, text.as_bytes())
}

/// 写临时文件 → 刷盘 → 改名覆盖
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    // 临时文件放在**同一个目录**里：跨卷 rename 会退化成「复制 + 删除」，就不原子了
    let tmp = match path.file_name().and_then(|n| n.to_str()) {
        Some(name) => path.with_file_name(format!("{name}.tmp")),
        // 拿不到文件名（理论上不会）就退回直接写，总比什么都不做好
        None => return fs::write(path, bytes),
    };

    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    // Windows 上 `fs::rename` 用的是 `MoveFileEx(MOVEFILE_REPLACE_EXISTING)`，
    // 目标已存在也能覆盖 —— 与 Unix 的 rename 语义一致。
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // 别把残骸留在数据目录里
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 临时目录里的一个配置存储
    fn store(tag: &str) -> (ConfigStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("chocolate_config_test_{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let paths = AppPaths {
            data_dir: dir.clone(),
            music_dir: dir.join("Music"),
            portable: true,
            documents_dir: None,
        };
        (ConfigStore::new(&paths), dir)
    }

    #[test]
    fn missing_file_is_created_with_defaults() {
        let (store, dir) = store("missing");

        let a = store.account_data();
        assert!(!a.is_logged_in());
        assert!(
            dir.join("accountData.json").exists(),
            "首次运行应写出默认文件"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// 关键的数据安全性质：坏文件不能被默认值覆盖
    #[test]
    fn corrupt_file_is_not_overwritten() {
        let (store, dir) = store("corrupt");

        let path = dir.join("accountData.json");
        let broken = r#"{"login": [0, 0], "data": BROKEN"#;
        fs::write(&path, broken).unwrap();

        let a = store.account_data();
        assert!(!a.is_logged_in(), "解析失败应回落到默认值");

        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, broken, "原文件必须原样保留，否则用户账号就丢了");

        let _ = fs::remove_dir_all(&dir);
    }

    /// ⚠️ 播放状态的文件名是**连字符**的，跟 Dart 的 `FileManage` 一致。
    /// 写成 camelCase 的话，两个版本各写各的，用户切回去就恢复不了上次那首歌。
    #[test]
    fn playback_file_name_matches_dart() {
        let (store, dir) = store("playback_name");

        store
            .save_playback_state(&PlaybackState::default())
            .unwrap();

        assert!(
            dir.join("playback-state.json").is_file(),
            "必须是 Dart 用的那个名字"
        );
        assert!(
            !dir.join("playbackState.json").exists(),
            "不能再写 camelCase 那份"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// 早期构建写下的 `playbackState.json` 要能自动搬过来，不能当没看见
    #[test]
    fn legacy_playback_file_is_migrated() {
        let (store, dir) = store("playback_legacy");

        fs::write(
            dir.join("playbackState.json"),
            r#"{"name":"九万字","id":"7A90","playlistId":"collection_3"}"#,
        )
        .unwrap();

        let s = store.playback_state();
        assert_eq!(s.name, "九万字", "内容要读出来");
        assert_eq!(s.playlist_id, "collection_3");

        assert!(dir.join("playback-state.json").is_file(), "应改名为新名字");
        assert!(!dir.join("playbackState.json").exists(), "旧文件应删掉");

        let _ = fs::remove_dir_all(&dir);
    }

    /// Dart 的 `recommendListDate` 是**定长 3** 的数组，按下标取。
    /// 只写了一个源的缓存就落盘的话，用户切回 Flutter 会越界。
    #[test]
    fn recommend_cache_is_always_three_entries() {
        let (store, dir) = store("recommend_len");

        let mut kugou = RecommendList::default();
        kugou.music.push(chocolate_core::Music {
            id: "h".into(),
            ..Default::default()
        });
        store.save_recommend_cache(&[kugou]).unwrap();

        let raw = fs::read_to_string(dir.join("recommendListDate.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 3, "必须补齐到三个源");

        // 读回来也要是三个，`recommend_cache_get` 才能安全按下标取
        assert_eq!(store.recommend_cache().len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }

    /// 落盘是**原子**的：先写 `.tmp` 再改名
    ///
    /// 直接 `fs::write` 是「先截断再写」，写到一半挂掉就留下半截 JSON ——
    /// 那正是「解析失败绝不覆盖原文件」想防的事，却被写入方式绕过去了。
    #[test]
    fn save_is_atomic_and_leaves_no_temp_file() {
        let (store, dir) = store("atomic");
        let path = dir.join("setting.json");

        store.save_setting(&Setting::default()).unwrap();
        assert!(path.is_file());
        assert!(
            !dir.join("setting.json.tmp").exists(),
            "改名之后不该留下临时文件"
        );

        // 覆盖写：内容要**整份**换掉，不能有上一次的残留
        let s = Setting {
            volume: 42.0,
            download_path: "D:\\音乐".into(),
            ..Default::default()
        };
        store.save_setting(&s).unwrap();

        let back: Setting = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.volume, 42.0);
        assert_eq!(back.download_path, "D:\\音乐");
        assert!(!dir.join("setting.json.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    /// ⚠️ 编码必须是 Dart 的 `jsonEncode` 那种紧凑格式，不能缩进。
    /// 这个文件是要在两个版本之间直接拷的。
    #[test]
    fn json_is_compact_like_dart() {
        let (store, dir) = store("compact");
        store.save_setting(&Setting::default()).unwrap();

        let raw = fs::read_to_string(dir.join("setting.json")).unwrap();

        assert!(!raw.contains('\n'), "不该有换行：{raw}");
        assert!(!raw.contains(": "), "冒号后不该有空格：{raw}");
        assert!(raw.starts_with("{\"playType\":"), "形状要像 Dart：{raw}");

        // 中文照原样写，不转义成 \uXXXX（Dart 也是这样）
        let s = Setting {
            download_path: "D:\\音乐".into(),
            ..Default::default()
        };
        store.save_setting(&s).unwrap();
        let raw = fs::read_to_string(dir.join("setting.json")).unwrap();
        assert!(raw.contains("音乐"), "中文不该被转义：{raw}");
        assert!(!raw.contains("\\u"), "不该出现 \\uXXXX 转义：{raw}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// 落盘的键名要和 Dart 完全一样 —— 这是「两个版本共用一份 data/」的前提
    #[test]
    fn keys_match_dart() {
        let (store, dir) = store("keys");
        store.save_setting(&Setting::default()).unwrap();

        let v: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("setting.json")).unwrap()).unwrap();

        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|s| s.as_str()).collect();
        assert_eq!(
            keys,
            [
                "playType",
                "volume",
                "volumeType",
                "qualityTier",
                "downloadQualityTier",
                "downloadPath"
            ],
            "默认设置保持与旧版一致"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    // ============================================================
    //  与 Flutter 版真实数据的往返一致性
    // ============================================================

    /// 把一份 JSON 读成 `T` 再写回字符串
    fn round_trip<T>(path: &Path) -> (String, String)
    where
        T: DeserializeOwned + Serialize,
    {
        let before =
            fs::read_to_string(path).unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));

        let value: T = serde_json::from_str(&before)
            .unwrap_or_else(|e| panic!("解析 {} 失败：{e}", path.display()));

        let after = serde_json::to_string(&value).expect("序列化失败");
        (before, after)
    }

    /// 拿 Flutter 版**真实写出来**的文件，读进来再写回去，要求逐字节相同
    ///
    /// 这是「两个版本共用一份 `data/`」最直接的证明 —— 光看字段名对齐不够，
    /// 数字格式（`100.0` 还是 `100`）、键顺序、中文转义、多写的字段都会露馅。
    ///
    /// 需要真实数据，默认跳过：
    ///
    /// ```text
    /// FLUTTER_DATA_DIR=D:/ChocolateMusic/data \
    ///   cargo test -p chocolatemusic flutter_round_trip -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "需要 Flutter 版真实的 data 目录，见注释"]
    fn flutter_round_trip_is_byte_identical() {
        let dir = PathBuf::from(
            std::env::var("FLUTTER_DATA_DIR")
                .expect("请设置 FLUTTER_DATA_DIR 指向 Flutter 版的 data 目录"),
        );

        macro_rules! check {
            ($file:literal, $ty:ty) => {{
                let (before, after) = round_trip::<$ty>(&dir.join($file));
                assert_eq!(
                    after, before,
                    "\n{} 往返后不一致\n  原始 {}\n  回写 {}",
                    $file, before, after
                );
                println!("{:<26} {} 字节，往返一致", $file, before.len());
            }};
        }

        check!("setting.json", Setting);
        check!("playback-state.json", PlaybackState);
        check!("accountData.json", AccountData);
        check!("recommendListDate.json", Vec<RecommendList>);
    }

    /// 把一份 `data/` 目录里**旧构建写下的缩进版** JSON 就地重写成紧凑版
    ///
    /// 只对开发期有意义：早期版本用 `to_string_pretty` 写盘，改成紧凑之后，
    /// 那些文件要等下次真正写盘才会更新（改设置、切账号……）。这个工具
    /// 走的就是应用自己的 [`save`]，所以写出来的一定是运行时会写的字节。
    ///
    /// ⚠️ 会**改动**目标目录，默认跳过：
    ///
    /// ```text
    /// CONFIG_DATA_DIR=./target/debug/data \
    ///   cargo test -p chocolatemusic normalize_config -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "会就地改写目标目录，需要显式设置 CONFIG_DATA_DIR"]
    fn normalize_config_dir() {
        let dir = PathBuf::from(
            std::env::var("CONFIG_DATA_DIR")
                .expect("请设置 CONFIG_DATA_DIR 指向要归一的 data 目录"),
        );

        // 逐个文件来：类型不同，没法用一个循环装下
        let setting: Setting = read_json(&dir.join("setting.json"));
        save(&dir.join("setting.json"), &setting).unwrap();

        let playback: PlaybackState = read_json(&dir.join("playback-state.json"));
        save(&dir.join("playback-state.json"), &playback).unwrap();

        let accounts: AccountData = read_json(&dir.join("accountData.json"));
        save(&dir.join("accountData.json"), &accounts).unwrap();

        let recommend: Vec<RecommendList> = read_json(&dir.join("recommendListDate.json"));
        save(&dir.join("recommendListDate.json"), &recommend).unwrap();

        println!("已按紧凑格式重写 {}", dir.display());
    }

    /// 读一份 JSON（读不到就用默认值 —— 归一的时候不该因为缺文件失败）
    fn read_json<T: DeserializeOwned + Default>(path: &Path) -> T {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("解析 {} 失败，先手工修好再归一：{e}", path.display())),
            Err(_) => T::default(),
        }
    }
}
