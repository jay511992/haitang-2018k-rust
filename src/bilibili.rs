use crate::{
    http::client_builder,
    models::{null_as_default, number_or_default, string_or_default},
    Error, Result,
};
use chrono::{DateTime, Local};
use md5::{Digest, Md5};
use reqwest::{
    header::{HeaderMap, HeaderValue, COOKIE, SET_COOKIE, USER_AGENT},
    Client,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(any(windows, not(target_os = "linux")))]
use std::process::Command;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::sleep;
use zeroize::Zeroizing;

const USER_AGENT_DEFAULT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Mihoyo_Tools/2.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub app_name: String,
    pub app_version: String,
    pub user_agent: String,
}
impl Default for DeviceInfo {
    fn default() -> Self {
        let host = hostname::get()
            .ok()
            .and_then(|v| v.into_string().ok())
            .unwrap_or_else(|| "PC".into());
        let id = format!("{:x}", Md5::digest(format!("{}-{host}", mac_address())));
        let name = if cfg!(windows) {
            "Windows_PC".into()
        } else {
            host
        };
        Self {
            device_id: id,
            device_name: name,
            platform: "windows".into(),
            app_name: "GenshinConvert".into(),
            app_version: "1.0.0".into(),
            user_agent: USER_AGENT_DEFAULT.into(),
        }
    }
}
impl DeviceInfo {
    pub fn full_user_agent(&self) -> String {
        format!(
            "{} {}/{} (Device: {})",
            self.user_agent, self.app_name, self.app_version, self.device_name
        )
    }
    pub fn summary(&self) -> String {
        format!(
            "设备:{} 应用:{} {}",
            self.device_name, self.app_name, self.app_version
        )
    }
}
fn mac_address() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let output = Command::new("powershell.exe").creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-NetAdapter | Where-Object Status -eq 'Up' | Select-Object -First 1 -ExpandProperty MacAddress)"])
            .output();
        if let Ok(output) = output {
            let address = String::from_utf8_lossy(&output.stdout)
                .trim()
                .replace([':', '-'], "");
            if !address.is_empty() {
                return address.to_uppercase();
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = fs::read_dir("/sys/class/net") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "lo" {
                    continue;
                }
                let state = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
                let address = fs::read_to_string(entry.path().join("address")).unwrap_or_default();
                if state.trim() == "up" && !address.trim().is_empty() {
                    return address.trim().replace(':', "").to_uppercase();
                }
            }
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let output = Command::new("ifconfig").output();
        if let Ok(output) = output {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if let Some((_, value)) = line.trim().split_once("ether ") {
                    return value
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .replace(':', "")
                        .to_uppercase();
                }
            }
        }
    }
    "UnknownMAC".into()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieData {
    pub sess_data: String,
    pub bili_jct: String,
    #[serde(
        rename = "dedeUserID",
        alias = "dedeUserId",
        deserialize_with = "string_or_default"
    )]
    pub dede_user_id: String,
    pub refresh_token: String,
    pub last_update: DateTime<Local>,
    pub expire_time: DateTime<Local>,
    pub device_info: DeviceInfo,
}
impl CookieData {
    fn new(result: &LoginResult, device: DeviceInfo) -> Self {
        let now = Local::now();
        Self {
            sess_data: result.sess_data.clone(),
            bili_jct: result.bili_jct.clone(),
            dede_user_id: result.dede_user_id.clone(),
            refresh_token: result.refresh_token.clone(),
            last_update: now,
            expire_time: now
                .checked_add_months(chrono::Months::new(1))
                .unwrap_or_else(|| now + chrono::Duration::days(30)),
            device_info: device,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResult {
    pub success: bool,
    pub message: String,
    pub sess_data: String,
    pub bili_jct: String,
    #[serde(
        rename = "dedeUserID",
        alias = "dedeUserId",
        deserialize_with = "string_or_default"
    )]
    pub dede_user_id: String,
    pub refresh_token: String,
    pub login_time: DateTime<Local>,
    pub device_info: DeviceInfo,
    pub user_info: Value,
}
impl Default for LoginResult {
    fn default() -> Self {
        Self::new(DeviceInfo::default())
    }
}
impl LoginResult {
    fn new(device_info: DeviceInfo) -> Self {
        Self {
            success: false,
            message: String::new(),
            sess_data: String::new(),
            bili_jct: String::new(),
            dede_user_id: String::new(),
            refresh_token: String::new(),
            login_time: Local::now(),
            device_info,
            user_info: json!({}),
        }
    }
}

fn device_client(device: &DeviceInfo) -> Result<Client> {
    let mut h = HeaderMap::new();
    h.insert(
        USER_AGENT,
        HeaderValue::from_str(&device.full_user_agent())
            .map_err(|e| Error::InvalidArgument(e.to_string()))?,
    );
    for (name, value) in [
        ("X-Device-Id", device.device_id.as_str()),
        ("X-Device-Name", device.device_name.as_str()),
        ("X-App-Name", device.app_name.as_str()),
        ("X-App-Version", device.app_version.as_str()),
    ] {
        h.insert(
            name,
            HeaderValue::from_str(value).map_err(|e| Error::InvalidArgument(e.to_string()))?,
        );
    }
    Ok(client_builder().default_headers(h).build()?)
}

/// B 站扫码登录。只有显式调用 save_cookies 才会将登录信息写入文件。
pub struct BilibiliCookieService {
    client: Client,
    cookie_file: PathBuf,
    device: DeviceInfo,
    cancel: AtomicBool,
}
impl BilibiliCookieService {
    pub fn new(cookie_file: impl Into<PathBuf>, device: Option<DeviceInfo>) -> Result<Self> {
        let device = device.unwrap_or_default();
        let client = device_client(&device)?;
        Ok(Self {
            client,
            cookie_file: cookie_file.into(),
            device,
            cancel: AtomicBool::new(false),
        })
    }
    pub async fn generate_qr_code(&self) -> Result<(String, String)> {
        let response = self
            .client
            .get("https://passport.bilibili.com/x/passport-login/web/qrcode/generate")
            .query(&[("device_name", &self.device.device_name)])
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        let data = &response["data"];
        let url = data["url"].as_str().unwrap_or_default();
        let key = data["qrcode_key"].as_str().unwrap_or_default();
        if url.is_empty() || key.is_empty() {
            return Err(Error::Api("获取二维码信息失败".into()));
        }
        Ok((key.into(), url.into()))
    }
    pub async fn start_polling_login_status<F>(
        &self,
        qrcode_key: &str,
        mut progress: F,
    ) -> Result<LoginResult>
    where
        F: FnMut(&str),
    {
        self.cancel.store(false, Ordering::Relaxed);
        let mut result = LoginResult::new(self.device.clone());
        for _ in 0..60 {
            if self.cancel.load(Ordering::Relaxed) {
                result.message = "登录已取消".into();
                return Ok(result);
            }
            let response = self
                .client
                .get("https://passport.bilibili.com/x/passport-login/web/qrcode/poll")
                .query(&[
                    ("qrcode_key", qrcode_key),
                    ("device_name", &self.device.device_name),
                ])
                .send()
                .await;
            if let Ok(response) = response {
                let cookies: Vec<String> = response
                    .headers()
                    .get_all(SET_COOKIE)
                    .iter()
                    .filter_map(|h| h.to_str().ok().map(str::to_owned))
                    .collect();
                let body = response.text().await?;
                let parsed: Value = serde_json::from_str(&body)?;
                let data = &parsed["data"];
                let code = data["code"].as_i64().unwrap_or(-1);
                let message = data["message"].as_str().unwrap_or_default();
                match code {
                    0 => {
                        result.success = true;
                        result.message = "登录成功！".into();
                        extract_cookies(&cookies, &mut result);
                        result.refresh_token =
                            data["refresh_token"].as_str().unwrap_or_default().into();
                        result.login_time = Local::now();
                        progress("登录成功！");
                        return Ok(result);
                    }
                    86038 => {
                        result.message = "二维码已过期，请重新生成".into();
                        progress("二维码已过期");
                        return Ok(result);
                    }
                    86090 => progress("二维码已扫描，请在手机上确认"),
                    86101 => progress("等待扫码..."),
                    _ => progress(&format!("状态: {message}")),
                }
            }
            sleep(Duration::from_secs(3)).await;
        }
        if result.message.is_empty() {
            result.message = "登录超时".into();
        }
        Ok(result)
    }
    pub fn stop_polling(&self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
    pub fn save_cookies(&self, login: &LoginResult) -> Result<()> {
        if !login.success || login.sess_data.is_empty() {
            return Err(Error::InvalidArgument("没有可保存的登录信息".into()));
        }
        let data = CookieData::new(login, self.device.clone());
        let bytes = Zeroizing::new(serde_json::to_vec_pretty(&data)?);
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&self.cookie_file)?.write_all(&bytes)?;
        Ok(())
    }
    pub fn load_cookies(&self) -> Result<Option<CookieData>> {
        if !self.cookie_file.exists() {
            return Ok(None);
        }
        let bytes = Zeroizing::new(fs::read(&self.cookie_file)?);
        Ok(Some(serde_json::from_slice(&bytes)?))
    }
    pub async fn validate_cookies(&self, cookies: &CookieData) -> bool {
        if cookies.sess_data.is_empty() || cookies.expire_time < Local::now() {
            return false;
        }
        let mut h = HeaderMap::new();
        let cookie = format!(
            "SESSDATA={}; bili_jct={}",
            cookies.sess_data, cookies.bili_jct
        );
        let Ok(mut v) = HeaderValue::from_str(&cookie) else {
            return false;
        };
        v.set_sensitive(true);
        h.insert(COOKIE, v);
        let Ok(response) = self
            .client
            .get("https://api.bilibili.com/x/space/myinfo")
            .headers(h)
            .send()
            .await
        else {
            return false;
        };
        response.status().is_success()
            && response
                .json::<Value>()
                .await
                .is_ok_and(|v| v["code"] == 0 && v["data"].is_object())
    }
    pub fn clear_cookies(&self) -> Result<()> {
        if self.cookie_file.exists() {
            fs::remove_file(&self.cookie_file)?;
        }
        Ok(())
    }
}
fn extract_cookies(headers: &[String], result: &mut LoginResult) {
    for header in headers {
        let pair = header.split(';').next().unwrap_or_default();
        if let Some((name, value)) = pair.split_once('=') {
            match name.trim() {
                "SESSDATA" => result.sess_data = value.trim().into(),
                "bili_jct" => result.bili_jct = value.trim().into(),
                "DedeUserID" => result.dede_user_id = value.trim().into(),
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BilibiliUserInfo {
    #[serde(default, deserialize_with = "number_or_default")]
    pub mid: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub sex: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub face: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub sign: String,
    #[serde(default, deserialize_with = "number_or_default")]
    pub level: i32,
    #[serde(default, deserialize_with = "number_or_default")]
    pub following: i64,
    #[serde(default, deserialize_with = "number_or_default")]
    pub follower: i64,
    #[serde(default, deserialize_with = "birthday_value")]
    pub birthday: String,
    #[serde(default, deserialize_with = "number_or_default")]
    pub coins: f64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub vip: VipInfo,
}
fn birthday_value<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Value::deserialize(deserializer)?;
    Ok(match v {
        Value::Null => "未设置".into(),
        Value::String(s) => s,
        Value::Number(n) if n.as_i64() == Some(0) => "未设置".into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VipInfo {
    #[serde(default, rename = "type", deserialize_with = "number_or_default")]
    pub kind: i32,
    #[serde(default, deserialize_with = "number_or_default")]
    pub status: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub label: VipLabel,
}
impl VipInfo {
    pub fn is_vip(&self) -> bool {
        self.status == 1
    }
    pub fn vip_type(&self) -> &'static str {
        match self.kind {
            2 => "年度大会员",
            1 => "月度大会员",
            _ => "非大会员",
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VipLabel {
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UserStat {
    #[serde(default, deserialize_with = "number_or_default")]
    pub following: i64,
    #[serde(default, deserialize_with = "number_or_default")]
    pub whisper: i64,
    #[serde(default, deserialize_with = "number_or_default")]
    pub black: i64,
    #[serde(default, deserialize_with = "number_or_default")]
    pub follower: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStat {
    #[serde(default, deserialize_with = "number_or_default")]
    pub view: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArticleStat {
    #[serde(default, deserialize_with = "number_or_default")]
    pub view: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpStat {
    #[serde(default, deserialize_with = "null_as_default")]
    pub archive: ArchiveStat,
    #[serde(default, deserialize_with = "null_as_default")]
    pub article: ArticleStat,
    #[serde(default, deserialize_with = "number_or_default")]
    pub likes: i64,
}

/// B 站用户信息、关注数及投稿统计。
pub struct BilibiliUserService {
    client: Client,
    cookie: Option<String>,
}
impl BilibiliUserService {
    pub fn new(device: Option<DeviceInfo>) -> Result<Self> {
        Ok(Self {
            client: device_client(&device.unwrap_or_default())?,
            cookie: None,
        })
    }
    pub fn set_user_cookies(&mut self, sess_data: &str, bili_jct: &str) {
        self.cookie = Some(format!("SESSDATA={sess_data}; bili_jct={bili_jct}"));
    }
    async fn data(&self, url: String) -> Result<Value> {
        let mut request = self.client.get(url);
        if let Some(cookie) = &self.cookie {
            request = request.header(COOKIE, cookie);
        }
        let v: Value = request.send().await?.error_for_status()?.json().await?;
        if v["code"].as_i64().unwrap_or(-1) != 0 {
            return Err(Error::Api(format!(
                "{} (code {})",
                v["message"].as_str().unwrap_or("未知错误"),
                v["code"]
            )));
        }
        v.get("data")
            .filter(|d| !d.is_null())
            .cloned()
            .ok_or_else(|| Error::Api("API返回数据为空".into()))
    }
    pub async fn get_current_user_info(&self) -> Result<BilibiliUserInfo> {
        Ok(serde_json::from_value(
            self.data("https://api.bilibili.com/x/space/myinfo".into())
                .await?,
        )?)
    }
    pub async fn get_user_info_by_uid(&self, uid: i64) -> Result<BilibiliUserInfo> {
        Ok(serde_json::from_value(
            self.data(format!(
                "https://api.bilibili.com/x/space/wbi/acc/info?mid={uid}"
            ))
            .await?,
        )?)
    }
    pub async fn get_user_relation_stat(&self, uid: i64) -> Result<UserStat> {
        Ok(serde_json::from_value(
            self.data(format!(
                "https://api.bilibili.com/x/relation/stat?vmid={uid}"
            ))
            .await?,
        )?)
    }
    pub async fn get_up_stat(&self, uid: i64) -> Result<UpStat> {
        Ok(serde_json::from_value(
            self.data(format!("https://api.bilibili.com/x/space/upstat?mid={uid}"))
                .await?,
        )?)
    }
    pub async fn get_complete_user_info(&self, uid: i64) -> Result<Value> {
        let user = if uid == 0 {
            self.get_current_user_info().await?
        } else {
            self.get_user_info_by_uid(uid).await?
        };
        let id = user.mid;
        let mut result = json!({"基础信息":user});
        match self.get_user_relation_stat(id).await {
            Ok(v) => result["关系统计"] = json!(v),
            Err(e) => result["关系统计错误"] = json!(e.to_string()),
        }
        match self.get_up_stat(id).await {
            Ok(v) => result["UP主统计"] = json!(v),
            Err(e) => result["UP主统计错误"] = json!(e.to_string()),
        }
        Ok(result)
    }
    pub async fn get_simple_user_info(&self) -> Result<Value> {
        let u = self.get_current_user_info().await?;
        Ok(
            json!({"UID":u.mid,"昵称":u.name,"等级":u.level,"签名":u.sign,"VIP状态":if u.vip.is_vip(){u.vip.vip_type()}else{"非大会员"},"生日":u.birthday}),
        )
    }
    pub async fn get_raw_user_info(&self) -> Result<String> {
        let mut request = self.client.get("https://api.bilibili.com/x/space/myinfo");
        if let Some(cookie) = &self.cookie {
            request = request.header(COOKIE, cookie);
        }
        Ok(request.send().await?.error_for_status()?.text().await?)
    }
}
