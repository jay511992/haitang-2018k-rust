# 海棠 2018K Rust SDK

在另一个 Rust 项目里，用 Cargo 引用这个仓库的**根目录**（有 `Cargo.toml` 的那一层）。SDK 直接用 Rust 实现，不需要加载 C# DLL。

## 先跑一个不联网的例子

在本仓库根目录执行：

```powershell
cargo run --locked --example basic
```

看到 `离线解密结果：你好，2018K！` 就说明示例已运行。它用临时测试数据加密、解密，不需要账号或机器码。

## 在自己的 Rust 项目里使用

假设你的项目与 `2018k-rust` 在同一目录，在你的 `Cargo.toml` 中加入以下依赖。目录不同就把 `path` 改成实际路径，例如 `E:/AIWork/2018k-rust`。

```toml
[dependencies]
haitang_2018k = { path = "../2018k-rust" }
tokio = { version = "1", features = ["macros", "rt"] }
```

把下面的代码放到你的 `src/main.rs`。它只查询软件信息，**读取配置成功不代表当前机器已经激活**，授权状态看 `isItEffective`。

```rust
use haitang_2018k::{Config, Update};
use std::env;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new()
        .api_urls([env::var("HAITANG_API_URL")?])
        .software_credentials(
            env::var("HAITANG_SOFTWARE_ID")?,
            env::var("HAITANG_DEVELOPER_KEY")?,
        );
    if let Ok(code) = env::var("HAITANG_MACHINE_CODE") {
        config = config.machine_code(code);
    }
    let client = Update::new(config);
    let info = client.get_soft_all().await?;
    println!("{} {}", info.softwareName, info.versionNumber);
    println!("当前机器授权有效：{}", info.isItEffective);
    Ok(())
}
```

运行前向程序提供以下环境变量。也可以在本仓库用相同的环境变量运行 `cargo run --locked --example basic -- --online`。

| 环境变量 | 填什么 |
| --- | --- |
| `HAITANG_API_URL` | 可信的 HTTPS 服务根地址，SDK 会自行拼接 `/v3/...`。本机开发可用 `http://127.0.0.1:3000`。 |
| `HAITANG_SOFTWARE_ID` | 2018K 软件 ID |
| `HAITANG_DEVELOPER_KEY` | 与 C# 版相同的十六进制开发者密钥。请通过运行环境传入，避免提交到源码。 |
| `HAITANG_MACHINE_CODE` | 可选。已有绑定请填原机器码；留空时请直接移除此变量。 |

未指定机器码时，Windows 通过 PowerShell/CIM 查询 CPU 和主板标识，其他系统使用 machine-id 和主机名。不同系统计算出的机器码可能不同。

## 从 C# 调用迁移到 Rust

方法改用下划线命名，主要数据模型沿用 C# 字段名。异步方法用 `.await?` 传递错误。可选参数用 `Some(值)` 或 `None`。每个 `Update` 独立保存机器码、用户和缓存，建议一个软件复用一个客户端。

| 要做的事 | Rust 入口 |
| --- | --- |
| 初始化、查询软件 | `initialization(None)` 返回 `(是否读取成功, Option<Mysoft>)`；只需要配置时用 `get_soft_all()` |
| 版本、公告和下载地址 | `get_version_number()`、`get_notice()`、`get_download_link()` |
| 授权 | `activation_key(auth_id)`、`replace_bind(auth_id, code)`、`create_network_authentication(day, hour, minute, remark, bind_count)` |
| 剩余使用时间 | `get_remaining_usage_time()` 返回毫秒；沿用原约定：永久为 -1，已过期为 0，未激活为 1 |
| 云变量 | `get_cloud_variables(name)`、`cloud_data()`、`get_cloud_var_array()`、`update_cloud_variables(key, value)` |
| 名单、验证码和消息 | `get_white_list(input)`、`get_black_list(input)`、`get_network_code()`、`message_send(message)` |
| 用户 | `customer_register(...)`、`initialization_user(email, password)`、`get_user_info()`、`get_user_balance()`（分）、`recharge(auth_id)`、`logout()` |
| 管理后台 | `AdminSdk::new()` 后先 `login(account, password)`，再查询软件或卡密、创建软件或卡密。自建后台用 `AdminSdk::with_base_url(...)`，地址包含 `/api/adm/`。 |
| 加解密和机器码 | `Tools`：SHA-256/512、AES-CBC、PBKDF2、RSA 的 PKCS#1 PEM 和 .NET XML、随机串及机器码 |
| B 站 | `bilibili::BilibiliCookieService` 提供扫码登录，`bilibili::BilibiliUserService` 查询用户和统计。显式保存的登录文件是明文 JSON，请放在仅本人可读写的目录。 |

### 网络、缓存和返回值

- `Config::new()` 保留 C# 的旧 HTTP 节点列表。生产环境请用 `.api_urls([...])` 指定可信的 HTTPS 地址。用户注册、登录、充值、激活和管理后台请求只接受 HTTPS 或本机回环地址。测试服务器可用 `.development_api(...)`，省略端口时使用 3000。
- 软件和用户信息各缓存 5 分钟。传入新的机器码会切换缓存，激活或换绑成功后会清除软件缓存。充值后再次查询余额会重新登录。`clear_static_cache()` 和 `clear_user_cache()` 只清当前实例的对应缓存；`logout()` 同时清除用户凭据。
- 软件信息、云变量和名单的只读请求遇到连接故障、超时或 HTTP 5xx 时会尝试下一节点，故障节点在 30 秒内排到后面。没有后台探测任务。写操作不自动重发，超时后先确认服务端结果，以免重复操作。日志由宿主程序通过 `log` 接收。
- `activation_key` 等返回 `(bool, String)` 的方法需要检查布尔值。`recharge`、`message_send` 和 `create_network_authentication` 返回服务端文本，需要检查其中的业务结果。网络、解析和解密失败通过 `Error` 返回。
- `Tools::server_encrypt` 使用原协议的零 IV；`server_decrypt` 也支持 OpenSSL 的 `Salted__` 数据。这些格式用于兼容旧服务。RSA 密钥保存方法只新建文件，不覆盖已有密钥。

### 两个单独的接口

- `Tools::upgrade` 启动外部 Windows 更新器。只有使用此功能才需要另行编译仓库中的 `upgrade/` 项目，将 `upgrade.exe` 和运行依赖放到主程序旁。只传入可信的更新地址，启动失败会返回 I/O 错误。
- 原 C# 的 `EditSoftwareInfoAsync` 没有定义请求协议，因此 `AdminSdk::edit_software_info` 返回 `Error::NotImplemented`。

## 开发与验证

在仓库根目录运行 `cargo test --locked`。接口测试使用本机临时服务器，加解密测试使用原 C# 代码生成的固定样本。用 `cargo doc --no-deps --open` 查看完整类型和方法签名。
