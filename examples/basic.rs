use haitang_2018k::{Config, Tools, Update};
use std::env;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::args().nth(1).as_deref() != Some("--online") {
        // 使用临时测试密钥，不联网，也不读取本机硬件信息。
        let key = "01".repeat(32);
        let text = "你好，2018K！";
        let cipher = Tools::encrypt(text, &key)?;
        println!("离线解密结果：{}", Tools::decrypt(&cipher, &key)?);
        println!("查询实际软件信息：cargo run --example basic -- --online");
        return Ok(());
    }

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
