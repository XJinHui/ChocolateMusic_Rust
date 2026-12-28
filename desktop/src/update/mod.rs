//! 版本与摘要只取自 GitHub 官方 API。镜像只用于下载公开的 ZIP。
use crate::config::setting::DownloadMirror;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;

#[cfg(test)]
mod tests;

pub const REPOSITORY: &str = "XJinHui/ChocolateMusic_Rust";
pub const RELEASES: &str = "https://github.com/XJinHui/ChocolateMusic_Rust/releases";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Update {
    pub version: Version,
    url: String,
    size: u64,
    sha256: String,
}

pub struct Prepared {
    staging: TempDir,
    digest: String,
}

fn select(
    release: Release,
    current: &str,
    arch: &str,
    modern: bool,
) -> Result<Option<Update>, String> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let tag = release.tag_name;
    let version =
        Version::parse(tag.strip_prefix('v').unwrap_or(&tag)).map_err(|_| "发布版本号格式错误")?;
    let installed = Version::parse(current).map_err(|_| "本地版本号格式错误")?;
    if !version.pre.is_empty() || !version.cmp_precedence(&installed).is_gt() {
        return Ok(None);
    }
    let suffix = if modern { "-modern" } else { "" };
    let name = format!("ChocolateMusic-{version}-gpui-windows-{arch}{suffix}.zip");
    let file = release
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| format!("v{version} 暂无匹配当前配色和架构的安装包"))?;
    if !(1..=LIMIT).contains(&file.size) {
        return Err("更新包大小异常".into());
    }
    let sha256 = file
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("GitHub 未提供有效的 SHA-256 校验值")?
        .to_ascii_lowercase();
    Ok(Some(Update {
        version,
        url: format!("{RELEASES}/download/{tag}/{name}"),
        size: file.size,
        sha256,
    }))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("ChocolateMusic/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "无法初始化更新服务".into())
}

pub async fn check() -> Result<Option<Update>, String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return Err("当前架构请手动更新".into()),
    };
    let response = client()?
        .get(format!(
            "https://api.github.com/repos/{REPOSITORY}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| "无法连接 GitHub，请稍后重试")?;
    if !response.status().is_success() {
        return Err(format!(
            "无法查询 GitHub 版本（HTTP {}）",
            response.status().as_u16()
        ));
    }
    let data = response.bytes().await.map_err(|_| "读取版本信息失败")?;
    let release = serde_json::from_slice(&data).map_err(|_| "GitHub 返回的版本信息格式错误")?;
    select(release, VERSION, arch, cfg!(feature = "modern"))
}

fn mirror_url(mirror: DownloadMirror, original: &str) -> Option<String> {
    let proxy = match mirror {
        DownloadMirror::Github => return None,
        DownloadMirror::Ghfast => "https://ghfast.top/",
        DownloadMirror::GhProxy => "https://gh-proxy.com/",
    };
    Some(format!("{proxy}{original}"))
}

async fn transfer(
    url: &str,
    update: &Update,
    path: &Path,
    progress: &impl Fn(u8),
) -> Result<(), String> {
    let mut response = client()?
        .get(url)
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "更新包下载失败，请切换下载源重试")?;
    if response
        .content_length()
        .is_some_and(|size| size != update.size)
    {
        return Err("更新包大小不符".into());
    }
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|_| "无法创建更新文件")?;
    let mut digest = Sha256::new();
    let mut received = 0;
    let mut previous = 0;
    progress(0);
    while let Some(chunk) = response.chunk().await.map_err(|_| "更新下载中断")? {
        received += chunk.len() as u64;
        if received > update.size {
            return Err("更新包超出预计大小".into());
        }
        digest.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|_| "无法保存更新包，请检查磁盘空间")?;
        let pct = (received * 100 / update.size) as u8;
        if pct != previous {
            progress(pct);
            previous = pct;
        }
    }
    file.flush().await.map_err(|_| "更新包写入失败")?;
    if received != update.size || format!("{:x}", digest.finalize()) != update.sha256 {
        return Err("更新包校验失败，已停止安装".into());
    }
    Ok(())
}

pub fn can_install() -> bool {
    cfg!(all(windows, not(debug_assertions)))
        && std::env::current_exe()
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|n| n.eq_ignore_ascii_case("chocolatemusic.exe"))
            })
            .unwrap_or(false)
}

pub async fn prepare(
    update: Update,
    mirror: DownloadMirror,
    progress: impl Fn(u8),
) -> Result<Prepared, String> {
    if !can_install() {
        return Err("请在 Windows 正式版中安装更新".into());
    }
    let exe = std::env::current_exe().map_err(|_| "无法定位安装目录")?;
    let staging = tempfile::Builder::new()
        .prefix(".chocolate-update-")
        .tempdir_in(exe.parent().ok_or("安装路径无效")?)
        .map_err(|_| "安装目录不可写，请手动更新")?;
    let path = staging.path().join("update.zip");
    let mirrored = if let Some(url) = mirror_url(mirror, &update.url) {
        transfer(&url, &update, &path, &progress).await.is_ok()
    } else {
        false
    };
    if !mirrored {
        transfer(&update.url, &update, &path, &progress).await?;
    }
    Ok(Prepared {
        staging,
        digest: update.sha256,
    })
}

impl Prepared {
    /// 启动系统自带的安装助手。所有路径通过环境变量传递，脚本不拼接用户输入。
    pub fn launch(self, restart: bool) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::{
                os::windows::process::CommandExt,
                process::{Command, Stdio},
            };
            let system = std::env::var_os("SystemRoot").ok_or("未找到 Windows 系统目录")?;
            let ps = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
            Command::new(&ps)
                .env("PSModulePath", ps.with_file_name("Modules"))
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    include_str!("install.ps1"),
                ])
                .env("CM_STAGE", self.staging.path())
                .env("CM_DIGEST", self.digest)
                .env("CM_PARENT", std::process::id().to_string())
                .env("CM_RESTART", if restart { "1" } else { "0" })
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .spawn()
                .map_err(|e| format!("启动更新助手失败：{e}"))?;
            let _ = self.staging.keep();
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (self.staging, self.digest, restart);
            Err("当前系统请手动更新".into())
        }
    }
}
