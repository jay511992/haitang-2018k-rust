use crate::{Config, Error, Result};
use reqwest::{Client, ClientBuilder, Method, Url};
use serde_json::Value;
use std::{net::IpAddr, time::Duration};
use tokio::{sync::Mutex, time::Instant};

pub(crate) fn client_builder() -> ClientBuilder {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(5))
        // 旧 API 也用 GET 写数据；不让 HTTP 层重发或向重定向地址传递凭据。
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::none())
}

pub(crate) fn endpoint(base: &str, path: &str, dev: bool, sensitive: bool) -> Result<Url> {
    let invalid = || Error::InvalidArgument("API 地址必须是有效的 HTTP(S) 基础地址".into());
    let mut url = Url::parse(base).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let is_local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if sensitive && url.scheme() != "https" && !is_local {
        return Err(Error::InvalidArgument(
            "登录、注册和卡密操作请配置可信的 HTTPS 地址或本机开发地址".into(),
        ));
    }
    // Url 会省略 :80 和 :443；开发者显式指定默认端口时也应保留。
    if dev && url.port().is_none() {
        let authority = base
            .split_once("://")
            .ok_or_else(invalid)?
            .1
            .split('/')
            .next()
            .unwrap_or_default();
        if !authority.ends_with(":80") && !authority.ends_with(":443") {
            url.set_port(Some(3000)).map_err(|_| invalid())?;
        }
    }
    url.set_path(&format!(
        "{}/{}",
        url.path().trim_end_matches('/'),
        path.trim_start_matches('/')
    ));
    Ok(url)
}

pub(crate) async fn response_text(response: reqwest::Response) -> Result<String> {
    let response = response.error_for_status()?;
    if !response.status().is_success() {
        return Err(Error::Api(format!(
            "未预期的 HTTP 状态: {}",
            response.status()
        )));
    }
    Ok(response.text().await?)
}

/// 使用实际请求的结果判断可用性，空闲时不发网络请求。
pub(crate) struct Transport {
    client: Client,
    failed_at: Mutex<Vec<Option<Instant>>>,
}

impl Transport {
    pub fn new(config: &Config) -> Self {
        Self {
            client: client_builder()
                .build()
                .expect("reqwest client initialization"),
            failed_at: Mutex::new(vec![None; config.api_urls.len()]),
        }
    }

    pub async fn send(
        &self,
        config: &Config,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<String> {
        let sensitive = matches!(
            path,
            "customerRegister" | "customerLogin" | "customerRecharge" | "activation"
        );
        let read_only = matches!(
            path,
            "obtainSoftware" | "getCloudVariables" | "getWhiteList" | "getBlackList"
        );
        let route = format!("v3/{path}");
        if let Some(base) = &config.development_api_url {
            let url = endpoint(base, &route, true, sensitive)?;
            return self.request(url, query, body.as_ref()).await;
        }
        let mut indices: Vec<_> = (0..config.api_urls.len()).collect();
        {
            let failures = self.failed_at.lock().await;
            indices.sort_by_key(|&i| {
                failures[i].is_some_and(|t| t.elapsed() < Duration::from_secs(30))
            });
        }
        let mut last_error = Error::InvalidArgument("没有配置可用的 API 地址".into());
        for i in indices {
            let url = endpoint(&config.api_urls[i], &route, false, sensitive)?;
            match self.request(url, query, body.as_ref()).await {
                Ok(text) => {
                    self.failed_at.lock().await[i] = None;
                    return Ok(text);
                }
                Err(Error::Http(e))
                    if e.is_connect()
                        || e.is_timeout()
                        || e.is_body()
                        || e.status().is_some_and(|status| status.is_server_error()) =>
                {
                    self.failed_at.lock().await[i] = Some(Instant::now());
                    log::warn!("2018K 节点 {} 暂时不可用，接口 {}", i + 1, path);
                    if !read_only {
                        return Err(Error::Http(e));
                    }
                    last_error = Error::Http(e);
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_error)
    }

    async fn request(
        &self,
        url: Url,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<String> {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let mut request = self.client.request(method, url);
        if !query.is_empty() {
            request = request.query(query);
        }
        if let Some(payload) = body {
            request = request.json(payload);
        }
        response_text(request.send().await?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_development_ports_and_paths() {
        for (base, expected) in [
            ("http://localhost", "http://localhost:3000/v3/test"),
            (
                "http://127.0.0.1:8080/mock/",
                "http://127.0.0.1:8080/mock/v3/test",
            ),
            ("http://[::1]:80", "http://[::1]/v3/test"),
        ] {
            assert_eq!(
                endpoint(base, "v3/test", true, true).unwrap().as_str(),
                expected
            );
        }
        assert!(endpoint("http://example.invalid", "v3/test", false, true).is_err());
    }
}
