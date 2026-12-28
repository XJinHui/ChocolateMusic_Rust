//! # chocolate-core —— 共享模型与音乐源抽象
//!
//! 四个音乐源（酷狗 / 网易云 / Navidrome / 本地）都实现 [`CloudService`]，
//! 上层只跟 [`models`] 里的模型打交道，不关心数据来自哪里。
//!
//! 对应 Flutter 版的 `lib/Cloud/CloudService.dart` + `lib/Type.dart`。
//!
//! ## 设计要点
//!
//! | 决策 | 理由 |
//! | --- | --- |
//! | 模型字段用 **camelCase** 序列化 | 直接作为 IPC 契约返回给前端，省掉一层 DTO 转换 |
//! | 时长统一 **毫秒** | 对齐 Flutter 版 `Type.dart`；各源在适配器里换算（酷狗上游给的是秒） |
//! | trait 用 `async_trait` | 原生 async fn in trait 不支持 `dyn`，而音乐源要在运行时切换 |

pub mod error;
pub mod models;
pub mod traits;

pub use error::{CloudError, Result};
pub use models::{Album, Music, Playlist, RecommendList, SearchResult, Singer};
pub use traits::CloudService;
