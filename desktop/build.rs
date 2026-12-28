use std::path::PathBuf;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=icons/icon.ico");
        let version = env!("CARGO_PKG_VERSION");
        let numbers = format!(
            "CM_VERSION_NUM={},{},{},0",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH")
        );
        embed_resource::compile_for(
            "app.rc",
            ["chocolatemusic"],
            [numbers, format!("CM_VERSION={version}")],
        )
        .manifest_required()
        .expect("无法嵌入应用图标");
    }
    copy_libmpv();
}

/// 把 libmpv 动态库拷到构建产物旁边
///
/// libmpv 是**运行时**加载的（见 `src/audio/ffi.rs`），所以 `cargo run` / `cargo test`
/// 时它必须在可执行文件同级 —— 否则会得到「找不到 libmpv」。
fn copy_libmpv() {
    let out_dir = match std::env::var("OUT_DIR") {
        Ok(v) => PathBuf::from(v),
        Err(_) => return,
    };
    let Some(profile_dir) = out_dir
        .ancestors()
        .find(|p| p.file_name().is_some_and(|name| name == "build"))
        .and_then(|build| build.parent())
    else {
        return;
    };

    println!("cargo:rerun-if-changed=libmpv");
    let src = PathBuf::from("libmpv").join(lib_name());
    if !src.exists() {
        // 没放动态库也能编译，只是运行时没声音 —— 不打断构建
        println!(
            "cargo:warning=未找到 {}，音频功能在运行时将不可用",
            src.display()
        );
        return;
    }

    // 新版 Cargo 将测试二进制放在包的构建目录中，旧版使用 deps。
    for dir in [profile_dir.to_path_buf(), profile_dir.join("deps")] {
        if !dir.is_dir() {
            continue;
        }
        if let Err(e) = std::fs::copy(&src, dir.join(lib_name())) {
            println!(
                "cargo:warning=拷贝 {} 到 {} 失败: {e}",
                src.display(),
                dir.display()
            );
        }
    }
}

#[cfg(target_os = "windows")]
fn lib_name() -> &'static str {
    "libmpv-2.dll"
}

#[cfg(target_os = "macos")]
fn lib_name() -> &'static str {
    "libmpv.2.dylib"
}

#[cfg(all(unix, not(target_os = "macos")))]
fn lib_name() -> &'static str {
    "libmpv.so.2"
}
