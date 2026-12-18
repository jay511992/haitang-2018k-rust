use base64::{engine::general_purpose::STANDARD, Engine};
use haitang_2018k::{
    bilibili::{BilibiliUserInfo, UpStat, UserStat},
    Error, JsonUser, Tools,
};
use rsa::{
    pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey},
    RsaPrivateKey, RsaPublicKey,
};
use serde_json::json;

// 由原项目的 src/Tools.cs 使用字节 0..31 和 UTF-8 测试文本生成。
const TEXT: &str = "云端 & 版本 + 1";
fn fixture_key() -> String {
    (0..32).map(|n| format!("{n:02X}")).collect()
}

#[test]
fn csharp_server_and_openssl_data() {
    let key = fixture_key();
    let data = json!({"key":"notice", "value":TEXT});
    let server = "krfjKCWcQMULiYy1MpSi/CAOp0Ez6GB4pGm4eIhpaMVvH16aaV+mudiW7FvVFkC+";
    assert_eq!(Tools::server_encrypt(&data, &key).unwrap(), server);
    assert_eq!(
        Tools::server_decrypt(server, &key).unwrap(),
        data.to_string()
    );
    let salted = "U2FsdGVkX18xMjM0NTY3OArjpVNG4qat8XKZLp3uZBldEnKv+TyWiUCb8Yxqktaq";
    assert_eq!(Tools::server_decrypt(salted, &key).unwrap(), TEXT);
}

#[test]
fn csharp_random_iv_password_and_fixed_salt() {
    let iv = "edpRwUAMZgoNR0ufyUAj/RYBikz9U0v9Vq8mVWZUR4RfWixa6dWReXcWM1rtjwEb";
    let pbkdf2 = "nrRJ0KFEdIaVuR0D9H6Y6wBpO+7fdeu8gzF4BXHCfMYZ9hjYo6ggkyFbWvNOnIQu";
    assert_eq!(Tools::decrypt(iv, &fixture_key()).unwrap(), TEXT);
    assert_eq!(
        Tools::decrypt_with_password(pbkdf2, "test-pass", "test-salt").unwrap(),
        TEXT
    );
    assert_eq!(
        Tools::get_fixed_salt().unwrap(),
        "A97198E65129B5EE4ADEF6A2A63D23AD79352284C194A24CA702ABF9C0043303"
    );
}

#[test]
fn aes_key_lengths_and_invalid_inputs() {
    for bytes in [16, 24, 32] {
        let key = &fixture_key()[..bytes * 2];
        let encrypted = Tools::encrypt(TEXT, key).unwrap();
        assert_eq!(Tools::decrypt(&encrypted, key).unwrap(), TEXT);
        assert_eq!(
            Tools::decrypt(&Tools::encrypt("", key).unwrap(), key).unwrap(),
            ""
        );
    }
    assert!(matches!(Tools::encrypt(TEXT, "00"), Err(Error::Crypto(_))));
    for invalid in ["a", "zz", "中文"] {
        assert!(Tools::hex_to_bytes(invalid).is_err());
    }
    for input in ["", "??", "AQ==", "U2FsdGVkX18xMjM0NTY3OA=="] {
        assert!(Tools::server_decrypt(input, &fixture_key()).is_err());
        assert!(Tools::decrypt(input, &fixture_key()).is_err());
    }
}

#[test]
fn rsa_pem_and_dotnet_xml_are_the_same_key() {
    let keys = Tools::generate_rsa2_key_pair(1024).unwrap();
    let pem = RsaPrivateKey::from_pkcs1_pem(&keys.private_key_pem).unwrap();
    let public = RsaPublicKey::from_pkcs1_pem(&keys.public_key_pem).unwrap();
    assert_eq!(public, RsaPublicKey::from(&pem));
    assert!(keys
        .private_key_xml
        .starts_with(keys.public_key_xml.strip_suffix("</RSAKeyValue>").unwrap()));
    for field in ["Modulus", "P", "Q", "DP", "DQ", "InverseQ", "D"] {
        let part = keys
            .private_key_xml
            .split_once(&format!("<{field}>"))
            .unwrap()
            .1;
        let value = STANDARD.decode(part.split_once('<').unwrap().0).unwrap();
        assert_eq!(
            value.len(),
            if matches!(field, "D" | "Modulus") {
                128
            } else {
                64
            }
        );
    }
    assert!(Tools::generate_rsa2_key_pair(511).is_err());
}

#[test]
fn model_compatibility() {
    let reply: JsonUser = serde_json::from_value(json!({
        "Code":"200", "Success":true,"Message":null,"Data": {
            "CustomerId":42,"Nickname":"小明","Balance":null,"Timestamp":123
        }
    }))
    .unwrap();
    assert!(reply.Success);
    assert_eq!(reply.Data.CustomerId, "42");
    assert_eq!(reply.Data.Timestamp, "123");
    assert_eq!(reply.Data.Balance, 0);
    let user: BilibiliUserInfo = serde_json::from_value(json!({
        "mid":"9000000000","level":"5","birthday":0,"coins":"12.5",
        "vip":{"type":"2", "status":"1", "label":null}, "sign":null
    }))
    .unwrap();
    assert_eq!(user.mid, 9_000_000_000);
    assert_eq!(user.coins, 12.5);
    assert_eq!(user.birthday, "未设置");
    assert!(user.vip.is_vip());
    assert_eq!(user.vip.vip_type(), "年度大会员");
    let stats: UserStat = serde_json::from_value(json!({"follower":"15"})).unwrap();
    assert_eq!(stats.follower, 15);
    let up: UpStat = serde_json::from_value(json!({"archive":{"view":"60"},"likes":"9"})).unwrap();
    assert_eq!((up.archive.view, up.likes), (60, 9));
}
