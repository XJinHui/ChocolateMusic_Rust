//! 账号数据
//!
//! ⚠️ **JSON 结构必须与 Flutter 版 `lib/Type.dart` 完全一致** ——
//! 用户升级后要能直接读原来那份 `data/accountData.json`，不能要求重新登录。
//! 所以字段名（包括 `t_expire_time` 这种 snake_case 与 camelCase 混用的）
//! 都按 Dart 的 `toJson()` 原样保留。

use serde::{Deserialize, Serialize};

use crate::cloud::SourceKind;

/// 酷狗账号
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KugouAccount {
    pub token: String,
    pub userid: String,
    /// token 过期时间（秒级时间戳）
    #[serde(default)]
    pub t_expire_time: i64,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub dfid: String,
    #[serde(default)]
    pub url: String,
}

impl KugouAccount {
    /// token 是否已经过期
    ///
    /// 对应 Dart `KuGou.login()` 开头那句
    /// `t_expire_time < currentSeconds && t_expire_time != 0` —— 过期就判定
    /// 「未登录」，界面退回登录页。
    ///
    /// ⚠️ `0` 表示**过期时间未知**（扫码响应里没有这个字段，补拉失败时会落 0），
    /// **不是**「1970 年就过期了」。那种情况当成有效，让后续请求自己去试 ——
    /// 否则一次网络抖动就会让用户被迫重新登录。
    pub fn is_token_expired(&self) -> bool {
        self.t_expire_time != 0 && self.t_expire_time < now_secs()
    }
}

/// 当前时间的秒级时间戳
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 网易云账号
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NeteaseAccount {
    #[serde(default)]
    pub cookies: String,
    #[serde(default)]
    pub login_type: i64,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub userid: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub url: String,
}

/// Navidrome 账号
///
/// 字段名是 Subsonic 协议要求的短名（`u` 用户名 / `t` token / `s` salt …），
/// 不是笔误。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NavidromeAccount {
    pub u: String,
    #[serde(default)]
    pub t: String,
    #[serde(default)]
    pub p: String,
    #[serde(default)]
    pub s: String,
    #[serde(default = "default_api_version")]
    pub v: String,
    #[serde(default = "default_client")]
    pub c: String,
    #[serde(default = "default_format")]
    pub f: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
}

fn default_api_version() -> String {
    "1.16.1".into()
}
fn default_client() -> String {
    "ChocolateMusic".into()
}
fn default_format() -> String {
    "json".into()
}

impl Default for NavidromeAccount {
    fn default() -> Self {
        Self {
            u: String::new(),
            t: String::new(),
            p: String::new(),
            s: String::new(),
            v: default_api_version(),
            c: default_client(),
            f: default_format(),
            name: String::new(),
            url: String::new(),
        }
    }
}

/// 三个源的账号列表
///
/// 用元组结构体而不是 `[Vec<_>; 3]` —— 三种账号类型完全不同，数组装不下。
/// serde 把元组结构体序列化成 **JSON 数组**，正好对上 Dart 那边的
/// `List<List<dynamic>> data = [[], [], []]`。
///
/// 下标约定：`0` 酷狗 / `1` 网易云 / `2` Navidrome。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountLists(
    pub Vec<KugouAccount>,
    pub Vec<NeteaseAccount>,
    pub Vec<NavidromeAccount>,
);

impl AccountLists {
    /// 按源类型取账号数量
    pub fn len_of(&self, source: SourceKind) -> usize {
        match source {
            SourceKind::Kugou => self.0.len(),
            SourceKind::Netease => self.1.len(),
            SourceKind::Navidrome => self.2.len(),
            SourceKind::Local => 0,
        }
    }
}

/// 全部账号数据
///
/// `login = [源类型, 该源内的账号索引]`；`[-1, -1]` 表示未登录。
///
/// ⚠️ **不能 derive `Default`** —— 那会给 `login` 填 `[0, 0]`（i32 的默认值），
/// 而 `[0, 0]` 的语义是「已登录酷狗的第 0 个账号」，会让程序在没有任何账号时
/// 以为自己登录了。必须手写 `Default`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountData {
    #[serde(default = "default_login")]
    pub login: [i32; 2],
    #[serde(default)]
    pub data: AccountLists,
}

fn default_login() -> [i32; 2] {
    [-1, -1]
}

impl Default for AccountData {
    fn default() -> Self {
        Self {
            login: default_login(),
            data: AccountLists::default(),
        }
    }
}

impl AccountData {
    /// 是否已登录
    pub fn is_logged_in(&self) -> bool {
        self.login[0] >= 0 && self.login[1] >= 0
    }

    /// 当前登录的源
    pub fn current_source(&self) -> Option<SourceKind> {
        if !self.is_logged_in() {
            return None;
        }
        SourceKind::from_index(self.login[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用 Flutter 版真实产出的 JSON 形状验证兼容性
    #[test]
    fn parses_flutter_account_data() {
        let json = r#"{
            "login": [0, 0],
            "data": [
                [{
                    "token": "tok", "userid": "123", "t_expire_time": 1791468559,
                    "cover": "c", "nickname": "光珲", "dfid": "df", "url": "u"
                }],
                [],
                []
            ]
        }"#;

        let a: AccountData = serde_json::from_str(json).unwrap();
        assert_eq!(a.login, [0, 0]);
        assert!(a.is_logged_in());
        assert_eq!(a.current_source(), Some(SourceKind::Kugou));

        let cur = &a.data.0[0];
        assert_eq!(cur.nickname, "光珲");
        assert_eq!(cur.cover, "c");
        assert_eq!(cur.t_expire_time, 1791468559);
    }

    /// 回写时必须仍是 Flutter 能读的形状（snake_case 的 t_expire_time）
    #[test]
    fn writes_flutter_compatible_json() {
        let mut a = AccountData::default();
        a.data.0.push(KugouAccount {
            token: "t".into(),
            t_expire_time: 42,
            ..Default::default()
        });

        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["data"][0][0]["t_expire_time"], 42);
        assert_eq!(v["login"][0], -1);
    }

    #[test]
    fn empty_data_defaults_to_not_logged_in() {
        let a: AccountData = serde_json::from_str("{}").unwrap();
        assert_eq!(a.login, [-1, -1]);
        assert!(!a.is_logged_in());
        assert!(a.current_source().is_none());
    }

    #[test]
    fn navidrome_keeps_short_field_names() {
        let json = r#"{"u":"me","t":"tk","s":"sa","name":"家里","url":"http://x"}"#;
        let n: NavidromeAccount = serde_json::from_str(json).unwrap();
        assert_eq!(n.u, "me");
        assert_eq!(n.v, "1.16.1", "缺省字段要补上 Subsonic 要求的默认值");
        assert_eq!(n.f, "json");
    }

    /// 酷狗 token 过期判定 —— 对应 Dart `KuGou.login()` 开头那句判断
    #[test]
    fn kugou_token_expiry_matches_dart() {
        let now = now_secs();

        let mut a = KugouAccount {
            t_expire_time: now + 3600,
            ..Default::default()
        };
        assert!(!a.is_token_expired(), "还没到期");

        a.t_expire_time = now - 1;
        assert!(a.is_token_expired(), "已经过了");

        // ⚠️ 0 表示「过期时间未知」，不是「1970 年就过期了」。
        //    Dart 那边写的是 `t_expire_time < now && t_expire_time != 0` ——
        //    少了后半句，扫码补拉失败（`t_expire_time` 落 0）的账号会当场被登出。
        a.t_expire_time = 0;
        assert!(!a.is_token_expired(), "0 = 未知，该当成有效");
    }
}
