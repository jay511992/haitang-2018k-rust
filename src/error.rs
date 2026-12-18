use thiserror::Error;

/// Errors returned by the Rust port of the 2018K client.
#[derive(Debug, Error)]
pub enum Error {
    #[error("HTTP 请求失败: {0}")]
    Http(#[source] reqwest::Error),
    #[error("JSON 处理失败: {0}")]
    Json(#[from] serde_json::Error),
    #[error("文件操作失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("加密处理失败: {0}")]
    Crypto(String),
    #[error("API 返回错误: {0}")]
    Api(String),
    #[error("尚未完成初始化，请先设置软件 ID 和开发者密钥")]
    NotInitialized,
    #[error("尚未登录用户，请先调用 initialization_user() 或配置 user_credentials")]
    NoUser,
    #[error("未登录管理后台，请先调用 login()")]
    NotAuthenticated,
    #[error("操作已取消")]
    Cancelled,
    #[error("参数无效: {0}")]
    InvalidArgument(String),
    #[error("该接口尚未实现: {0}")]
    NotImplemented(String),
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        // 旧版接口在查询参数中携带机器码、卡密等信息。
        Self::Http(error.without_url())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
