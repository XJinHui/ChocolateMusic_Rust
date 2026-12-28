//! 统一错误类型
//!
//! 只含 `String` / 数字 / `Option` —— 这样能直接序列化成 JSON 传给前端，
//! 不需要在 IPC 边界上再包一层。
//!
//! 各音乐源自己的错误类型（`kugou::Error` / `netease::Error`）在**适配器**里
//! 转换成它，`core` 不依赖任何具体音乐源。

use serde::{Serialize, Serializer};

/// 统一 `Result`
pub type Result<T> = std::result::Result<T, CloudError>;

/// 音乐源操作失败
///
/// ⚠️ **`Serialize` 是手写的，不能改成 `derive`**。
///
/// 原本用的是 `#[derive(Serialize)] #[serde(tag = "kind")]` —— 内部标签的
/// 序列化**不支持带数据的 newtype 变体**（`Http(String)` / `Json(String)` /
/// `Io(String)` / `Invalid(String)` / `Unsupported(String)` / `Crypto(String)`），
/// 一序列化就在运行时失败：
///
/// ```text
/// cannot serialize tagged newtype variant CloudError::Json containing a string
/// ```
///
/// 结果前端拿到的不是「解析错误: xxx」而是这句话本身 —— 真实原因被吞掉。
/// `Api`（结构体变体）和 `NotLoggedIn`（单元变体）恰好能过，所以一直没暴露。
///
/// 手写之后每个变体都输出 `{ kind, message, ... }`，与前端 `types.ts` 里
/// `CloudError = { kind: string; message?: string }` 的形状一致。
#[derive(Debug, Clone, thiserror::Error)]
pub enum CloudError {
    /// 上游业务失败（有明确的错误码 / 消息）
    #[error("{message}")]
    Api {
        /// 可读的错误描述
        message: String,
        /// 上游错误码（各源含义不同）
        code: Option<i64>,
        /// 归一化后的状态码
        status: u16,
        /// 完整响应体，便于排查
        body: String,
    },

    /// 网络错误
    #[error("网络错误: {0}")]
    Http(String),

    /// 响应解析失败
    #[error("解析错误: {0}")]
    Json(String),

    /// 加密 / 解密失败
    #[error("加密错误: {0}")]
    Crypto(String),

    /// 文件读写失败
    #[error("IO 错误: {0}")]
    Io(String),

    /// 参数缺失或非法
    #[error("参数错误: {0}")]
    Invalid(String),

    /// 需要登录
    #[error("需要登录")]
    NotLoggedIn,

    /// 当前音乐源不支持该能力
    ///
    /// 例如 Navidrome 没有「推荐歌单」，酷狗的 VIP 接口对其他源无意义。
    #[error("当前音乐源不支持: {0}")]
    Unsupported(String),
}

impl Serialize for CloudError {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = s.serialize_map(None)?;

        // 每个变体都写成 { kind, message, ... }，与前端 types.ts 的形状一致
        match self {
            Self::Api {
                message,
                code,
                status,
                body,
            } => {
                map.serialize_entry("kind", "api")?;
                map.serialize_entry("message", message)?;
                map.serialize_entry("code", code)?;
                map.serialize_entry("status", status)?;
                map.serialize_entry("body", body)?;
            }
            Self::Http(message) => {
                map.serialize_entry("kind", "http")?;
                map.serialize_entry("message", message)?;
            }
            Self::Json(message) => {
                map.serialize_entry("kind", "json")?;
                map.serialize_entry("message", message)?;
            }
            Self::Crypto(message) => {
                map.serialize_entry("kind", "crypto")?;
                map.serialize_entry("message", message)?;
            }
            Self::Io(message) => {
                map.serialize_entry("kind", "io")?;
                map.serialize_entry("message", message)?;
            }
            Self::Invalid(message) => {
                map.serialize_entry("kind", "invalid")?;
                map.serialize_entry("message", message)?;
            }
            Self::Unsupported(message) => {
                map.serialize_entry("kind", "unsupported")?;
                map.serialize_entry("message", message)?;
            }
            Self::NotLoggedIn => {
                map.serialize_entry("kind", "notLoggedIn")?;
            }
        }

        map.end()
    }
}

impl CloudError {
    /// 参数错误
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::Invalid(msg.into())
    }

    /// 不支持的能力
    pub fn unsupported(what: impl Into<String>) -> Self {
        Self::Unsupported(what.into())
    }

    /// 上游给的可读消息（若有）
    pub fn api_message(&self) -> Option<&str> {
        match self {
            Self::Api { message, .. } => Some(message),
            _ => None,
        }
    }

    /// 上游错误码（若有）
    pub fn api_code(&self) -> Option<i64> {
        match self {
            Self::Api { code, .. } => *code,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_with_kind_tag() {
        let e = CloudError::Api {
            message: "Parameter Error".into(),
            code: Some(152),
            status: 502,
            body: "{}".into(),
        };
        let v = serde_json::to_value(&e).unwrap();

        assert_eq!(v["kind"], "api");
        assert_eq!(v["message"], "Parameter Error");
        assert_eq!(v["code"], 152);
    }

    #[test]
    fn unit_variant_serializes() {
        let v = serde_json::to_value(CloudError::NotLoggedIn).unwrap();
        assert_eq!(v["kind"], "notLoggedIn");
    }

    /// ⚠️ 回归闸门：**每个变体都必须能序列化**。
    ///
    /// 之前用 `#[serde(tag = "kind")]` 派生，带 `String` 的 newtype 变体在
    /// 序列化时会直接报错（"cannot serialize tagged newtype variant"），
    /// 前端拿到的是那句报错而不是真实原因。这条测试把六个变体全钉住。
    #[test]
    fn every_variant_serializes() {
        let cases: Vec<(CloudError, &str)> = vec![
            (
                CloudError::Api {
                    message: "Parameter Error".into(),
                    code: Some(152),
                    status: 502,
                    body: "{}".into(),
                },
                "api",
            ),
            (CloudError::Http("连接超时".into()), "http"),
            (CloudError::Json("unexpected character".into()), "json"),
            (CloudError::Crypto("解密失败".into()), "crypto"),
            (CloudError::Io("文件不存在".into()), "io"),
            (CloudError::Invalid("参数缺失".into()), "invalid"),
            (CloudError::Unsupported("Navidrome 没有推荐歌单".into()), "unsupported"),
            (CloudError::NotLoggedIn, "notLoggedIn"),
        ];

        for (err, kind) in cases {
            let v = serde_json::to_value(&err)
                .unwrap_or_else(|e| panic!("{kind} 序列化失败: {e}"));
            assert_eq!(v["kind"], kind, "{kind} 的 kind 不对");
            // 除单元变体外都要带上可读消息（前端 `describe()` 读的就是它）
            if kind != "notLoggedIn" {
                assert!(
                    v["message"].as_str().is_some_and(|s| !s.is_empty()),
                    "{kind} 缺少 message"
                );
            }
        }
    }
}
