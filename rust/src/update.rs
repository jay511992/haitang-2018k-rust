use crate::{
    http::Transport,
    models::{rejection, success},
    CloudVariable, Config, Error, Json2018K, JsonUser, Mysoft, Result, Tools, UserInfo,
};
use chrono::Utc;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{json, Map, Value};
use std::time::Duration;
use tokio::{sync::Mutex, time::Instant};

const PERMANENT_TIMESTAMP: i64 = 7_258_089_599_000;
const CACHE_TTL: Duration = Duration::from_secs(300);

struct Cache<T> {
    value: T,
    created: Instant,
}

impl<T> Cache<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            created: Instant::now(),
        }
    }
    fn fresh(&self) -> bool {
        self.created.elapsed() < CACHE_TTL
    }
}

struct SoftwareState {
    machine_code: Option<String>,
    cached: Option<Cache<Mysoft>>,
}

impl SoftwareState {
    async fn machine_code(&mut self) -> Result<&str> {
        if self.machine_code.is_none() {
            // Windows 的 CIM 查询是同步操作，不占用 Tokio 工作线程。
            self.machine_code = Some(
                tokio::task::spawn_blocking(Tools::get_machine_code_ex)
                    .await
                    .map_err(|_| Error::Api("获取机器码失败".into()))?,
            );
        }
        self.machine_code
            .as_deref()
            .filter(|c| !c.trim().is_empty())
            .ok_or_else(|| Error::InvalidArgument("机器码不能为空".into()))
    }
}

#[derive(Default)]
struct UserState {
    credentials: Option<(SecretString, SecretString)>,
    cached: Option<Cache<UserInfo>>,
}

/// 软件信息、授权、云变量及用户接口。建议同一个软件复用一个实例。
/// 软件与用户各自串行刷新，避免并发请求重复登录或交叉使用不同机器的缓存。
pub struct Update {
    config: Config,
    http: Transport,
    software: Mutex<SoftwareState>,
    user: Mutex<UserState>,
}

impl Update {
    pub fn new(mut config: Config) -> Self {
        Self {
            software: Mutex::new(SoftwareState {
                machine_code: config.machine_code.clone(),
                cached: None,
            }),
            user: Mutex::new(UserState {
                credentials: config.user.take(),
                cached: None,
            }),
            http: Transport::new(&config),
            config,
        }
    }
    pub fn config(&self) -> &Config {
        &self.config
    }
    fn software_id(&self) -> Result<&str> {
        self.config
            .software_id()
            .filter(|x| !x.trim().is_empty())
            .ok_or(Error::NotInitialized)
    }
    fn developer_key(&self) -> Result<&str> {
        self.config
            .developer_key()
            .filter(|x| !x.trim().is_empty())
            .ok_or(Error::NotInitialized)
    }
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<String> {
        self.http.send(&self.config, path, query, None).await
    }
    async fn get_json(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        Ok(serde_json::from_str(&self.get(path, query).await?)?)
    }
    async fn post_json(&self, path: &str, body: Value) -> Result<Value> {
        let text = self.http.send(&self.config, path, &[], Some(body)).await?;
        Ok(serde_json::from_str(&text)?)
    }
    fn decrypted_data(&self, value: &Value) -> Result<String> {
        if success(value)? == Some(false) {
            return Err(rejection(value));
        }
        let data = value
            .get("data")
            .or_else(|| value.get("Data"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Api("响应缺少加密数据 data".into()))?;
        Tools::server_decrypt(data, self.developer_key()?)
    }
    /// 只读缓存，不会发起请求；可用 is_cache_valid 检查是否过期。
    pub async fn get_cached_software_info(&self) -> Option<Mysoft> {
        self.software
            .lock()
            .await
            .cached
            .as_ref()
            .map(|c| c.value.clone())
    }
    pub async fn is_cache_valid(&self) -> bool {
        self.software
            .lock()
            .await
            .cached
            .as_ref()
            .is_some_and(Cache::fresh)
    }
    pub async fn clear_static_cache(&self) {
        self.software.lock().await.cached = None;
    }
    pub async fn get_cached_user_info(&self) -> Option<UserInfo> {
        self.user
            .lock()
            .await
            .cached
            .as_ref()
            .map(|c| c.value.clone())
    }
    pub async fn is_user_cache_valid(&self) -> bool {
        self.user
            .lock()
            .await
            .cached
            .as_ref()
            .is_some_and(Cache::fresh)
    }
    /// 清除缓存但保留登录信息，下一次读取会重新请求服务器。
    pub async fn clear_user_cache(&self) {
        self.user.lock().await.cached = None;
    }
    /// 同时清除缓存和当前用户凭据。
    pub async fn logout(&self) {
        *self.user.lock().await = UserState::default();
    }

    /// 获取软件配置。返回的布尔值表示成功读取配置；授权状态见 Mysoft::isItEffective。
    /// 传入机器码会更新此客户端后续请求使用的机器码。
    pub async fn initialization(
        &self,
        machine_code: Option<&str>,
    ) -> Result<(bool, Option<Mysoft>)> {
        let id = self.software_id()?;
        self.developer_key()?;
        let mut state = self.software.lock().await;
        if let Some(code) = machine_code {
            if state.machine_code.as_deref() != Some(code) {
                state.machine_code = Some(code.to_owned());
                state.cached = None;
            }
        }
        if let Some(c) = state.cached.as_ref().filter(|c| c.fresh()) {
            return Ok((true, Some(c.value.clone())));
        }
        state.cached = None;
        let code = state.machine_code().await?;
        let envelope = self
            .get_json(
                "obtainSoftware",
                &[("softwareId", id), ("machineCode", code), ("isAPI", "y")],
            )
            .await?;
        if success(&envelope)? == Some(false) {
            return Ok((false, None));
        }
        let data: Value = serde_json::from_str(&self.decrypted_data(&envelope)?)?;
        if success(&data)? == Some(false) {
            return Ok((false, None));
        }
        let raw: Json2018K = serde_json::from_value(data)?;
        if raw.softwareId.is_empty()
            && raw.softwareName.is_empty()
            && raw.versionNumber.is_empty()
            && raw.user.is_empty()
            && raw.author.is_empty()
            && raw.isItEffective.is_empty()
        {
            return Err(Error::Api("解密后的响应缺少软件信息".into()));
        }
        let info = to_mysoft(raw);
        state.cached = Some(Cache::new(info.clone()));
        Ok((true, Some(info)))
    }
    pub async fn get_soft_check(&self) -> Result<bool> {
        Ok(self.initialization(None).await?.0)
    }
    pub async fn get_soft_all(&self) -> Result<Mysoft> {
        self.initialization(None)
            .await?
            .1
            .ok_or_else(|| Error::Api("获取软件配置失败".into()))
    }
    pub async fn get_software_id(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.softwareId)
    }
    pub async fn get_version_number(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.versionNumber)
    }
    pub async fn get_software_name(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.softwareName)
    }
    pub async fn get_version_information(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.versionInformation)
    }
    pub async fn get_notice(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.notice)
    }
    pub async fn get_download_link(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.downloadLink)
    }
    pub async fn get_number_of_visits(&self) -> Result<i32> {
        Ok(self.get_soft_all().await?.numberOfVisits)
    }
    pub async fn get_mini_version(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.miniVersion)
    }
    pub async fn get_is_it_effective(&self) -> Result<bool> {
        Ok(self.get_soft_all().await?.isItEffective)
    }
    pub async fn get_expiration_date(&self) -> Result<i64> {
        Ok(self.get_soft_all().await?.expirationDate)
    }
    pub async fn get_remarks(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.networkVerificationRemarks)
    }
    pub async fn get_number_of_days(&self) -> Result<i32> {
        let i = self.get_soft_all().await?;
        Ok(if i.numberOfDays > 0 {
            i.numberOfDays
        } else if i.numberOfHours > 0 {
            i.numberOfHours
        } else {
            i.numberOfMinutes.max(0)
        })
    }
    pub async fn get_network_verification_id(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.networkVerificationId)
    }
    pub async fn get_timestamp(&self) -> Result<i64> {
        Ok(self.get_soft_all().await?.timeStamp)
    }
    pub async fn get_mandatory_update(&self) -> Result<bool> {
        Ok(self.get_soft_all().await?.mandatoryUpdate)
    }
    pub async fn get_software_md5(&self) -> Result<String> {
        Ok(self.get_soft_all().await?.softwareMd5)
    }
    pub async fn get_remaining_usage_time(&self) -> Result<i64> {
        let i = self.get_soft_all().await?;
        if !i.isItEffective {
            return Ok(1);
        }
        if i.expirationDate == PERMANENT_TIMESTAMP {
            return Ok(-1);
        }
        if i.expirationDate > 0 {
            return Ok((i.expirationDate - Utc::now().timestamp_millis()).max(0));
        }
        Ok(1)
    }

    pub async fn cloud_data(&self) -> Result<Vec<CloudVariable>> {
        self.get_soft_all().await?;
        let response = self
            .get_json(
                "getCloudVariables",
                &[("softwareId", self.software_id()?), ("isAPI", "y")],
            )
            .await?;
        Ok(serde_json::from_str(&self.decrypted_data(&response)?)?)
    }
    pub async fn get_cloud_variables(&self, name: &str) -> Result<String> {
        self.cloud_data()
            .await?
            .into_iter()
            .find(|x| x.key == name)
            .map(|x| x.value)
            .ok_or_else(|| Error::Api("未找到指定的云变量".into()))
    }
    pub async fn get_cloud_var_array(&self) -> Result<String> {
        let mut map = Map::new();
        for row in self.cloud_data().await? {
            map.insert(row.key, Value::String(row.value));
        }
        Ok(serde_json::to_string(&map)?)
    }
    pub async fn update_cloud_variables(&self, key: &str, value: &str) -> Result<(bool, String)> {
        let data = json!({"key":key,"value":value});
        let cipher = Tools::server_encrypt(&data, self.developer_key()?)?;
        let response = self
            .get_json(
                "updateCloudVariables",
                &[
                    ("info", &cipher),
                    ("softwareId", self.software_id()?),
                    ("isAPI", "y"),
                ],
            )
            .await?;
        let ok = required_success(&response)?;
        Ok((
            ok,
            if ok {
                data.to_string()
            } else {
                "失败".into()
            },
        ))
    }
    pub async fn activation_key(&self, auth_id: &str) -> Result<(bool, String)> {
        let id = self.software_id()?;
        let mut state = self.software.lock().await;
        let code = state.machine_code().await?;
        let response = self
            .get_json(
                "activation",
                &[
                    ("authId", auth_id),
                    ("softwareId", id),
                    ("machineCode", code),
                    ("isAPI", "y"),
                ],
            )
            .await?;
        let ok = required_success(&response)?;
        if ok {
            state.cached = None;
        }
        Ok((
            ok,
            if ok {
                "授权成功"
            } else {
                "授权失败,请检查授权码是否正确或已被使用"
            }
            .into(),
        ))
    }
    pub async fn message_send(&self, message: &str) -> Result<String> {
        let result = self
            .get(
                "messageSend",
                &[
                    ("softwareId", self.software_id()?),
                    ("message", message),
                    ("isAPI", "y"),
                ],
            )
            .await?;
        Ok(format_response(result))
    }
    pub async fn create_network_authentication(
        &self,
        day: Option<i32>,
        hour: Option<i32>,
        minute: Option<i32>,
        remark: Option<&str>,
        bind_count: Option<&str>,
    ) -> Result<String> {
        let data = json!({
            "day": day, "hour": hour, "minute": minute, "remark": remark,
            "times": Utc::now().timestamp_millis()
        });
        let cipher = Tools::server_encrypt(&data, self.developer_key()?)?;
        let mut query = vec![
            ("info", cipher.as_str()),
            ("softwareId", self.software_id()?),
            ("isAPI", "y"),
        ];
        if let Some(count) = bind_count.filter(|v| !v.is_empty()) {
            query.push(("bindCount", count));
        }
        Ok(format_response(
            self.get("createNetworkAuthentication", &query).await?,
        ))
    }
    pub async fn replace_bind(&self, auth_id: &str, code: Option<&str>) -> Result<(bool, String)> {
        let cipher = Tools::server_encrypt(
            &json!({"authId":auth_id,"machineCode":code}),
            self.developer_key()?,
        )?;
        let response = self
            .get_json(
                "replaceBind",
                &[
                    ("softwareId", self.software_id()?),
                    ("info", &cipher),
                    ("isAPI", "y"),
                ],
            )
            .await?;
        let ok = required_success(&response)?;
        if ok {
            self.clear_static_cache().await;
        }
        Ok((
            ok,
            if ok {
                "解|换绑成功"
            } else {
                "解|换绑失败,请检查卡密ID是否正确"
            }
            .into(),
        ))
    }
    pub async fn get_network_code(&self) -> Result<String> {
        self.get_soft_all().await?;
        let response = self
            .post_json("captcha", json!({"softwareId":self.software_id()?}))
            .await?;
        self.decrypted_data(&response)
    }
    pub async fn get_white_list(&self, input: &str) -> Result<(bool, String)> {
        self.check_list("getWhiteList", input, "白名单").await
    }
    pub async fn get_black_list(&self, input: &str) -> Result<(bool, String)> {
        self.check_list("getBlackList", input, "黑名单").await
    }
    async fn check_list(&self, path: &str, input: &str, name: &str) -> Result<(bool, String)> {
        self.get_soft_all().await?;
        let response = self
            .get_json(
                path,
                &[
                    ("softwareId", self.software_id()?),
                    ("check", input),
                    ("isAPI", "y"),
                ],
            )
            .await?;
        let decoded = self.decrypted_data(&response)?;
        let yes =
            Tools::to_boolean(&decoded).ok_or_else(|| Error::Api("无法识别名单查询结果".into()))?;
        let prefix = if yes { "已在" } else { "未在" };
        Ok((yes, format!("{prefix}{name}中找到  {input}")))
    }
    pub async fn customer_register(
        &self,
        email: &str,
        password: &str,
        nickname: Option<&str>,
        avatar_url: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<bool> {
        let request = json!({
            "softwareId": self.software_id()?, "email": email, "password": password,
            "avatarUrl": avatar_url, "nickName": nickname, "captcha": captcha
        });
        required_success(&self.post_json("customerRegister", request).await?)
    }
    pub async fn initialization_user(&self, email: &str, password: &str) -> Result<UserInfo> {
        let mut state = self.user.lock().await;
        *state = UserState::default();
        let info = self.login(email, password).await?;
        state.credentials = Some((email.into(), password.into()));
        state.cached = Some(Cache::new(info.clone()));
        Ok(info)
    }
    async fn login(&self, email: &str, password: &str) -> Result<UserInfo> {
        let request = json!({
            "softwareId":self.software_id()?, "email":email, "password":password,
            "timeStamp": Utc::now().timestamp_millis()
        });
        let value = self.post_json("customerLogin", request).await?;
        if success(&value)? == Some(false) {
            return Err(rejection(&value));
        }
        let response: JsonUser = serde_json::from_value(value)?;
        if response.Data.Email.trim().is_empty() {
            return Err(Error::Api("登录结果缺少用户信息".into()));
        }
        Ok(response.Data)
    }
    async fn current_user(&self, state: &mut UserState) -> Result<UserInfo> {
        if let Some(c) = state.cached.as_ref().filter(|c| c.fresh()) {
            return Ok(c.value.clone());
        }
        state.cached = None;
        let (email, password) = state.credentials.as_ref().ok_or(Error::NoUser)?;
        let user = self
            .login(email.expose_secret(), password.expose_secret())
            .await?;
        state.cached = Some(Cache::new(user.clone()));
        Ok(user)
    }
    pub async fn get_user_info(&self) -> Result<UserInfo> {
        let mut state = self.user.lock().await;
        self.current_user(&mut state).await
    }
    pub async fn get_user_id(&self) -> Result<String> {
        Ok(self.get_user_info().await?.CustomerId)
    }
    pub async fn get_user_avatar(&self) -> Result<String> {
        Ok(self.get_user_info().await?.AvatarUrl)
    }
    pub async fn get_user_nickname(&self) -> Result<String> {
        Ok(self.get_user_info().await?.Nickname)
    }
    pub async fn get_user_email(&self) -> Result<String> {
        Ok(self.get_user_info().await?.Email)
    }
    pub async fn get_user_balance(&self) -> Result<i32> {
        Ok(self.get_user_info().await?.Balance)
    }
    pub async fn get_user_license(&self) -> Result<bool> {
        Ok(Tools::to_boolean(&self.get_user_info().await?.License) == Some(true))
    }
    pub async fn get_user_time_crypt(&self) -> Result<String> {
        Ok(self.get_user_info().await?.TimeCrypt)
    }

    pub async fn recharge(&self, auth_id: &str) -> Result<String> {
        let mut state = self.user.lock().await;
        let id = self.current_user(&mut state).await?.CustomerId;
        if id.trim().is_empty() {
            return Err(Error::Api("用户信息缺少 customerId".into()));
        }
        let request = json!({"customerId":id,"authId":auth_id});
        // 充值结果按原协议原样返回；请求发出后余额可能已经改变。
        state.cached = None;
        self.http
            .send(&self.config, "customerRecharge", &[], Some(request))
            .await
    }
}

fn required_success(value: &Value) -> Result<bool> {
    success(value)?.ok_or_else(|| Error::Api("响应缺少 success 字段".into()))
}

fn format_response(text: String) -> String {
    serde_json::from_str::<Value>(&text)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or(text)
}

fn to_mysoft(raw: Json2018K) -> Mysoft {
    let effective = Tools::to_boolean(&raw.isItEffective) == Some(true);
    let days = raw.numberOfDays.parse::<i32>().unwrap_or(0);
    let hours = raw.numberOfHours.parse::<i32>().unwrap_or(0);
    let minutes = raw.numberOfMinutes.parse::<i32>().unwrap_or(0);
    Mysoft {
        author: if raw.user.is_empty() {
            raw.author
        } else {
            raw.user
        },
        softwareName: raw.softwareName,
        softwareMd5: raw.softwareMd5,
        softwareId: raw.softwareId,
        versionNumber: raw.versionNumber,
        mandatoryUpdate: Tools::to_boolean(&raw.mandatoryUpdate) == Some(true),
        miniVersion: raw.miniVersion,
        numberOfVisits: raw.numberOfVisits.parse().unwrap_or(0),
        timeStamp: raw.timeStamp.parse().unwrap_or(0),
        isItEffective: effective,
        networkVerificationId: raw.networkVerificationId,
        networkVerificationRemarks: raw.networkVerificationRemarks,
        numberOfDays: if effective
            && raw.numberOfDays.is_empty()
            && raw.numberOfHours.is_empty()
            && raw.numberOfMinutes.is_empty()
        {
            99999
        } else {
            days
        },
        numberOfHours: hours,
        numberOfMinutes: minutes,
        expirationDate: if effective && raw.expirationDate.is_empty() {
            PERMANENT_TIMESTAMP
        } else {
            raw.expirationDate.parse().unwrap_or(0)
        },
        downloadLink: raw.downloadLink,
        notice: raw.notice,
        versionInformation: raw.versionInformation,
        bilibiliLink: if raw.bilibiliLink.is_empty() {
            "https://space.bilibili.com/3493128132626725".into()
        } else {
            raw.bilibiliLink
        },
    }
}
