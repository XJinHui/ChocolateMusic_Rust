//! Subsonic 认证
//!
//! Subsonic **没有登录接口** —— 每次请求都把凭据放在查询串里：
//!
//! | 参数 | 含义 |
//! | --- | --- |
//! | `u` | 用户名 |
//! | `t` | `md5(密码 + 盐)`（十六进制） |
//! | `s` | 盐（每次登录随机生成一次，之后固定） |
//! | `v` | API 版本（`1.16.1`） |
//! | `c` | 客户端名（`ChocolateMusic`） |
//! | `f` | 响应格式（`json`） |
//!
//! 对应 Dart 的 `generateSalt()` / `computeMd5WithSalt()` 与
//! `NavidromeData.toJson()`。登录校验只是拿这套参数打一次 `/ping.view`。

use rand::Rng;

/// 生成六位随机数字盐值（`100000..=999999`）
///
/// 与 Dart 的 `generateSalt()` 一致：`min + random.nextInt(max - min + 1)`。
pub fn generate_salt() -> String {
    rand::thread_rng().gen_range(100_000..=999_999).to_string()
}

/// `md5(密码 + 盐)` 的小写十六进制串
///
/// 与 Dart 的 `computeMd5WithSalt()` 一致：拼接字符串 → UTF-8 → MD5 → hex。
pub fn md5_with_salt(password: &str, salt: &str) -> String {
    use md5::{Digest, Md5};

    let mut hasher = Md5::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    hex::encode(hasher.finalize())
}

/// 把 `key=value` 拼成 `{base}/{endpoint}?k1=v1&k2=v2`
///
/// `value` 一律做百分号编码 —— 密码 / 歌单 ID 里可能有 `&`、`+`、空格。
pub(crate) fn build_url(base: &str, endpoint: &str, pairs: &[(&str, &str)]) -> String {
    let query = pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    format!("{base}/{endpoint}?{query}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salt_is_six_digits_in_range() {
        for _ in 0..200 {
            let s = generate_salt();
            assert_eq!(s.len(), 6, "盐值应是六位：{s}");
            let n: u32 = s.parse().expect("盐值应全是数字");
            assert!((100_000..=999_999).contains(&n), "盐值越界：{n}");
        }
    }

    /// 对照已知的 MD5 向量锁住哈希实现（空盐即 `md5(密码)`）
    #[test]
    fn md5_with_salt_matches_known_vectors() {
        assert_eq!(
            md5_with_salt("abc", ""),
            "900150983cd24fb0d6963f7d28e17f72",
            "md5(\"abc\")"
        );
        assert_eq!(
            md5_with_salt("secret", "123456"),
            "e7703b4537789d7055f55048e8f9d25c",
            "md5(\"secret\" + \"123456\")"
        );
    }

    #[test]
    fn build_url_encodes_query_values() {
        let url = build_url("http://h/rest", "stream.view", &[("id", "a b&c")]);
        assert_eq!(url, "http://h/rest/stream.view?id=a%20b%26c");
    }
}
