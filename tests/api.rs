//! 使用回环地址检查实际 HTTP 请求；不需要线上账号和卡密。
use haitang_2018k::{AdminSdk, Config, Error, Tools, Update};
use reqwest::Url;
use serde_json::{json, Value};
use std::{collections::HashMap, thread, time::Duration};
use tiny_http::{Response, Server};

const SOFTWARE: &str = "测试 + #&1";
fn key() -> String {
    "11".repeat(32)
}
fn config() -> Config {
    Config::new()
        .software_credentials(SOFTWARE, key())
        .machine_code("机器 A")
}
fn encrypted(data: Value) -> Value {
    json!({"success":true,"data":Tools::server_encrypt(&data, &key()).unwrap()})
}

struct Call {
    method: String,
    path: String,
    query: HashMap<String, String>,
    body: Value,
    token: Option<String>,
}
impl Call {
    fn decrypted_info(&self) -> Value {
        serde_json::from_str(&Tools::server_decrypt(&self.query["info"], &key()).unwrap()).unwrap()
    }
}

struct LocalApi {
    base: String,
    worker: thread::JoinHandle<Vec<Call>>,
}
impl LocalApi {
    fn new(replies: Vec<(u16, Value)>) -> Self {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let worker = thread::spawn(move || {
            let mut calls = Vec::new();
            for (status, reply) in replies {
                let mut request = server
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("缺少预期请求");
                let url = Url::parse(&format!("http://localhost{}", request.url())).unwrap();
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                calls.push(Call {
                    method: request.method().to_string(),
                    path: url.path().to_owned(),
                    query: url.query_pairs().into_owned().collect(),
                    body: if body.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_str(&body).unwrap()
                    },
                    token: request
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv("token"))
                        .map(|h| h.value.to_string()),
                });
                request
                    .respond(Response::from_string(reply.to_string()).with_status_code(status))
                    .unwrap();
            }
            calls
        });
        Self { base, worker }
    }
    fn client(&self) -> Update {
        Update::new(config().development_api(&self.base))
    }
    fn two_nodes(&self) -> Update {
        Update::new(config().api_urls([
            format!("{}/primary", self.base),
            format!("{}/backup", self.base),
        ]))
    }
    fn calls(self, paths: &[&str]) -> Vec<Call> {
        let calls = self.worker.join().unwrap();
        assert_eq!(
            calls.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            paths
        );
        calls
    }
}

#[tokio::test]
async fn software_cache_tracks_machine_and_activation() {
    let server = LocalApi::new(vec![
        (
            200,
            encrypted(
                json!({"softwareName":"桌面端", "author":"海棠", "isItEffective":"y", "numberOfVisits":"3"}),
            ),
        ),
        (
            200,
            encrypted(json!({"softwareId":SOFTWARE, "isItEffective":"n"})),
        ),
        (200, json!({"success":true})),
        (
            200,
            encrypted(
                json!({"softwareId":SOFTWARE, "isItEffective":"y", "numberOfDays":0,"expirationDate":100}),
            ),
        ),
        (200, json!({"success":true})),
    ]);
    let api = server.client();
    let (software, visits) = tokio::join!(api.get_soft_all(), api.get_number_of_visits());
    let software = software.unwrap();
    assert_eq!(software.author, "海棠");
    assert_eq!(visits.unwrap(), 3);
    assert_eq!(software.expirationDate, 7_258_089_599_000);
    assert_eq!(api.get_remaining_usage_time().await.unwrap(), -1);
    assert_eq!(api.get_number_of_days().await.unwrap(), 99999);
    assert!(api.is_cache_valid().await);
    let other = "设备 B&+?";
    assert!(api.initialization(Some(other)).await.unwrap().0);
    assert_eq!(api.get_remaining_usage_time().await.unwrap(), 1);
    assert!(api.activation_key("demo +&?").await.unwrap().0);
    assert!(!api.is_cache_valid().await);
    assert_eq!(api.get_number_of_days().await.unwrap(), 0);
    assert_eq!(api.get_remaining_usage_time().await.unwrap(), 0);
    assert!(api.replace_bind("demo", None).await.unwrap().0);
    assert!(api.get_cached_software_info().await.is_none());
    let calls = server.calls(&[
        "/v3/obtainSoftware",
        "/v3/obtainSoftware",
        "/v3/activation",
        "/v3/obtainSoftware",
        "/v3/replaceBind",
    ]);
    for call in &calls {
        assert_eq!(call.method, "GET");
        assert_eq!(call.query["softwareId"], SOFTWARE);
        assert_eq!(call.query["isAPI"], "y");
    }
    assert_eq!(calls[0].query["machineCode"], "机器 A");
    for call in &calls[1..4] {
        assert_eq!(call.query["machineCode"], other);
    }
    assert_eq!(calls[2].query["authId"], "demo +&?");
    assert_eq!(
        calls[4].decrypted_info(),
        json!({"authId":"demo","machineCode":null})
    );
}

#[tokio::test]
async fn failed_or_malformed_software_never_populates_cache() {
    let server = LocalApi::new(vec![
        (200, json!({"success":false,"message":"无效"})),
        (200, json!({"success":true})),
        (200, encrypted(json!({}))),
        (200, json!({"data":"???"})),
    ]);
    let api = server.client();
    assert!(!api.get_soft_check().await.unwrap());
    assert!(matches!(api.get_soft_all().await, Err(Error::Api(_))));
    assert!(matches!(api.get_soft_all().await, Err(Error::Api(_))));
    assert!(matches!(api.get_soft_all().await, Err(Error::Crypto(_))));
    assert!(!api.is_cache_valid().await);
    server.calls(&["/v3/obtainSoftware"; 4]);
}

#[tokio::test]
async fn lists_captcha_and_cloud_data_use_encrypted_payloads() {
    let server = LocalApi::new(vec![
        (200, encrypted(json!({"softwareName":"测试"}))),
        (200, encrypted(json!(true))),
        (200, encrypted(json!(false))),
        (200, encrypted(json!(42))),
        (200, json!({"data":"?"})),
        (200, encrypted(json!(1234))),
        (
            200,
            encrypted(
                json!([{"key":"次数","value":42,"softwareId":12},{"key":"empty","value":null}]),
            ),
        ),
        (200, json!({"success":true})),
        (200, json!({"success":true})),
        (200, json!({"success":true})),
    ]);
    let api = server.client();
    assert!(api.get_white_list("a+b & 1").await.unwrap().0);
    assert!(!api.get_black_list("a").await.unwrap().0);
    assert!(matches!(api.get_black_list("b").await, Err(Error::Api(_))));
    assert!(matches!(
        api.get_network_code().await,
        Err(Error::Crypto(_))
    ));
    assert_eq!(api.get_network_code().await.unwrap(), "1234");
    let cloud: Value = serde_json::from_str(&api.get_cloud_var_array().await.unwrap()).unwrap();
    assert_eq!(cloud, json!({"次数":"42","empty":""}));
    assert!(api.update_cloud_variables("提示", "a+b/=").await.unwrap().0);
    api.create_network_authentication(None, Some(2), None, Some("测试"), Some("3"))
        .await
        .unwrap();
    api.message_send("你好+&").await.unwrap();
    let calls = server.calls(&[
        "/v3/obtainSoftware",
        "/v3/getWhiteList",
        "/v3/getBlackList",
        "/v3/getBlackList",
        "/v3/captcha",
        "/v3/captcha",
        "/v3/getCloudVariables",
        "/v3/updateCloudVariables",
        "/v3/createNetworkAuthentication",
        "/v3/messageSend",
    ]);
    assert_eq!(calls[1].query["check"], "a+b & 1");
    assert_eq!(calls[4].method, "POST");
    assert_eq!(calls[4].body, json!({"softwareId":SOFTWARE}));
    assert_eq!(
        calls[7].decrypted_info(),
        json!({"key":"提示","value":"a+b/="})
    );
    let payload = calls[8].decrypted_info();
    assert!(payload["times"].is_i64());
    assert_eq!(payload["hour"], 2);
    assert_eq!(calls[8].query["bindCount"], "3");
    assert_eq!(calls[9].query["message"], "你好+&");
}

#[tokio::test]
async fn user_refresh_recharge_and_failed_account_switch() {
    let email = "sample@example.invalid";
    let user = |balance: &str| {
        json!({"success":true,"data":{
            "email":email, "customerId":45, "avatarUrl":null,"nickName":"测试用户","license":"y",
            "balance":balance,"timeCrypt":"t", "timeStamp":123
        }})
    };
    let server = LocalApi::new(vec![
        (200, json!({"success":true})),
        (200, user("100")),
        (200, user("110")),
        (200, json!({"success":true})),
        (200, user("130")),
        (
            200,
            json!({"success":false,"data":null,"message":"登录失败"}),
        ),
    ]);
    let api = server.client();
    assert!(api
        .customer_register(email, "demo", Some("测试用户"), None, None)
        .await
        .unwrap());
    let info = api.initialization_user(email, "demo").await.unwrap();
    assert_eq!(info.CustomerId, "45");
    assert_eq!(info.Timestamp, "123");
    assert_eq!(api.get_user_balance().await.unwrap(), 100);
    assert_eq!(api.get_user_nickname().await.unwrap(), "测试用户");
    assert!(api.get_user_license().await.unwrap());
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(300)).await;
    assert!(!api.is_user_cache_valid().await);
    tokio::time::resume();
    assert_eq!(api.get_user_balance().await.unwrap(), 110);
    api.recharge("demo-card").await.unwrap();
    assert!(api.get_cached_user_info().await.is_none());
    assert_eq!(api.get_user_balance().await.unwrap(), 130);
    assert!(matches!(
        api.initialization_user("other@example.invalid", "demo")
            .await,
        Err(Error::Api(_))
    ));
    assert!(matches!(api.get_user_info().await, Err(Error::NoUser)));
    let calls = server.calls(&[
        "/v3/customerRegister",
        "/v3/customerLogin",
        "/v3/customerLogin",
        "/v3/customerRecharge",
        "/v3/customerLogin",
        "/v3/customerLogin",
    ]);
    assert!(calls
        .iter()
        .all(|c| c.method == "POST" && c.query.is_empty()));
    assert_eq!(calls[0].body["nickName"], "测试用户");
    for i in [1, 2, 4] {
        assert_eq!(calls[i].body["email"], email);
        assert_eq!(calls[i].body["password"], "demo");
        assert!(calls[i].body["timeStamp"].is_i64());
    }
    assert_eq!(
        calls[3].body,
        json!({"customerId":"45","authId":"demo-card"})
    );
}

#[tokio::test]
async fn failover_only_retries_transient_reads_and_redacts_urls() {
    let info = encrypted(json!({"softwareName":"测试"}));
    let server = LocalApi::new(vec![
        (503, json!({})),
        (200, info.clone()),
        (200, info),
        (500, json!({})),
        (403, json!({})),
    ]);
    let api = server.two_nodes();
    assert_eq!(api.get_software_name().await.unwrap(), "测试");
    api.clear_static_cache().await;
    assert_eq!(api.get_software_name().await.unwrap(), "测试");
    let err = api.activation_key("hidden-query").await.unwrap_err();
    assert!(!format!("{err:?}").contains("hidden-query"));
    assert!(matches!(err, Error::Http(e) if e.status().unwrap() == 500));
    api.clear_static_cache().await;
    assert!(matches!(api.get_soft_all().await, Err(Error::Http(e)) if e.status().unwrap() == 403));
    server.calls(&[
        "/primary/v3/obtainSoftware",
        "/backup/v3/obtainSoftware",
        "/backup/v3/obtainSoftware",
        "/backup/v3/activation",
        "/primary/v3/obtainSoftware",
    ]);
}

#[tokio::test]
async fn no_silent_network_fallback() {
    let api = Update::new(config().api_urls(Vec::<String>::new()));
    assert!(matches!(
        api.get_soft_all().await,
        Err(Error::InvalidArgument(_))
    ));
    let api = Update::new(config().api_urls(["http://example.invalid"]));
    assert!(matches!(
        api.initialization_user("test@example.invalid", "demo")
            .await,
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        Update::new(Config::new()).get_soft_all().await,
        Err(Error::NotInitialized)
    ));
}

#[tokio::test]
async fn admin_uses_original_filters_and_forgets_failed_login() {
    let software =
        json!({"data":{"list":[{"softwareId":123,"name":"工具","force":true,"visit":12}]}});
    let server = LocalApi::new(vec![
        (200, json!({"data":{"token":"test-only"}})),
        (200, software.clone()),
        (200, software),
        (
            200,
            json!({"data":{"list":[{"softwareId":123,"status":true,"authId":"demo","day":7},{"softwareId":456}]}}),
        ),
        (200, json!({"message":"请求成功", "data":["demo"]})),
        (200, json!({"success":true})),
        (401, json!({})),
    ]);
    let admin = AdminSdk::with_base_url(format!("{}/api/adm/", server.base));
    assert!(matches!(
        admin.get_software_ids(10).await,
        Err(Error::NotAuthenticated)
    ));
    assert!(admin.login("demo", "demo").await.unwrap().0);
    assert_eq!(admin.get_software_ids(10).await.unwrap(), ["123"]);
    let info = admin.get_software_info_by_id("123", 10).await.unwrap();
    assert_eq!(info.SoftwareName, "工具");
    assert!(info.ForceUpdate);
    let cards = admin.get_card_list(Some("123"), 50).await.unwrap();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].IsActivated);
    assert_eq!(cards[0].Duration, "7");
    assert_eq!(
        admin.create_card("123", "备注", 7, 1).await.unwrap().1,
        ["demo"]
    );
    assert!(admin.create_software("工具", "1.0").await.unwrap());
    assert!(admin.login("other", "demo").await.is_err());
    assert!(admin.token().await.is_empty());
    let calls = server.calls(&[
        "/api/adm/login",
        "/api/adm/softwareList",
        "/api/adm/softwareList",
        "/api/adm/authList",
        "/api/adm/createAuth",
        "/api/adm/createSoftware",
        "/api/adm/login",
    ]);
    assert!(calls[0].token.is_none() && calls[6].token.is_none());
    assert!(calls[1..6]
        .iter()
        .all(|c| c.token.as_deref() == Some("test-only")));
    assert_eq!(
        calls[3].body,
        json!({
            "page":{"limit":50,"count":0,"pageNum":1},"softwareId":"123",
            "privateKey":"","status":"","day":"","authId":"","macid":"","remark":""
        })
    );
    assert_eq!(
        calls[4].body,
        json!({"softwareId":"123","remark":"备注","day":7,"createNumber":1,"bindCount":""})
    );
    assert_eq!(calls[5].body, json!({"Name":"工具","Version":"1.0"}));
}
