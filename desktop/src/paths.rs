//! 应用目录解析
//!
//! **便携式优先**：`data/` 与 `Music/` 放在可执行文件同级，整个文件夹可以拷走 ——
//! 与 Flutter 版的行为一致（见 `tool/build_portable_exe.ps1`）。
//!
//! exe 同级不可写时（例如装到 `Program Files`）回退到 系统应用数据 目录。
//! 回退时 [`AppPaths::portable`] 为 `false`，设置页要把真实位置显示出来 ——
//! 静默把用户数据写到别处太意外。

use std::fs;
use std::path::{Path, PathBuf};

use directories::{BaseDirs, UserDirs};

/// 应用用到的目录
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// 配置与数据库：`setting.json` / `accountData.json` / `playback-state.json` /
    /// `recommendListDate.json` / `musicLibrary.db` / 设备身份
    pub data_dir: PathBuf,

    /// 下载根目录的**默认值**（用户可在设置里改）
    pub music_dir: PathBuf,

    /// 是否落在 exe 同级。`false` 表示回退到了 app data
    pub portable: bool,

    /// 系统「文档」目录（Windows 上是 `C:\Users\<用户>\Documents`）
    ///
    /// 只有一个用途：**从 Flutter 版那边把设备身份导进来**，
    /// 见 [`AppPaths::import_identity`]。
    pub documents_dir: Option<PathBuf>,
}

impl AppPaths {
    /// 解析目录：优先 exe 同级，不可写则回退 app data。
    pub fn resolve() -> Self {
        // 只在导入设备身份时用到，拿不到也不影响运行
        let documents_dir =
            UserDirs::new().and_then(|dirs| dirs.document_dir().map(Path::to_path_buf));

        if let Some(exe_dir) = exe_dir() {
            let data_dir = exe_dir.join("data");
            if ensure_writable(&data_dir) {
                return Self {
                    data_dir,
                    music_dir: exe_dir.join("Music"),
                    portable: true,
                    documents_dir,
                };
            }
            eprintln!(
                "[paths] exe 同级不可写，回退到 app data: {}",
                exe_dir.display()
            );
        }

        let base = BaseDirs::new()
            .map(|dirs| dirs.data_dir().join("com.xjh.chocolatemusic"))
            .unwrap_or_else(|| std::env::temp_dir().join("ChocolateMusic"));

        let data_dir = base.join("data");
        let _ = fs::create_dir_all(&data_dir);

        Self {
            data_dir,
            music_dir: base.join("Music"),
            portable: false,
            documents_dir,
        }
    }

    /// 设备身份文件：`data/{name}`，必要时**从 Flutter 版的位置导入一次**
    ///
    /// Flutter 版走的是 `getApplicationDocumentsDirectory()`，也就是
    /// `C:\Users\<用户>\Documents\kugou_identity.json`（见 `KuGouRustAdapter`）；
    /// 这里跟其他配置一样放在 exe 同级的 `data/`，好处是整个文件夹拷走就带走了
    /// 设备身份。文件名两边一致，所以首次运行时把旧位置那份搬过来即可 ——
    /// 用户不用重新登录，酷狗那边也不会看到一台「新设备」。
    ///
    /// 导入只做一次：`data/` 里有了就以它为准。
    pub fn import_identity(&self, name: &str) -> PathBuf {
        let target = self.data_dir.join(name);
        if target.exists() {
            return target;
        }

        let Some(src) = self.documents_dir.as_ref().map(|d| d.join(name)) else {
            return target;
        };
        if !src.is_file() {
            return target;
        }

        match fs::copy(&src, &target) {
            Ok(_) => println!("[paths] 已从 {} 导入设备身份 {name}", src.display()),
            Err(e) => eprintln!("[paths] 导入 {name} 失败（将新建一份）: {e}"),
        }

        target
    }

    /// 酷狗设备身份文件
    ///
    /// ⚠️ 内含 `dfid` / `token`，**不要提交到版本库**。
    pub fn kugou_identity(&self) -> PathBuf {
        self.import_identity("kugou_identity.json")
    }

    /// 网易云设备身份文件
    ///
    /// ⚠️ 内含 cookie / token，**不要提交到版本库**。
    pub fn netease_identity(&self) -> PathBuf {
        self.import_identity("netease_identity.json")
    }

    /// 本地曲库的 SQLite 文件
    ///
    /// ⚠️ 文件名与 Flutter 版一致（`data/musicLibrary.db`），
    /// 两个版本共用同一个库，切来切去不用重建索引。
    pub fn library_db(&self) -> PathBuf {
        self.data_dir.join("musicLibrary.db")
    }
}

/// 可执行文件所在目录
fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// 建好下载目录及其两个子目录
///
/// 与 Flutter 版 `MusicManagement.applyDownloadDir` 一致：歌词和下载中的临时文件
/// 都放在下载目录**里面**，整个目录拷走就能带走全部内容。
///
/// ```text
/// Music/
///   {歌手} - {歌名}.mp3
///   Lyric/{歌手} - {歌名}.lrc
///   .tmp/music_{id}_{时间戳}.tmp     ← 下到一半的临时文件
/// ```
pub fn ensure_music_dirs(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::create_dir_all(dir.join("Lyric"))?;
    fs::create_dir_all(dir.join(".tmp"))?;
    Ok(())
}

/// 目录能否创建**并写入**
///
/// 建得出来不代表写得进去 —— 只读挂载或权限位不对时 `create_dir_all` 也会成功，
/// 所以实际写一个探针文件验证。
fn ensure_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }

    let probe = dir.join(".write-probe");
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_lyric_and_temp_subdirs() {
        let dir = std::env::temp_dir().join("chocolate_paths_test_music");
        let _ = fs::remove_dir_all(&dir);

        ensure_music_dirs(&dir).unwrap();

        assert!(dir.is_dir(), "下载目录本身");
        assert!(dir.join("Lyric").is_dir(), "歌词目录");
        assert!(dir.join(".tmp").is_dir(), "临时目录");

        let _ = fs::remove_dir_all(&dir);
    }

    /// 目录已经存在时再调一次不该报错（换回同一个地址、或启动时初始化）
    #[test]
    fn is_idempotent() {
        let dir = std::env::temp_dir().join("chocolate_paths_test_idempotent");
        let _ = fs::remove_dir_all(&dir);

        ensure_music_dirs(&dir).unwrap();
        ensure_music_dirs(&dir).unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    /// 首次运行要把 Flutter 版留在「文档」目录里的设备身份搬过来，
    /// 否则用户切过来等于换了一台设备，酷狗那边要重新认。
    #[test]
    fn imports_identity_from_documents_dir() {
        let root = std::env::temp_dir().join("chocolate_paths_test_identity");
        let _ = fs::remove_dir_all(&root);
        let docs = root.join("Documents");
        let data = root.join("app/data");
        fs::create_dir_all(&docs).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(docs.join("kugou_identity.json"), br#"{"dfid":"abc"}"#).unwrap();

        let paths = AppPaths {
            data_dir: data.clone(),
            music_dir: root.join("app/Music"),
            portable: true,
            documents_dir: Some(docs),
        };

        let p = paths.kugou_identity();
        assert_eq!(p, data.join("kugou_identity.json"));
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            r#"{"dfid":"abc"}"#,
            "内容要原样搬过来"
        );

        // 已经导入过就不该再覆盖：用户在新版本里换了身份，不能被旧文件盖回去
        fs::write(&p, "new").unwrap();
        assert_eq!(paths.kugou_identity(), p);
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");

        let _ = fs::remove_dir_all(&root);
    }

    /// 旧位置没有文件时不能报错，也不能凭空造一个
    #[test]
    fn missing_identity_is_just_a_path() {
        let root = std::env::temp_dir().join("chocolate_paths_test_identity_missing");
        let _ = fs::remove_dir_all(&root);
        let data = root.join("app/data");
        fs::create_dir_all(&data).unwrap();

        let paths = AppPaths {
            data_dir: data.clone(),
            music_dir: root.join("app/Music"),
            portable: true,
            documents_dir: Some(root.join("Documents")),
        };

        let p = paths.netease_identity();
        assert_eq!(p, data.join("netease_identity.json"));
        assert!(!p.exists(), "没有旧文件就不该写出任何东西");

        let _ = fs::remove_dir_all(&root);
    }
}
