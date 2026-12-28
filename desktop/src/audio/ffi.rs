//! libmpv 的最小 FFI 绑定
//!
//! # 为什么手写绑定而不是用现成的 crate
//!
//! `libmpv2` 是链接期绑定，在 Windows/MSVC 上需要一个 `mpv.lib` 导入库 ——
//! 而 `mpv-dev` 包只给了 GNU 风格的 `libmpv.dll.a`，MSVC 的链接器用不了。
//! 它也不支持运行时动态加载（v6 只有 `render` / `build_libmpv` 两个 feature）。
//!
//! 所以这里用 `libloading` **在运行时**从 exe 同级加载 `libmpv-2.dll`：
//!
//! | | 链接期绑定 | 运行时加载（本实现） |
//! | --- | --- | --- |
//! | 需要导入库 | 是 | 否 |
//! | DLL 缺失时 | 进程**启动即失败**，无提示 | 给出可读错误，应用照常起来（只是没声音） |
//! | 跨平台 | 每平台各配一套 | 换库名即可 |
//!
//! # 只绑了用得到的部分
//!
//! libmpv 的 C API 有上百个函数，播放音乐只需要十来个。刻意不绑全套 ——
//! 少一个函数就少一处签名写错的机会。

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;

use libloading::{Library, Symbol};

// ============================================================
//  C ABI 常量
// ============================================================

/// `mpv_format`（只列用得到的）
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

/// `mpv_event_id`（只列用得到的）
pub const MPV_EVENT_END_FILE: c_int = 7;

/// `mpv_end_file_reason`
pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

// ============================================================
//  C ABI 结构体
// ============================================================

/// `mpv_event`
#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

/// `mpv_event_end_file`
///
/// `MPV_EVENT_END_FILE` 时 [`MpvEvent::data`] 指向它。用它区分三种收尾：
/// 自然播完（EOF）、被顶掉（STOP）、**加载失败（ERROR）**。
#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

// ============================================================
//  函数表
// ============================================================

/// 从动态库里取出的函数指针集合
///
/// 字段签名逐一对照 `client.h`。`unsafe extern "C"` 是 C ABI 函数指针的正确写法。
pub struct Api {
    /// 持有 `Library` 才能保证函数指针不悬空 —— **不要删这个字段**
    _lib: Library,

    pub create: unsafe extern "C" fn() -> *mut c_void,
    pub initialize: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(*mut c_void),
    pub set_option_string: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub set_property_string:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub get_property: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int,
    pub command: unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int,
    pub wait_event: unsafe extern "C" fn(*mut c_void, c_double) -> *mut MpvEvent,
    pub wakeup: unsafe extern "C" fn(*mut c_void),
    pub error_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

/// 按平台列出候选库名，**exe 同级的优先**
#[cfg(target_os = "windows")]
const LIB_NAMES: &[&str] = &["libmpv-2.dll", "mpv-2.dll", "libmpv.dll"];

#[cfg(target_os = "macos")]
const LIB_NAMES: &[&str] = &["libmpv.2.dylib", "libmpv.dylib"];

#[cfg(all(unix, not(target_os = "macos")))]
const LIB_NAMES: &[&str] = &["libmpv.so.2", "libmpv.so"];

impl Api {
    /// 加载动态库并解析全部符号
    pub fn load() -> Result<Self, String> {
        let lib = load_library()?;

        // 安全：`Symbol<T>` 借用 `lib`，这里把函数指针**拷贝**出来。
        // 拷贝是安全的，因为 `Api` 同时持有 `_lib`，库不会被卸载。
        unsafe {
            Ok(Self {
                create: sym(&lib, b"mpv_create\0")?,
                initialize: sym(&lib, b"mpv_initialize\0")?,
                terminate_destroy: sym(&lib, b"mpv_terminate_destroy\0")?,
                set_option_string: sym(&lib, b"mpv_set_option_string\0")?,
                set_property_string: sym(&lib, b"mpv_set_property_string\0")?,
                get_property: sym(&lib, b"mpv_get_property\0")?,
                command: sym(&lib, b"mpv_command\0")?,
                wait_event: sym(&lib, b"mpv_wait_event\0")?,
                wakeup: sym(&lib, b"mpv_wakeup\0")?,
                error_string: sym(&lib, b"mpv_error_string\0")?,
                _lib: lib,
            })
        }
    }
}

/// 取一个符号并拷贝成函数指针
unsafe fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, String> {
    // 安全：调用方（`Api::load`）保证 `lib` 在 `Api` 存活期间不被卸载。
    let s: Symbol<T> = unsafe {
        lib.get(name).map_err(|e| {
            format!(
                "libmpv 缺少符号 {}: {e}",
                String::from_utf8_lossy(name).trim_end_matches('\0')
            )
        })?
    };
    Ok(*s)
}

/// 找并加载 libmpv
///
/// 先看 **exe 同级**（便携分发时 DLL 就在旁边），再让系统按名字找
/// （Linux 上装了系统 `libmpv` 的情况）。
fn load_library() -> Result<Library, String> {
    let mut tried: Vec<String> = Vec::new();

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.extend(LIB_NAMES.iter().map(|n| dir.join(n)));
    }
    candidates.extend(LIB_NAMES.iter().map(PathBuf::from));

    for path in &candidates {
        // 安全：加载任意动态库都可能执行其初始化代码。这里加载的是随应用分发的
        // 已知库，或系统已安装的同名库 —— 与任何 FFI 方案的风险相同。
        match unsafe { Library::new(path) } {
            Ok(lib) => return Ok(lib),
            Err(e) => tried.push(format!("  {} — {e}", path.display())),
        }
    }

    Err(format!(
        "找不到 libmpv，已尝试：\n{}\n\n\
         请把 libmpv-2.dll 放到可执行文件同级（开发时是 target/debug/ 或 target/release/）。",
        tried.join("\n")
    ))
}

/// 全局函数表
///
/// 动态库只加载一次。用 `OnceLock` 而不是 `lazy_static` —— 后者要额外依赖。
static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// 取全局函数表，首次调用时加载动态库
pub fn api() -> Result<&'static Api, String> {
    match API.get_or_init(Api::load) {
        Ok(a) => Ok(a),
        Err(e) => Err(e.clone()),
    }
}

// ============================================================
//  句柄封装
// ============================================================

/// 一个 mpv 实例
///
/// # 线程安全
///
/// libmpv 的文档保证：**命令可以从任意线程发出**，事件只能从创建它的那个线程读。
/// 所以这里标 `Send + Sync`，事件循环固定在一条线程上跑。
pub struct Mpv {
    api: &'static Api,
    handle: *mut c_void,
}

// 安全：见上面的说明。mpv 内部对命令做了同步。
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// 创建并初始化一个 mpv 实例
    ///
    /// `extra` 是附加的初始化选项，在默认项**之后**设置，可以覆盖它们。
    /// 例如测试里传 `("ao", "null")` 就能不依赖音频设备、也不出声。
    pub fn new_with(extra: &[(&str, &str)]) -> Result<Self, String> {
        let api = api()?;

        // 安全：mpv_create 无前置条件。
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create 返回了空指针".into());
        }

        let mpv = Self { api, handle };

        // 初始化**之前**设选项才生效
        let defaults = [
            ("vo", "null"),          // 纯音频：不要视频输出窗口
            ("audio-display", "no"), // 不把内嵌封面当视频放
            ("idle", "yes"),         // 播完不退出，等着下一次 loadfile
            // ⚠️ `keep-open` 不能少。
            //
            // 只有 `idle=yes` 时，mpv 播到 EOF 会把**文件卸载掉** —— `duration`
            // 立刻变回 0，紧接着的 `seek` 直接报 "error running command"。
            // 单曲循环那条 `seek(0).then(重播)` 因此连 then 都进不去。
            //
            // Flutter 用的 media_kit 底层同样是 mpv，但它默认带 keep-open，
            // 所以那边 `seek(Duration.zero).then(() => play())` 是能用的。
            ("keep-open", "yes"), // 播完保留当前文件，供 seek(0) 重播
            ("terminal", "no"),   // 不要抢占控制台
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
        ];

        for (k, v) in defaults.iter().copied().chain(extra.iter().copied()) {
            // 出错就销毁并返回，避免留下半个实例
            if let Err(e) = mpv.set_option(k, v) {
                drop(mpv);
                return Err(e);
            }
        }

        // 安全：handle 来自 mpv_create 且尚未初始化。
        let rc = unsafe { (api.initialize)(handle) };
        if rc < 0 {
            let msg = mpv.error_string(rc);

            // ⚠️ 这里**不能**手动 `terminate_destroy`：`mpv` 这个局部变量马上就要
            //    析构，`Drop` 里会再销毁一次 —— 对已经释放的句柄再操作一次是 UB。
            //    （上面 `set_option` 失败那条路用的是 `drop(mpv)`，销毁一次，
            //     那条是对的。）
            //
            //    直接返回，销毁交给 `Drop`：`mpv_terminate_destroy` 在句柄
            //    未初始化时同样有效（等价于 `mpv_destroy`）。
            return Err(format!("mpv_initialize 失败: {msg}"));
        }

        Ok(mpv)
    }

    /// 把错误码转成可读文本
    pub fn error_string(&self, code: c_int) -> String {
        // 安全：error_string 接受任意 int，返回静态字符串。
        let p = unsafe { (self.api.error_string)(code) };
        if p.is_null() {
            return format!("错误码 {code}");
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    fn check(&self, rc: c_int, what: &str) -> Result<(), String> {
        if rc < 0 {
            Err(format!("{what} 失败: {}", self.error_string(rc)))
        } else {
            Ok(())
        }
    }

    /// 设置选项（只在 `initialize` 前有效）
    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = cpair(name, value)?;
        // 安全：句柄有效，两个指针在调用期间都活着。
        let rc = unsafe { (self.api.set_option_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("设置选项 {name}"))
    }

    /// 设置属性（运行期可改）
    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = cpair(name, value)?;
        // 安全：同上。
        let rc = unsafe { (self.api.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("设置属性 {name}"))
    }

    /// 读双精度属性（`time-pos` / `duration` 用）
    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = CString::new(name).ok()?;
        let mut out: c_double = 0.0;

        // 安全：out 是本地变量，格式与类型匹配（DOUBLE ↔ c_double）。
        let rc = unsafe {
            (self.api.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut out as *mut c_double as *mut c_void,
            )
        };

        (rc >= 0).then_some(out)
    }

    /// 读布尔属性（`pause` 用）
    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let n = CString::new(name).ok()?;
        let mut out: c_int = 0;

        // 安全：FLAG ↔ c_int。
        let rc = unsafe {
            (self.api.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut out as *mut c_int as *mut c_void,
            )
        };

        (rc >= 0).then_some(out != 0)
    }

    /// 发一条命令，参数以 `None` 结尾
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("命令参数含 NUL 字节: {e}"))?;

        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());

        // 安全：ptrs 以 NULL 结尾（mpv 的约定），且 owned 在调用期间存活。
        let rc = unsafe { (self.api.command)(self.handle, ptrs.as_ptr()) };
        self.check(rc, &format!("命令 {}", args.first().unwrap_or(&"")))
    }

    /// 等待一个事件，最多 `timeout` 秒
    ///
    /// 超时返回 `MPV_EVENT_NONE`。**返回的指针由 mpv 拥有**，下次调用即失效，
    /// 不要 free。
    pub fn wait_event(&self, timeout: f64) -> Option<&MpvEvent> {
        // 安全：返回的指针在下次 wait_event 前有效，这里只做只读访问。
        let p = unsafe { (self.api.wait_event)(self.handle, timeout) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { &*p })
        }
    }

    /// 唤醒正在 `wait_event` 的线程
    pub fn wakeup(&self) {
        // 安全：无前置条件。
        unsafe { (self.api.wakeup)(self.handle) };
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // 安全：handle 由 mpv_create 创建且只销毁一次。
        unsafe { (self.api.terminate_destroy)(self.handle) };
    }
}

/// 两个 `CString` 一起造出来，保证调用期间都活着
fn cpair(a: &str, b: &str) -> Result<(CString, CString), String> {
    let ca = CString::new(a).map_err(|e| format!("名字含 NUL 字节: {e}"))?;
    let cb = CString::new(b).map_err(|e| format!("值含 NUL 字节: {e}"))?;
    Ok((ca, cb))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真机：能加载动态库并解析全部符号
    ///
    /// 这个测试**不需要联网**，但需要 `libmpv-2.dll` 在 exe 同级。
    /// 跑测试时 exe 在 `target/debug/deps/`，所以找不到也算正常 —— 见下面的断言。
    #[test]
    fn loads_library_and_resolves_symbols() {
        match api() {
            Ok(_) => {}
            Err(e) => {
                // 没放 DLL 时给出可读错误，而不是 panic
                assert!(
                    e.contains("找不到 libmpv"),
                    "加载失败时错误信息应说明原因，实际是: {e}"
                );
            }
        }
    }

    /// 真机：能建实例、设属性、发命令
    ///
    /// `cargo test -p chocolatemusic -- --ignored` 运行（需要 DLL 就位）。
    #[test]
    #[ignore = "需要 libmpv 在 exe 同级；用 --ignored 运行"]
    fn creates_instance_and_accepts_commands() {
        let mpv = Mpv::new_with(&[]).expect("应能创建 mpv 实例");

        // 未加载文件时 duration 读不到，但不该 panic
        assert!(mpv.get_f64("duration").is_none());

        // 音量是可写的，写完能读回来
        mpv.set_property("volume", "42").expect("设置音量应成功");
        let vol = mpv.get_f64("volume").expect("读音量应成功");
        assert!((vol - 42.0).abs() < 0.01, "音量应为 42，实际 {vol}");

        // 暂停标志是布尔属性
        mpv.set_property("pause", "yes").expect("设置暂停应成功");
        assert_eq!(mpv.get_flag("pause"), Some(true));

        // 空命令应返回错误而不是崩
        assert!(mpv.command(&["no-such-command"]).is_err());
    }
}
