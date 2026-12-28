//! 音频播放
//!
//! 用 libmpv 作为播放内核 —— 与 Flutter 版的 `media_kit` 是同一个内核，
//! 所以播放行为（格式支持、seek、无缝衔接）完全一致。
//!
//! | 模块 | 职责 |
//! | --- | --- |
//! | [`ffi`] | libmpv 的最小 C 绑定 + 运行时加载 |
//! | [`player`] | 播放器封装与事件循环 |

pub mod ffi;
pub mod player;

pub use player::Player;
