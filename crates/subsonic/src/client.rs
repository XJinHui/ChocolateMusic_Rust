//! HTTP 传输层
//!
//! 对应 Dart 里那个 `baseUrl` 指向服务器、`connectTimeout/receiveTimeout` 各 10s
//! 的 Dio 实例。职责只有三件：把查询认证参数拼进 URL、发 GET、拆掉
//! `subsonic-response` 信封 —— 非 `ok` 一律转成 [`CloudError`]。

use serde_json::Value;

use chocolate_core::{CloudError, Result};

use crate::auth::build_url;
use crate::SubsonicConfig;

/// 请求超时（与 Dart 的 `connectTimeout` / `receiveTimeout` 一致）
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Subsonic 客户端：持有 reqwest 连接池与当前凭据
pub struct Client {
    http: reqwest::Client,
    config: SubsonicConfig,
}

impl Client {
    pub fn new(config: SubsonicConfig) -> Self {
        // 超时对齐 Dart。builder 失败极罕见（TLS 后端缺失），退回默认客户端。
        let http = reqwest::Client::builder()
            .connect_timeout(TIMEOUT)
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default();

        Self { http, config }
    }

    /// 当前凭据（解析时拼封面 URL 要用）
    pub fn config(&self) -> &SubsonicConfig {
        &self.config
    }

    /// 换账号：替换凭据（连接池保留）
    pub fn set_config(&mut self, config: SubsonicConfig) {
        self.config = config;
    }

    /// 发一次 GET，返回 `subsonic-response` 内层对象
    ///
    /// `extra` 是端点自己的查询参数（如 `id` / `query`），会拼在认证参数之后。
    pub async fn get(&self, endpoint: &str, extra: &[(&str, &str)]) -> Result<Value> {
        let url = self.url_for(endpoint, extra);

        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| CloudError::Http(e.to_string()))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| CloudError::Http(e.to_string()))?;

        // ⚠️ 错误里**不放整条 URL** —— 它带着密码 `p` 与 token `t`。
        if !status.is_success() {
            return Err(CloudError::Http(format!(
                "HTTP {} ({endpoint})",
                status.as_u16()
            )));
        }

        let body: Value = serde_json::from_str(&text)
            .map_err(|e| CloudError::Json(format!("{endpoint}: {e}")))?;

        Ok(unwrap_response(&body)?.clone())
    }

    /// 认证参数 + 端点参数 → 完整 URL
    fn url_for(&self, endpoint: &str, extra: &[(&str, &str)]) -> String {
        let mut pairs: Vec<(&str, &str)> = self.config.query_pairs().to_vec();
        pairs.extend_from_slice(extra);
        build_url(&self.config.base_url(), endpoint, &pairs)
    }
}

/// 校验 `subsonic-response` 信封，返回内层对象
///
/// 对应 Dart 的 `response.data['subsonic-response']['status'] != 'ok'` 判据：
/// 缺信封算解析错误，`status != "ok"` 算上游失败（带上 `error.code` / `error.message`）。
pub(crate) fn unwrap_response(body: &Value) -> Result<&Value> {
    let resp = body
        .get("subsonic-response")
        .ok_or_else(|| CloudError::Json("响应缺少 subsonic-response".into()))?;

    if resp.get("status").and_then(Value::as_str) != Some("ok") {
        let error = resp.get("error");
        let message = error
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("subsonic 返回失败")
            .to_string();
        let code = error.and_then(|e| e.get("code")).and_then(Value::as_i64);

        return Err(CloudError::Api {
            message,
            code,
            status: 502,
            body: body.to_string(),
        });
    }

    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_ok_status() {
        let body = json!({"subsonic-response": {"status": "ok", "version": "1.16.1"}});
        let inner = unwrap_response(&body).expect("ok 应通过");
        assert_eq!(inner.get("version").and_then(Value::as_str), Some("1.16.1"));
    }

    /// 失败判定：`status != "ok"` 即失败，并带上 error.code / error.message
    #[test]
    fn rejects_non_ok_status() {
        let body = json!({
            "subsonic-response": {
                "status": "failed",
                "version": "1.16.1",
                "error": {"code": 40, "message": "Wrong username or password"}
            }
        });

        let e = unwrap_response(&body).unwrap_err();
        assert_eq!(e.api_code(), Some(40));
        assert_eq!(e.api_message(), Some("Wrong username or password"));
    }

    /// 没有 `error` 节点、甚至没有 `status`，也算失败而不是 panic
    #[test]
    fn treats_missing_status_as_failure() {
        let e = unwrap_response(&json!({"subsonic-response": {}})).unwrap_err();
        assert_eq!(e.api_code(), None);
    }

    #[test]
    fn missing_envelope_is_a_json_error() {
        assert!(matches!(
            unwrap_response(&json!({"other": 1})).unwrap_err(),
            CloudError::Json(_)
        ));
    }
}
