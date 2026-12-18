use secrecy::{ExposeSecret, SecretString};

/// 每个客户端独立的连接配置。调用者负责选择可信的服务端地址。
pub struct Config {
    pub(crate) api_urls: Vec<String>,
    pub(crate) development_api_url: Option<String>,
    pub(crate) software_id: Option<SecretString>,
    pub(crate) developer_key: Option<SecretString>,
    pub(crate) machine_code: Option<String>,
    pub(crate) user: Option<(SecretString, SecretString)>,
}

impl Config {
    pub fn new() -> Self {
        Self {
            api_urls: vec![
                "http://api.2018k.cn".into(),
                "http://api.haitangyunchi.cn".into(),
                "http://api2.2018k.cn".into(),
                "http://api3.2018k.cn".into(),
                "http://api4.2018k.cn".into(),
            ],
            development_api_url: None,
            software_id: None,
            developer_key: None,
            machine_code: None,
            user: None,
        }
    }
    pub fn software_credentials(
        mut self,
        software_id: impl Into<String>,
        developer_key: impl Into<String>,
    ) -> Self {
        self.software_id = Some(SecretString::new(software_id.into().into_boxed_str()));
        self.developer_key = Some(SecretString::new(developer_key.into().into_boxed_str()));
        self
    }
    pub fn machine_code(mut self, machine_code: impl Into<String>) -> Self {
        self.machine_code = Some(machine_code.into());
        self
    }
    pub fn user_credentials(
        mut self,
        email: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        self.user = Some((email.into().into(), password.into().into()));
        self
    }
    /// 使用单个开发地址；未指定端口时使用 3000。
    pub fn development_api(mut self, base_url: impl Into<String>) -> Self {
        self.development_api_url = Some(base_url.into());
        self
    }
    /// 覆盖 C# 默认的 HTTP 地址。登录、注册和明文卡密请求需要 HTTPS 或本机地址。
    pub fn api_urls(mut self, urls: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.api_urls = urls.into_iter().map(Into::into).collect();
        self.development_api_url = None;
        self
    }
    pub fn is_development_mode(&self) -> bool {
        self.development_api_url.is_some()
    }
    pub fn software_id(&self) -> Option<&str> {
        self.software_id.as_ref().map(|v| v.expose_secret())
    }
    pub fn developer_key(&self) -> Option<&str> {
        self.developer_key.as_ref().map(|v| v.expose_secret())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new()
    }
}
