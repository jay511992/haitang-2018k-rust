use crate::{
    http::{client_builder, endpoint, response_text},
    models::{bool_value, rejection, success},
    Error, Result,
};
use reqwest::{header::HeaderValue, Client};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::RwLock;

/// 管理后台接口，登录状态只保留在当前实例。
pub struct AdminSdk {
    client: Client,
    base_url: String,
    token: RwLock<Option<SecretString>>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[allow(non_snake_case)]
pub struct SoftwareInfo {
    pub SoftwareName: String,
    pub SoftwareVersion: String,
    pub VisitCount: String,
    pub UpdateContent: String,
    pub LowVersion: String,
    pub Md5: String,
    pub CreateTime: String,
    pub DownloadUrl: String,
    pub ForceUpdate: bool,
    pub Id: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[allow(non_snake_case)]
pub struct CardInfo {
    pub CardNumber: String,
    pub IsActivated: bool,
    pub MachineCode: String,
    pub Remarks: String,
    pub Duration: String,
    pub SoftwareId: String,
}
impl AdminSdk {
    pub fn new() -> Self {
        Self::with_base_url("https://admin.2018k.cn/api/adm/")
    }
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: client_builder()
                .build()
                .expect("reqwest client initialization"),
            base_url: base_url.into(),
            token: RwLock::new(None),
        }
    }
    pub async fn token(&self) -> String {
        self.token
            .read()
            .await
            .as_ref()
            .map(|v| v.expose_secret().to_owned())
            .unwrap_or_default()
    }
    pub async fn logout(&self) {
        *self.token.write().await = None;
    }
    async fn post(&self, path: &str, body: Value, auth: bool) -> Result<Value> {
        let url = endpoint(&self.base_url, path, false, true)?;
        let mut request = self.client.post(url).json(&body);
        if auth {
            let guard = self.token.read().await;
            let token = guard.as_ref().ok_or(Error::NotAuthenticated)?;
            let mut value = HeaderValue::from_str(token.expose_secret())
                .map_err(|_| Error::Api("管理员登录凭据格式无效".into()))?;
            value.set_sensitive(true);
            request = request.header("token", value);
        }
        let text = response_text(request.send().await?).await?;
        let value: Value = serde_json::from_str(&text)?;
        if auth && success(&value)? == Some(false) {
            return Err(rejection(&value));
        }
        Ok(value)
    }
    pub async fn login(&self, account: &str, password: &str) -> Result<(bool, String)> {
        let mut current = self.token.write().await;
        *current = None;
        let response = self
            .post(
                "login",
                json!({
                    "user":account,"password":password,"fingerId":"","email":"","agree":true
                }),
                false,
            )
            .await?;
        if success(&response)? == Some(false) {
            return Ok((false, String::new()));
        }
        let token = response
            .pointer("/data/token")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if token.trim().is_empty() {
            return Ok((false, String::new()));
        }
        *current = Some(token.into());
        Ok((true, token.to_owned()))
    }
    pub async fn get_software_ids(&self, max_count: i64) -> Result<Vec<String>> {
        let v = self
            .post("softwareList", page_body(max_count), true)
            .await?;
        Ok(list(&v)?
            .iter()
            .map(|row| str_at(row, "softwareId"))
            .collect())
    }
    pub async fn get_software_info_by_id(
        &self,
        software_id: &str,
        max_count: i64,
    ) -> Result<SoftwareInfo> {
        let v = self
            .post("softwareList", page_body(max_count), true)
            .await?;
        let row = list(&v)?
            .iter()
            .find(|row| str_at(row, "softwareId") == software_id)
            .ok_or_else(|| Error::Api("列表中未找到指定软件".into()))?;
        Ok(SoftwareInfo {
            SoftwareName: str_at(row, "name"),
            VisitCount: str_at(row, "visit"),
            UpdateContent: str_at(row, "remark"),
            SoftwareVersion: str_at(row, "version"),
            Md5: str_at(row, "md5"),
            CreateTime: str_at(row, "createTime"),
            LowVersion: str_at(row, "lowVersion"),
            ForceUpdate: bool_value(&row["force"]).unwrap_or(false),
            DownloadUrl: str_at(row, "url"),
            Id: str_at(row, "_id"),
        })
    }
    pub async fn get_card_list(
        &self,
        software_id: Option<&str>,
        max_count: i64,
    ) -> Result<Vec<CardInfo>> {
        let body = json!({
            "page": page(max_count), "softwareId": software_id.unwrap_or_default(),
            "privateKey": "", "status": "", "day": "", "authId": "", "macid": "", "remark": ""
        });
        let v = self.post("authList", body, true).await?;
        let mut cards = Vec::new();
        for row in list(&v)? {
            let id = str_at(row, "softwareId");
            if software_id.is_none_or(str::is_empty) || software_id == Some(id.as_str()) {
                cards.push(CardInfo {
                    CardNumber: str_at(row, "authId"),
                    Remarks: str_at(row, "remark"),
                    Duration: str_at(row, "day"),
                    IsActivated: bool_value(&row["status"]).unwrap_or(false),
                    MachineCode: str_at(row, "macid"),
                    SoftwareId: id,
                });
            }
        }
        Ok(cards)
    }
    pub async fn create_card(
        &self,
        software_id: &str,
        remarks: &str,
        duration: i32,
        count: i32,
    ) -> Result<(bool, Vec<String>)> {
        let body = json!({
            "softwareId": software_id, "day": duration, "createNumber": count,
            "remark": remarks, "bindCount": ""
        });
        let v = self.post("createAuth", body, true).await?;
        let cards = v
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| x.to_string())
            })
            .collect();
        Ok((success(&v)?.unwrap_or(v["message"] == "请求成功"), cards))
    }
    pub async fn create_software(&self, name: &str, version: &str) -> Result<bool> {
        let v = self
            .post(
                "createSoftware",
                json!({"Name":name,"Version":version}),
                true,
            )
            .await?;
        Ok(success(&v)?.unwrap_or(v["message"] == "请求成功"))
    }
    pub async fn edit_software_info(
        &self,
        _id: &str,
        _updated_info: &SoftwareInfo,
    ) -> Result<bool> {
        Err(Error::NotImplemented(
            "管理后台未提供软件编辑接口的实现参数".into(),
        ))
    }
}
impl Default for AdminSdk {
    fn default() -> Self {
        Self::new()
    }
}
fn page(limit: i64) -> Value {
    json!({"limit":limit,"count":0,"pageNum":1})
}
fn page_body(limit: i64) -> Value {
    json!({"page":page(limit),"softwareName":"","softwareId":""})
}
fn list(response: &Value) -> Result<&Vec<Value>> {
    response
        .pointer("/data/list")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Api("响应缺少 data.list 列表".into()))
}
fn str_at(value: &Value, key: &str) -> String {
    value
        .get(key)
        .map(|v| {
            if let Some(s) = v.as_str() {
                s.to_owned()
            } else if v.is_null() {
                String::new()
            } else {
                v.to_string()
            }
        })
        .unwrap_or_default()
}
