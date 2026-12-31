//! 内置 SSH 密钥管理中心：扫描 ~/.ssh、纯 Rust 生成 Ed25519/ECDSA 密钥对、一键通过 SFTP 部署公钥 (ssh-copy-id)。
use crate::native::Native;
use russh::keys::{
    ssh_key::{EcdsaCurve, LineEnding},
    Algorithm, HashAlg, PrivateKey, PublicKey,
};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::State;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LocalKeyInfo {
    pub name: String,
    pub private_path: Option<String>,
    pub public_path: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub encrypted: bool,
}

fn ssh_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("无法定位用户主目录")?;
    Ok(PathBuf::from(home).join(".ssh"))
}

fn inspect_pub_file(pub_path: &Path) -> Option<LocalKeyInfo> {
    let text = fs::read_to_string(pub_path).ok()?;
    let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
    let pk = PublicKey::from_openssh(line).ok()?;
    let stem = pub_path.file_stem()?.to_str()?.to_owned();
    let priv_candidate = pub_path.with_extension("");
    let (private_path, encrypted) = if priv_candidate.is_file() {
        let priv_text = fs::read_to_string(&priv_candidate).unwrap_or_default();
        let enc = priv_text.contains("ENCRYPTED")
            || russh::keys::decode_secret_key(&priv_text, None)
                .is_err_and(|e| matches!(e, russh::keys::Error::KeyIsEncrypted));
        (
            Some(priv_candidate.to_string_lossy().into_owned()),
            enc,
        )
    } else {
        (None, false)
    };
    Some(LocalKeyInfo {
        name: stem,
        private_path,
        public_path: pub_path.to_string_lossy().into_owned(),
        algorithm: pk.algorithm().to_string(),
        fingerprint: pk.fingerprint(HashAlg::Sha256).to_string(),
        comment: pk.comment().to_string(),
        encrypted,
    })
}

#[tauri::command]
pub fn key_list() -> Result<Vec<LocalKeyInfo>, String> {
    let dir = ssh_dir()?;
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|_| "无法读取 ~/.ssh 目录")?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("pub") && path.is_file() {
            if let Some(info) = inspect_pub_file(&path) {
                keys.push(info);
            }
        }
    }
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(keys)
}

fn generate_pair_in(
    dir: &Path,
    name: &str,
    algorithm: &str,
    passphrase: Option<Zeroizing<String>>,
    comment: &str,
) -> Result<LocalKeyInfo, String> {
    if name.is_empty()
        || name.len() > 48
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
        || name.starts_with('.')
    {
        return Err("密钥文件名仅支持 1-48 位字母、数字、下划线、点或短横线".into());
    }
    fs::create_dir_all(dir).map_err(|_| "无法创建 ~/.ssh 目录")?;
    let priv_path = dir.join(name);
    let pub_path = dir.join(format!("{name}.pub"));
    if priv_path.exists() || pub_path.exists() {
        return Err(format!("密钥 {name} 已存在，请更换名称避免覆盖"));
    }
    let algo = match algorithm {
        "ed25519" => Algorithm::Ed25519,
        "ecdsa" => Algorithm::Ecdsa {
            curve: EcdsaCurve::NistP256,
        },
        _ => return Err("仅支持 Ed25519 或 ECDSA-P256 算法".into()),
    };
    let mut key = PrivateKey::random(&mut rand::rng(), algo).map_err(|_| "密钥生成失败")?;
    let clean_comment = comment
        .chars()
        .filter(|c| !c.is_control())
        .take(96)
        .collect::<String>();
    if !clean_comment.is_empty() {
        key.set_comment(clean_comment);
    }
    let pub_line = key
        .public_key()
        .to_openssh()
        .map_err(|_| "公钥序列化失败")?;
    let priv_pem = match passphrase.as_deref().filter(|p| !p.is_empty()) {
        Some(pw) => key
            .encrypt(&mut rand::rng(), pw)
            .map_err(|_| "私钥加密失败")?
            .to_openssh(LineEnding::LF)
            .map_err(|_| "私钥序列化失败")?,
        None => key
            .to_openssh(LineEnding::LF)
            .map_err(|_| "私钥序列化失败")?,
    };
    fs::write(&priv_path, priv_pem.as_bytes()).map_err(|_| "无法写入私钥文件")?;
    fs::write(&pub_path, format!("{pub_line}\n").as_bytes()).map_err(|_| "无法写入公钥文件")?;
    inspect_pub_file(&pub_path).ok_or_else(|| "密钥已生成但读取元数据失败".into())
}

#[tauri::command]
pub async fn key_generate(
    name: String,
    algorithm: String,
    passphrase: Option<String>,
    comment: Option<String>,
) -> Result<LocalKeyInfo, String> {
    let dir = ssh_dir()?;
    let pw = passphrase.map(Zeroizing::new);
    let cmt = comment.unwrap_or_else(|| "novashell".into());
    tokio::task::spawn_blocking(move || generate_pair_in(&dir, &name, &algorithm, pw, &cmt))
        .await
        .map_err(|_| "密钥生成任务中断")?
}

#[tauri::command]
pub fn key_read_pub(path: String) -> Result<String, String> {
    let p = Path::new(&path);
    if !p.is_absolute() || p.extension().and_then(|e| e.to_str()) != Some("pub") {
        return Err("请选择有效的 .pub 公钥文件".into());
    }
    let meta = fs::metadata(p).map_err(|_| "无法读取公钥文件")?;
    if !meta.is_file() || meta.len() > 16_384 {
        return Err("公钥文件过大或无效".into());
    }
    let text = fs::read_to_string(p).map_err(|_| "无法读取公钥文本")?;
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .ok_or("公钥文件为空")?;
    PublicKey::from_openssh(line).map_err(|_| "公钥格式无效")?;
    Ok(line.to_owned())
}

// 纯 SFTP 安全实现 Windows 版 ssh-copy-id：校验公钥合法性、自动建 ~/.ssh(700)、去重写入 authorized_keys(600)。
#[tauri::command]
pub async fn key_deploy_to_session(
    state: State<'_, Native>,
    id: String,
    pub_key_path: String,
) -> Result<String, String> {
    let pub_line = key_read_pub(pub_key_path)?;
    let parsed_new = PublicKey::from_openssh(&pub_line).map_err(|_| "公钥格式无效")?;
    let new_fp = parsed_new.fingerprint(HashAlg::Sha256).to_string();

    let remote = state.remote(&id)?;
    remote
        .run(20, async {
            let sftp = remote.sftp().await?;
            let home = sftp
                .canonicalize(".")
                .await
                .map_err(|_| "无法解析远端主目录")?;
            let ssh_path = format!("{}/.ssh", home.trim_end_matches('/'));
            let auth_path = format!("{ssh_path}/authorized_keys");

            match sftp.symlink_metadata(ssh_path.as_str()).await {
                Ok(m) if m.is_dir() => (),
                Ok(_) => return Err("远端 ~/.ssh 不是目录".into()),
                Err(russh_sftp::client::error::Error::Status(s))
                    if s.status_code == StatusCode::NoSuchFile =>
                {
                    sftp.create_dir(ssh_path.as_str())
                        .await
                        .map_err(|_| "无法创建远端 ~/.ssh 目录")?;
                }
                Err(_) => return Err("无法检查远端 ~/.ssh 目录".into()),
            }
            let _ = sftp
                .set_metadata(
                    ssh_path.as_str(),
                    FileAttributes {
                        permissions: Some(0o700),
                        ..Default::default()
                    },
                )
                .await;

            let mut existing = String::new();
            if let Ok(f) = sftp.open(auth_path.as_str()).await {
                let _ = f.take(512 * 1024).read_to_string(&mut existing).await;
            }
            let already_present = existing.lines().any(|line| {
                PublicKey::from_openssh(line.trim())
                    .ok()
                    .is_some_and(|k| k.fingerprint(HashAlg::Sha256).to_string() == new_fp)
            });
            if already_present {
                return Ok("该公钥已存在于远端 authorized_keys，无需重复写入".into());
            }

            let mut updated = existing;
            if !updated.is_empty() && !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(&pub_line);
            updated.push('\n');

            let mut out = sftp
                .open_with_flags_and_attributes(
                    auth_path.as_str(),
                    OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::TRUNCATE,
                    FileAttributes {
                        permissions: Some(0o600),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|_| "无法写入远端 authorized_keys")?;
            out.write_all(updated.as_bytes())
                .await
                .map_err(|_| "写入公钥数据失败")?;
            out.close().await.map_err(|_| "远端未确认公钥写入")?;
            let _ = sftp
                .set_metadata(
                    auth_path.as_str(),
                    FileAttributes {
                        permissions: Some(0o600),
                        ..Default::default()
                    },
                )
                .await;
            Ok("公钥已成功部署至远端 ~/.ssh/authorized_keys（权限 600）".into())
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_plain_and_encrypted_ed25519_and_ecdsa_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let ed = generate_pair_in(tmp.path(), "id_nova_ed", "ed25519", None, "ops@nova").unwrap();
        assert_eq!(ed.name, "id_nova_ed");
        assert!(!ed.encrypted);
        assert!(ed.fingerprint.starts_with("SHA256:"));
        assert!(generate_pair_in(tmp.path(), "id_nova_ed", "ed25519", None, "").is_err());

        let ec = generate_pair_in(
            tmp.path(),
            "id_nova_ec",
            "ecdsa",
            Some(Zeroizing::new("secret-pass".into())),
            "ec@nova",
        )
        .unwrap();
        assert!(ec.encrypted);
        assert!(key_read_pub(ec.public_path).unwrap().contains("ec@nova"));
    }
}
