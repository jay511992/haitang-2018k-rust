use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 数值字段在不同版本的服务端可能是 JSON 数字、带引号的数字或 null。
pub(crate) fn number_or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr + Default,
{
    let s = string_or_default(deserializer)?;
    if s.trim().is_empty() {
        Ok(T::default())
    } else {
        s.trim()
            .parse()
            .map_err(|_| serde::de::Error::custom("不是有效数字"))
    }
}

pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

pub(crate) fn bool_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::String(s) => crate::Tools::to_boolean(s),
        Value::Number(n) => crate::Tools::to_boolean(&n.to_string()),
        _ => None,
    }
}

fn bool_field<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    bool_value(&Value::deserialize(deserializer)?)
        .ok_or_else(|| serde::de::Error::custom("不是有效布尔值"))
}

// 老版响应有时只含 data。缺少 success 和明确返回 false 的含义不同。
pub(crate) fn success(value: &Value) -> crate::Result<Option<bool>> {
    value
        .get("success")
        .or_else(|| value.get("Success"))
        .map(|v| bool_value(v).ok_or_else(|| crate::Error::Api("无效的 success 字段".into())))
        .transpose()
}

pub(crate) fn rejection(value: &Value) -> crate::Error {
    let message = value
        .get("message")
        .or_else(|| value.get("Message"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("服务器拒绝了请求");
    crate::Error::Api(message.into())
}

/// 将 API 中可能是字符串、数字或布尔值的字段统一读成字符串。
pub(crate) fn string_or_default<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(v) => v,
        serde_json::Value::Bool(v) => v.to_string(),
        serde_json::Value::Number(v) => v.to_string(),
        other => other.to_string(),
    })
}

/// 2018K 服务端的原始响应模型。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(non_snake_case)]
pub struct Json2018K {
    #[serde(default, deserialize_with = "string_or_default")]
    pub author: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub mandatoryUpdate: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub softwareMd5: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub softwareName: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub notice: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub versionInformation: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub softwareId: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub downloadLink: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub versionNumber: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub numberOfVisits: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub miniVersion: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub timeStamp: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub networkVerificationId: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub isItEffective: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub numberOfDays: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub numberOfHours: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub numberOfMinutes: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub networkVerificationRemarks: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub expirationDate: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub bilibiliLink: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub data: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub user: String,
    #[serde(default, alias = "Code", deserialize_with = "number_or_default")]
    pub code: i32,
    #[serde(default, alias = "Success", deserialize_with = "bool_field")]
    pub success: bool,
    #[serde(default, alias = "Message", deserialize_with = "string_or_default")]
    pub message: String,
}

/// 解密后的软件信息。字段名保持和原 C# API 一致，方便迁移调用。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(non_snake_case)]
pub struct Mysoft {
    pub author: String,
    pub softwareName: String,
    pub softwareMd5: String,
    pub softwareId: String,
    pub versionNumber: String,
    pub mandatoryUpdate: bool,
    pub miniVersion: String,
    pub numberOfVisits: i32,
    pub timeStamp: i64,
    pub isItEffective: bool,
    pub networkVerificationId: String,
    pub networkVerificationRemarks: String,
    pub numberOfDays: i32,
    pub numberOfHours: i32,
    pub numberOfMinutes: i32,
    pub expirationDate: i64,
    pub downloadLink: String,
    pub notice: String,
    pub versionInformation: String,
    pub bilibiliLink: String,
}

/// 用户登录接口返回的数据。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(non_snake_case)]
pub struct UserInfo {
    #[serde(
        default,
        alias = "customerId",
        alias = "customerID",
        deserialize_with = "string_or_default"
    )]
    pub CustomerId: String,
    #[serde(default, alias = "avatarUrl", deserialize_with = "string_or_default")]
    pub AvatarUrl: String,
    #[serde(
        default,
        alias = "nickname",
        alias = "nickName",
        alias = "NickName",
        deserialize_with = "string_or_default"
    )]
    pub Nickname: String,
    #[serde(default, alias = "email", deserialize_with = "string_or_default")]
    pub Email: String,
    #[serde(default, alias = "balance", deserialize_with = "number_or_default")]
    pub Balance: i32,
    #[serde(default, alias = "license", deserialize_with = "string_or_default")]
    pub License: String,
    #[serde(default, alias = "timeCrypt", deserialize_with = "string_or_default")]
    pub TimeCrypt: String,
    #[serde(
        default,
        alias = "timestamp",
        alias = "timeStamp",
        alias = "TimeStamp",
        deserialize_with = "string_or_default"
    )]
    pub Timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(non_snake_case)]
pub struct JsonUser {
    #[serde(default, alias = "code", deserialize_with = "number_or_default")]
    pub Code: i32,
    #[serde(default, alias = "success", deserialize_with = "bool_field")]
    pub Success: bool,
    #[serde(default, alias = "message", deserialize_with = "string_or_default")]
    pub Message: String,
    #[serde(default, alias = "data", deserialize_with = "null_as_default")]
    pub Data: UserInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(non_snake_case)]
pub struct CloudVariable {
    #[serde(default, deserialize_with = "string_or_default")]
    pub key: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub value: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub status: String,
    #[serde(default, deserialize_with = "string_or_default")]
    pub softwareId: String,
}
