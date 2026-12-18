use crate::error::{Error, Result};
use aes::{Aes128, Aes192, Aes256};
use base64::{engine::general_purpose::STANDARD, Engine};
use cbc::cipher::{
    block_padding::Pkcs7, BlockCipher, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit,
};
use md5::{Digest, Md5};
use rand::Rng;
use rsa::{
    pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding},
    traits::{PrivateKeyParts, PublicKeyParts},
    RsaPrivateKey, RsaPublicKey,
};
use sha2::{Sha256, Sha512};
use std::{fs, io::Write, path::Path, process::Command};
use zeroize::{Zeroize, Zeroizing};

const MACHINE_CODE_SALT: &str = "k3apRuJR2j388Yy5CWxfnXrHkwg3AvUntgVhuUMWBDXDEsyaeX7Ze3QbvmejbqSz";

/// 与 C# 版兼容的加解密、随机数和机器码工具。
pub struct Tools;

/// 同一对 RSA 密钥的 PKCS#1 PEM 和 .NET XML 表示。
#[derive(Clone)]
pub struct Rsa2KeyPair {
    pub public_key_pem: String,
    pub private_key_pem: String,
    pub public_key_xml: String,
    pub private_key_xml: String,
    pub key_size: usize,
    pub generated_at: chrono::DateTime<chrono::Utc>,
}

impl Drop for Rsa2KeyPair {
    fn drop(&mut self) {
        self.private_key_pem.zeroize();
        self.private_key_xml.zeroize();
    }
}

impl Tools {
    pub fn sha256(input: &str) -> Result<String> {
        if input.is_empty() {
            return Err(Error::InvalidArgument("SHA-256 输入不能为空".into()));
        }
        Ok(hex_upper(&Sha256::digest(input.as_bytes())))
    }
    pub fn sha512(input: &str) -> Result<String> {
        if input.is_empty() {
            return Err(Error::InvalidArgument("SHA-512 输入不能为空".into()));
        }
        Ok(hex_upper(&Sha512::digest(input.as_bytes())))
    }
    pub fn generate_salt(length: usize) -> Result<String> {
        if length == 0 {
            return Err(Error::InvalidArgument("盐值长度必须大于 0".into()));
        }
        let mut bytes = vec![0u8; length];
        rand::thread_rng().fill(&mut bytes[..]);
        Ok(STANDARD.encode(bytes))
    }
    pub fn generate_random_string(length: usize, kind: u8) -> String {
        let alphabet = match kind {
            1 => "abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ",
            2 => "123456789",
            3 => "ABCDEFGHJKLMNPQRSTUVWXYZ",
            4 => "ABCDEFGHJKLMNPQRSTUVWXYZ123456789",
            _ => "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ123456789",
        };
        let chars = alphabet.as_bytes();
        let mut rng = rand::thread_rng();
        (0..length)
            .map(|_| chars[rng.gen_range(0..chars.len())] as char)
            .collect()
    }
    /// 旧版 2018K 协议：紧凑 JSON、零 IV 和 AES-CBC。仅用于兼容此协议。
    pub fn server_encrypt<T: serde::Serialize + ?Sized>(data: &T, key_hex: &str) -> Result<String> {
        let key = Zeroizing::new(hex_to_bytes(key_hex)?);
        let plaintext = Zeroizing::new(serde_json::to_vec(data)?);
        Ok(STANDARD.encode(encrypt_cbc_by_key_len(&key, &[0u8; 16], &plaintext)?))
    }
    /// 解密普通响应或 OpenSSL Salted__ 响应。解密失败时返回错误。
    pub fn server_decrypt(ciphertext: &str, key_hex: &str) -> Result<String> {
        let bytes = decode_base64(ciphertext)?;
        let key = Zeroizing::new(hex_to_bytes(key_hex)?);
        if bytes.starts_with(b"Salted__") {
            if bytes.len() <= 16 || key.is_empty() {
                return Err(Error::Crypto("无效的 Salted__ 数据或密钥".into()));
            }
            let derived = openssl_evp_bytes_to_key(&key, &bytes[8..16]);
            return decrypt_cbc_by_key_len(&derived[..32], &derived[32..], &bytes[16..]);
        }
        decrypt_cbc_by_key_len(&key, &[0u8; 16], &bytes)
    }
    /// 随机 IV 的 AES-CBC，返回 Base64(IV || 密文)。
    pub fn encrypt(plain_text: &str, key_hex: &str) -> Result<String> {
        let key = Zeroizing::new(hex_to_bytes(key_hex)?);
        encrypt_with_iv(plain_text, &key)
    }
    pub fn decrypt(ciphertext: &str, key_hex: &str) -> Result<String> {
        let key = Zeroizing::new(hex_to_bytes(key_hex)?);
        decrypt_with_iv(ciphertext, &key)
    }
    /// C# 密码重载：PBKDF2-SHA512（10000 轮），输出与 encrypt 格式一致。
    pub fn encrypt_with_password(plain_text: &str, password: &str, salt: &str) -> Result<String> {
        if plain_text.is_empty() {
            return Ok(String::new());
        }
        encrypt_with_iv(plain_text, &password_key(password, salt)[..])
    }
    pub fn decrypt_with_password(ciphertext: &str, password: &str, salt: &str) -> Result<String> {
        if ciphertext.is_empty() {
            return Ok(String::new());
        }
        decrypt_with_iv(ciphertext, &password_key(password, salt)[..])
    }
    pub fn to_boolean(value: &str) -> Option<bool> {
        match value.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "y" | "on" | "enable" | "enabled" | "active" | "t" | "ok"
            | "okay" | "correct" | "right" | "positive" | "affirmative" | "aye" | "si" | "da"
            | "ja" | "はい" | "是" | "真" | "✓" | "√" => Some(true),
            "false" | "0" | "no" | "n" | "off" | "disable" | "disabled" | "inactive" | "f"
            | "cancel" | "wrong" | "incorrect" | "negative" | "nay" | "no way" | "non" | "nein"
            | "нет" | "いいえ" | "否" | "假" | "✗" | "×" => Some(false),
            text => text.parse().ok(),
        }
    }
    pub fn get_fixed_salt() -> Result<String> {
        let constants = [
            format!("{:.15}", std::f64::consts::PI),
            format!("{:.15}", std::f64::consts::E),
            format!("{:.15}", (1.0 + 5.0_f64.sqrt()) / 2.0 - 1.0),
            format!("{:.15}", 2.0_f64.sqrt()),
            format!("{:.15}", 2.0_f64.ln()),
        ];
        let max_len = constants.iter().map(String::len).max().unwrap_or(0);
        let mut seed = String::from("FIXED_SALT:");
        for i in 0..max_len {
            for (j, item) in constants.iter().enumerate() {
                if i < item.len() {
                    seed.push(item.as_bytes()[i] as char);
                }
                if (i * constants.len() + j) % 5 == 0 {
                    let n = (i + j) % 52;
                    seed.push(if n < 26 {
                        (b'A' + n as u8) as char
                    } else {
                        (b'a' + (n - 26) as u8) as char
                    });
                }
            }
        }
        let checksum = secure_checksum(seed.as_bytes());
        seed.push_str(&format!("|CS:{checksum:X}|VER:2.0"));
        Self::sha256(&seed)
    }
    /// Windows 使用 WMI 的 CPU ID 与主板序列号；其他系统使用 machine-id 和主机名。
    pub fn get_machine_code_ex() -> String {
        let (cpu, board) = hardware_ids();
        hex_upper(&Sha512::digest(format!(
            "{cpu}-{board}-{MACHINE_CODE_SALT}"
        )))
    }
    /// 兼容旧机器码；新软件请使用 get_machine_code_ex。
    pub fn get_machine_code() -> String {
        let (cpu, board) = hardware_ids();
        let hash = hex_upper(&Sha256::digest(format!(
            "{cpu}_{board}_{MACHINE_CODE_SALT}"
        )));
        format!(
            "{}-{}-{}-{}",
            &hash[..5],
            &hash[5..10],
            &hash[10..15],
            &hash[15..20]
        )
    }
    pub fn hex_to_bytes(hex: &str) -> Result<Vec<u8>> {
        hex_to_bytes(hex)
    }
    pub fn generate_rsa2_key_pair(key_size: usize) -> Result<Rsa2KeyPair> {
        if !(512..=16384).contains(&key_size) || !key_size.is_multiple_of(8) {
            return Err(Error::InvalidArgument(
                "RSA 密钥长度必须是 512 到 16384 之间的 8 的倍数".into(),
            ));
        }
        let mut private = RsaPrivateKey::new(&mut rand::thread_rng(), key_size)
            .map_err(|e| Error::Crypto(e.to_string()))?;
        private
            .precompute()
            .map_err(|e| Error::Crypto(e.to_string()))?;
        let public = RsaPublicKey::from(&private);
        let public_key_pem = public
            .to_pkcs1_pem(LineEnding::LF)
            .map_err(|e| Error::Crypto(e.to_string()))?
            .to_string();
        let private_key_pem = private
            .to_pkcs1_pem(LineEnding::LF)
            .map_err(|e| Error::Crypto(e.to_string()))?
            .to_string();
        let public_key_xml = rsa_xml(&public, None)?;
        let private_key_xml = rsa_xml(&public, Some(&private))?;
        Ok(Rsa2KeyPair {
            public_key_pem,
            private_key_pem,
            public_key_xml,
            private_key_xml,
            key_size,
            generated_at: chrono::Utc::now(),
        })
    }
    pub fn generate_rsa2_pem_keys(key_size: usize) -> Result<(String, String)> {
        let mut pair = Self::generate_rsa2_key_pair(key_size)?;
        Ok((
            std::mem::take(&mut pair.private_key_pem),
            std::mem::take(&mut pair.public_key_pem),
        ))
    }
    pub fn generate_rsa2_xml_keys(key_size: usize) -> Result<(String, String)> {
        let mut pair = Self::generate_rsa2_key_pair(key_size)?;
        Ok((
            std::mem::take(&mut pair.private_key_xml),
            std::mem::take(&mut pair.public_key_xml),
        ))
    }
    pub fn save_rsa2_pem_to_file(
        private_path: &Path,
        public_path: &Path,
        key_size: usize,
    ) -> Result<()> {
        let pair = Self::generate_rsa2_key_pair(key_size)?;
        save_keys(
            private_path,
            public_path,
            &pair.private_key_pem,
            &pair.public_key_pem,
        )
    }
    pub fn save_rsa2_xml_to_file(
        private_path: &Path,
        public_path: &Path,
        key_size: usize,
    ) -> Result<()> {
        let pair = Self::generate_rsa2_key_pair(key_size)?;
        save_keys(
            private_path,
            public_path,
            &pair.private_key_xml,
            &pair.public_key_xml,
        )
    }
    /// 启动主程序同目录的外部 Windows 更新器 upgrade.exe。仅传入可信的更新地址。
    pub fn upgrade(download_url: &str) -> Result<()> {
        let executable = std::env::current_exe()?;
        let updater = executable
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("upgrade.exe");
        Command::new(updater)
            .arg(download_url)
            .arg(executable)
            .spawn()?;
        Ok(())
    }
}

// 只新建文件，避免覆盖已有密钥或跟随符号链接。
fn save_keys(private_path: &Path, public_path: &Path, private: &str, public: &str) -> Result<()> {
    if private_path == public_path {
        return Err(Error::InvalidArgument(
            "公钥与私钥需要不同的文件路径".into(),
        ));
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut private_file = options.open(private_path)?;
    let result = (|| -> std::io::Result<()> {
        private_file.write_all(private.as_bytes())?;
        let mut public_file = fs::File::create_new(public_path)?;
        public_file.write_all(public.as_bytes())
    })();
    if result.is_err() {
        drop(private_file);
        let _ = fs::remove_file(private_path);
    }
    Ok(result?)
}

fn rsa_xml(public: &RsaPublicKey, private: Option<&RsaPrivateKey>) -> Result<String> {
    let mut xml = format!(
        "<RSAKeyValue><Modulus>{}</Modulus><Exponent>{}</Exponent>",
        STANDARD.encode(public.n().to_bytes_be()),
        STANDARD.encode(public.e().to_bytes_be())
    );
    if let Some(private) = private {
        let missing = || Error::Crypto("RSA 私钥缺少 CRT 参数".into());
        let [p, q] = private.primes() else {
            return Err(missing());
        };
        let inverse_q = private.crt_coefficient().ok_or_else(missing)?;
        // .NET RSAParameters 的 D 与模数等长，CRT 参数为一半长度（高位补零）。
        let width = public.size();
        for (tag, value) in [
            ("P", p),
            ("Q", q),
            ("DP", private.dp().ok_or_else(missing)?),
            ("DQ", private.dq().ok_or_else(missing)?),
            ("InverseQ", &inverse_q),
            ("D", private.d()),
        ] {
            let len = if tag == "D" { width } else { width.div_ceil(2) };
            let bytes = Zeroizing::new(value.to_bytes_be());
            let start = len
                .checked_sub(bytes.len())
                .ok_or_else(|| Error::Crypto("RSA 参数长度无效".into()))?;
            let mut padded = Zeroizing::new(vec![0u8; len]);
            padded[start..].copy_from_slice(&bytes);
            xml.push_str(&format!("<{tag}>"));
            STANDARD.encode_string(&*padded, &mut xml);
            xml.push_str(&format!("</{tag}>"));
        }
    }
    xml.push_str("</RSAKeyValue>");
    Ok(xml)
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    // Convert.FromBase64String 允许换行、空格和制表符。
    let input: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    STANDARD
        .decode(input)
        .map_err(|e| Error::Crypto(e.to_string()))
}
fn password_key(password: &str, salt: &str) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<Sha512>(password.as_bytes(), salt.as_bytes(), 10_000, &mut key[..]);
    key
}
fn encrypt_with_iv(plain_text: &str, key: &[u8]) -> Result<String> {
    let iv: [u8; 16] = rand::random();
    let mut result = iv.to_vec();
    result.extend(encrypt_cbc_by_key_len(key, &iv, plain_text.as_bytes())?);
    Ok(STANDARD.encode(result))
}
fn decrypt_with_iv(ciphertext: &str, key: &[u8]) -> Result<String> {
    let bytes = decode_base64(ciphertext)?;
    if bytes.len() < 32 {
        return Err(Error::Crypto("AES 密文长度无效".into()));
    }
    decrypt_cbc_by_key_len(key, &bytes[..16], &bytes[16..])
}
fn hex_to_bytes(hex: &str) -> Result<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return Err(Error::Crypto("十六进制字符串长度必须是偶数".into()));
    }
    hex.as_bytes()
        .chunks_exact(2)
        .map(|c| {
            let s = std::str::from_utf8(c).map_err(|e| Error::Crypto(e.to_string()))?;
            u8::from_str_radix(s, 16).map_err(|e| Error::Crypto(e.to_string()))
        })
        .collect()
}
fn encrypt_cbc_by_key_len(key: &[u8], iv: &[u8], input: &[u8]) -> Result<Vec<u8>> {
    match key.len() {
        16 => encrypt_cbc::<Aes128>(key, iv, input),
        24 => encrypt_cbc::<Aes192>(key, iv, input),
        32 => encrypt_cbc::<Aes256>(key, iv, input),
        _ => Err(Error::Crypto("AES 密钥必须是 16、24 或 32 字节".into())),
    }
}
fn decrypt_cbc_by_key_len(key: &[u8], iv: &[u8], input: &[u8]) -> Result<String> {
    if input.is_empty() || !input.len().is_multiple_of(16) {
        return Err(Error::Crypto("AES 密文长度无效".into()));
    }
    let plain = match key.len() {
        16 => decrypt_cbc::<Aes128>(key, iv, input)?,
        24 => decrypt_cbc::<Aes192>(key, iv, input)?,
        32 => decrypt_cbc::<Aes256>(key, iv, input)?,
        _ => return Err(Error::Crypto("AES 密钥必须是 16、24 或 32 字节".into())),
    };
    String::from_utf8(plain).map_err(|e| Error::Crypto(e.to_string()))
}
fn encrypt_cbc<A>(key: &[u8], iv: &[u8], input: &[u8]) -> Result<Vec<u8>>
where
    A: BlockEncryptMut + BlockCipher + KeyInit,
{
    let mut buffer = input.to_vec();
    let len = buffer.len();
    buffer.resize(len + 16, 0);
    let encrypted = cbc::Encryptor::<A>::new_from_slices(key, iv)
        .map_err(|e| Error::Crypto(e.to_string()))?
        .encrypt_padded_mut::<Pkcs7>(&mut buffer, len)
        .map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(encrypted.to_vec())
}
fn decrypt_cbc<A>(key: &[u8], iv: &[u8], input: &[u8]) -> Result<Vec<u8>>
where
    A: BlockDecryptMut + BlockCipher + KeyInit,
{
    let mut buffer = input.to_vec();
    let plain = cbc::Decryptor::<A>::new_from_slices(key, iv)
        .map_err(|e| Error::Crypto(e.to_string()))?
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(plain.to_vec())
}
fn openssl_evp_bytes_to_key(password: &[u8], salt: &[u8]) -> Zeroizing<[u8; 48]> {
    let mut output = Zeroizing::new([0u8; 48]);
    for i in (0..48).step_by(16) {
        let mut digest = Md5::new();
        if i > 0 {
            digest.update(&output[i - 16..i]);
        }
        digest.update(password);
        digest.update(salt);
        output[i..i + 16].copy_from_slice(&digest.finalize());
    }
    output
}
fn hex_upper(input: &[u8]) -> String {
    input.iter().map(|b| format!("{b:02X}")).collect()
}
fn secure_checksum(input: &[u8]) -> u32 {
    let mut hash = 0x811c9dc5u32;
    for b in input {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85ebca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2ae35);
    hash ^ (hash >> 16)
}
#[cfg(not(windows))]
fn hardware_ids() -> (String, String) {
    let id =
        fs::read_to_string(Path::new("/etc/machine-id")).unwrap_or_else(|_| "UnknownCPU".into());
    let host = hostname::get()
        .ok()
        .and_then(|x| x.into_string().ok())
        .unwrap_or_else(|| "UnknownMotherboard".into());
    (id.trim().to_owned(), host)
}
#[cfg(windows)]
fn hardware_ids() -> (String, String) {
    use std::os::windows::process::CommandExt;
    let script = r#"
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
        $cpu = Get-CimInstance Win32_Processor | Where-Object ProcessorId | Select-Object -First 1 -ExpandProperty ProcessorId
        $board = Get-CimInstance Win32_BaseBoard | Where-Object SerialNumber | Select-Object -First 1 -ExpandProperty SerialNumber
        [Console]::WriteLine([string]$cpu)
        [Console]::WriteLine([string]$board)
    "#;
    let out = Command::new("powershell.exe")
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output();
    let text = out
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    let mut lines = text.lines();
    let cpu = lines
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("UnknownCPU");
    let board = lines
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("UnknownMotherboard");
    (cpu.to_owned(), board.to_owned())
}
