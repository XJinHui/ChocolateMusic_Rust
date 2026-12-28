use super::*;

fn release(version: &str) -> Release {
    Release {
        tag_name: format!("v{version}"),
        draft: false,
        prerelease: false,
        assets: ["", "-modern"]
            .into_iter()
            .map(|suffix| Asset {
                name: format!("ChocolateMusic-{version}-gpui-windows-x64{suffix}.zip"),
                size: 128,
                digest: Some(format!("sha256:{}", "ab".repeat(32))),
            })
            .collect(),
    }
}

#[test]
fn only_new_stable_releases_with_matching_packages() {
    for version in ["1.2.0", "1.1.9", "2.0.0-beta.1", "1.2.0+build4"] {
        assert!(
            select(release(version), "1.2.0", "x64", false)
                .unwrap()
                .is_none()
        );
    }
    let mut draft = release("2.0.0");
    draft.draft = true;
    assert!(select(draft, VERSION, "x64", false).unwrap().is_none());
    let mut preview = release("2.0.0");
    preview.prerelease = true;
    assert!(select(preview, VERSION, "x64", true).unwrap().is_none());
    let next = select(release("1.10.0"), "1.2.0", "x64", true)
        .unwrap()
        .unwrap();
    assert!(
        next.url
            .ends_with("/v1.10.0/ChocolateMusic-1.10.0-gpui-windows-x64-modern.zip")
    );
    assert!(select(release("1.10.0"), "1.2.0", "arm64", true).is_err());
    let mut bad = release("1.10.0");
    bad.assets[0].digest = None;
    assert!(select(bad, "1.2.0", "x64", false).is_err());
}

#[test]
fn mirror_prefix_is_optional_and_limited_to_the_package() {
    let update = select(release("2.0.0"), "1.1.0", "x64", false)
        .unwrap()
        .unwrap();
    assert!(mirror_url(DownloadMirror::Github, &update.url).is_none());
    for mirror in [DownloadMirror::Ghfast, DownloadMirror::GhProxy] {
        let url = mirror_url(mirror, &update.url).unwrap();
        assert!(url.starts_with("https://") && url.ends_with(&update.url));
        assert!(url.contains("/https://github.com/XJinHui/ChocolateMusic_Rust/releases/download/"));
    }
}

// 安装助手使用与发布版相同的 Windows PowerShell，所有文件均在独立临时目录中。
#[cfg(windows)]
#[test]
fn installer_verifies_digest_rolls_back_and_preserves_user_files() {
    use std::{fs, os::windows::process::CommandExt, process::Command};
    let ps = Path::new(&std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let root = tempfile::Builder::new()
        .prefix("音乐 & update ")
        .tempdir()
        .unwrap();
    let root = root.path();
    let names = [
        "Bootstrap-Icons-LICENSE.txt",
        "libmpv-2.dll",
        "chocolatemusic.exe",
    ];
    let payload = root.join("payload");
    fs::create_dir(&payload).unwrap();
    for name in names {
        fs::write(root.join(name), b"old").unwrap();
        fs::write(payload.join(name), b"new").unwrap();
    }
    for dir in ["data", "Music"] {
        fs::create_dir(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("keep.txt"), b"keep").unwrap();
    }
    let zip = root.join("fixture.zip");
    let status = Command::new(&ps)
        .env("PSModulePath", ps.with_file_name("Modules"))
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::CreateFromDirectory('payload','fixture.zip')",
        ])
        .current_dir(root)
        .creation_flags(0x08000000)
        .status()
        .unwrap();
    assert!(status.success());
    let hash = format!("{:x}", Sha256::digest(fs::read(&zip).unwrap()));
    let run = |digest: &str| {
        let staging = tempfile::Builder::new()
            .prefix(".chocolate-update-")
            .tempdir_in(root)
            .unwrap();
        fs::copy(&zip, staging.path().join("update.zip")).unwrap();
        let output = Command::new(&ps)
            .env("PSModulePath", ps.with_file_name("Modules"))
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("install.ps1"),
            ])
            .env("CM_STAGE", staging.path())
            .env("CM_PARENT", "2147483647")
            .env("CM_DIGEST", digest)
            .env("CM_RESTART", "0")
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        if !output.status.success() {
            eprintln!(
                "{} {:?}",
                String::from_utf8_lossy(&output.stderr),
                fs::read_to_string(root.join("ChocolateMusic-update-error.log"))
            );
        }
        output.status.success()
    };
    assert!(!run(&"a".repeat(64)));
    assert_eq!(fs::read(root.join(names[2])).unwrap(), b"old");
    // 模拟有播放器实例仍然占用主程序。
    use std::os::windows::fs::OpenOptionsExt;
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(root.join(names[2]))
        .unwrap();
    assert!(!run(&hash));
    drop(locked);
    for name in names {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"old");
    }
    assert!(run(&hash));
    for name in names {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"new");
    }
    for dir in ["data", "Music"] {
        assert_eq!(fs::read(root.join(dir).join("keep.txt")).unwrap(), b"keep");
    }
    assert!(!root.join("ChocolateMusic-update-error.log").exists());
}
