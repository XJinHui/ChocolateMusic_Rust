//! GPUI 视图与 Tokio 任务共享同一份应用服务。

use std::sync::OnceLock;

use tokio::sync::Mutex;

use chocolate_core::CloudError;

use crate::audio::Player;
use crate::cloud::{CloudState, KugouService, NeteaseService, SubsonicService};
use crate::config::ConfigStore;
use crate::download::Downloader;
use crate::library::Library;
use crate::paths::AppPaths;

pub struct AppState {
    /// 目录解析结果（便携式优先）
    pub paths: AppPaths,

    /// 配置读写（`data/` 下的 JSON）
    pub config: ConfigStore,

    /// 播放器
    ///
    /// 动态库缺失时为 `None` —— **应用照常启动，只是没有声音**，
    /// 播放命令会返回可读的错误说明。这比让整个进程起不来好。
    pub audio: Option<Player>,

    /// 在线歌曲下载器（持有一个 HTTP 客户端，连接池复用）
    pub downloader: Downloader,

    /// 已验证的更新包由主窗口关闭回调接管，关窗时视图可能已被销毁。
    pub pending_update: std::sync::Mutex<Option<crate::update::Prepared>>,

    /// 本地曲库
    ///
    /// 打不开（磁盘满 / 文件损坏）时为 `None` —— 与播放器一样，
    /// **应用照常启动**，只是本地下载页是空的。
    library: Option<Library>,

    /// 音乐源调度（惰性创建，见 [`AppState::cloud`]）
    cloud: OnceLock<Mutex<CloudState>>,
}

impl AppState {
    pub fn new(paths: AppPaths, audio: Option<Player>) -> Self {
        let config = ConfigStore::new(&paths);

        // 曲库打不开不该拦住启动 —— 本地下载页空着就是了
        let library = match Library::open(&paths.library_db()) {
            Ok(lib) => Some(lib),
            Err(e) => {
                eprintln!("[library] 曲库打不开，本次运行没有本地曲库：{e}");
                None
            }
        };

        Self {
            paths,
            config,
            audio,
            downloader: Downloader::new(),
            pending_update: std::sync::Mutex::new(None),
            library,
            cloud: OnceLock::new(),
        }
    }

    /// 本地曲库；打不开时给出可读错误而不是 panic
    pub fn library(&self) -> Result<&Library, CloudError> {
        self.library
            .as_ref()
            .ok_or_else(|| CloudError::Io("本地曲库不可用（数据库打不开）".into()))
    }

    /// 取音乐源调度器，首次调用时创建
    ///
    /// 在 Tokio 任务中创建各源客户端，保证网络请求使用同一个运行时。
    ///
    /// `CloudService` 的写操作要 `&mut self`（登录态、本地缓存），而请求要跨
    /// `.await`。用 tokio 的异步锁而非 `std::sync::Mutex`：标准库的锁跨 await
    /// 会阻塞整个 executor。
    pub fn cloud(&self) -> &Mutex<CloudState> {
        self.cloud.get_or_init(|| {
            // 账号数据要在建客户端之前读，它决定了默认激活哪个源
            let accounts = self.config.account_data();

            let kugou = KugouService::new(kugou::KuGouClient::with_identity_file(
                // 概念版（`lite`）—— 与原部署 `platform=lite` 一致
                kugou::Platform::Lite,
                self.paths.kugou_identity(),
            ));

            let netease = NeteaseService::new(netease::NetEaseClient::with_identity_file(
                self.paths.netease_identity(),
            ));

            // Navidrome：空配置即可，凭据由 `apply_account_credentials` 灌入
            let subsonic = SubsonicService::new();

            Mutex::new(CloudState::new(accounts, kugou, netease, subsonic))
        })
    }
}
