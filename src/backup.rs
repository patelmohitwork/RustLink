use crate::crypto::{sha256_bytes, Vault};
use crate::state::{AppData, CallRecord, Contact, MessageThread, PhoneAppItem};
use aes_gcm::{
    aead::{Aead, Generate, Key, KeyInit},
    Aes256Gcm, Nonce,
};
use chrono::Local;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const MAGIC_HEADER: &[u8; 8] = b"RLBAK01\n";
const KDF_ROUNDS: u32 = 120_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupBundle {
    pub version: u32,
    pub created_at: String,
    pub app_version: String,
    pub contacts: Vec<Contact>,
    pub threads: Vec<MessageThread>,
    pub calls: Vec<CallRecord>,
    pub apps: Vec<PhoneAppItem>,
}

#[derive(Debug, Clone)]
pub struct BackupPreview {
    pub created_at: String,
    pub app_version: String,
    pub contacts_count: usize,
    pub threads_count: usize,
    pub messages_count: usize,
    pub calls_count: usize,
    pub apps_count: usize,
    pub bundle: BackupBundle,
}

impl BackupBundle {
    pub fn from_app_data(data: &AppData) -> Self {
        Self {
            version: 1,
            created_at: Local::now().to_rfc3339(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            contacts: data.contacts.clone(),
            threads: data.threads.clone(),
            calls: data.calls.clone(),
            apps: data.apps.clone(),
        }
    }

    pub fn preview(self) -> BackupPreview {
        let messages_count = self.threads.iter().map(|t| t.messages.len()).sum();
        BackupPreview {
            created_at: self.created_at.clone(),
            app_version: self.app_version.clone(),
            contacts_count: self.contacts.len(),
            threads_count: self.threads.len(),
            messages_count,
            calls_count: self.calls.len(),
            apps_count: self.apps.len(),
            bundle: self,
        }
    }
}

fn derive_passphrase_key(passphrase: &str, salt: &[u8; 16]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(salt);
    h.update(passphrase.as_bytes());
    let mut digest: [u8; 32] = h.finalize().into();
    for i in 1..KDF_ROUNDS {
        let mut round = Sha256::new();
        round.update(digest);
        round.update(salt);
        round.update(i.to_le_bytes());
        digest = round.finalize().into();
    }
    digest
}

/// Writes an encrypted `.rlbak` archive.
/// If `passphrase` is non-empty, derives a portable AES-256-GCM key using salt + iterated SHA-256;
/// otherwise encrypts with the local machine's DPAPI-backed `Vault` key.
pub fn write_encrypted_backup(
    path: &Path,
    data: &AppData,
    vault: &Vault,
    passphrase: Option<&str>,
) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating backup folder: {e}"))?;
    }
    let bundle = BackupBundle::from_app_data(data);
    let plain = serde_json::to_vec(&bundle).map_err(|e| format!("Failed serializing backup: {e}"))?;

    let mut out = Vec::with_capacity(MAGIC_HEADER.len() + 64 + plain.len());
    out.extend_from_slice(MAGIC_HEADER);

    if let Some(pw) = passphrase.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(b'P'); // passphrase mode
        let salt_key = Key::<Aes256Gcm>::generate();
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&salt_key.as_slice()[..16]);
        let key_bytes = derive_passphrase_key(pw, &salt);
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key_bytes));
        let nonce = Nonce::generate();
        let ct = cipher
            .encrypt(&nonce, plain.as_slice())
            .map_err(|_| "Backup encryption failed".to_string())?;
        out.extend_from_slice(&salt);
        out.extend_from_slice(nonce.as_slice());
        out.extend_from_slice(&ct);
    } else {
        out.push(b'V'); // local vault mode
        let blob = vault.encrypt_bytes(&plain)?;
        out.extend_from_slice(&blob);
    }

    let hash = sha256_bytes(&out);
    out.extend_from_slice(&hash);
    std::fs::write(path, &out).map_err(|e| format!("Failed writing backup file: {e}"))?;
    Ok(out.len())
}

pub fn read_encrypted_backup(
    path: &Path,
    vault: &Vault,
    passphrase: Option<&str>,
) -> Result<BackupPreview, String> {
    let raw = std::fs::read(path).map_err(|e| format!("Failed reading backup file: {e}"))?;
    if raw.len() < MAGIC_HEADER.len() + 1 + 32 || &raw[..MAGIC_HEADER.len()] != MAGIC_HEADER {
        return Err("Not a valid RustLink encrypted backup (.rlbak) file.".into());
    }
    let body_end = raw.len() - 32;
    let expected_hash = &raw[body_end..];
    if sha256_bytes(&raw[..body_end]) != expected_hash {
        return Err("Backup integrity check failed (file may be corrupted or modified).".into());
    }
    let mode = raw[MAGIC_HEADER.len()];
    let payload = &raw[MAGIC_HEADER.len() + 1..body_end];

    let plain = match mode {
        b'P' => {
            if payload.len() < 16 + 12 + 16 {
                return Err("Passphrase backup payload is truncated.".into());
            }
            let pw = passphrase
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "This backup is protected with a passphrase. Enter it to preview/restore.".to_string())?;
            let mut salt = [0u8; 16];
            salt.copy_from_slice(&payload[..16]);
            let nonce = Nonce::try_from(&payload[16..28])
                .map_err(|_| "Invalid backup nonce".to_string())?;
            let ct = &payload[28..];
            let key_bytes = derive_passphrase_key(pw, &salt);
            let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key_bytes));
            cipher
                .decrypt(&nonce, ct)
                .map_err(|_| "Incorrect passphrase or corrupted backup.".to_string())?
        }
        b'V' => vault
            .decrypt_bytes(payload)
            .map_err(|_| "This local backup was encrypted with a different Windows user or vault key.".to_string())?,
        _ => return Err("Unsupported backup encryption mode.".into()),
    };

    let bundle: BackupBundle =
        serde_json::from_slice(&plain).map_err(|e| format!("Invalid backup JSON: {e}"))?;
    Ok(bundle.preview())
}

fn csv_cell(s: &str) -> String {
    let escaped = s.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Exports portable plaintext files (`contacts.vcf`, `messages.json`, `messages.csv`, `calls.csv`, `apps.csv`).
pub fn export_portable_bundle(dir: &Path, data: &AppData) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Failed creating export directory: {e}"))?;
    let mut written = Vec::new();

    // 1. contacts.vcf (vCard 3.0)
    let mut vcf = String::new();
    for c in &data.contacts {
        vcf.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        let safe_n = c.name.replace(['\r', '\n', ';'], " ");
        vcf.push_str(&format!("FN:{safe_n}\r\nN:;{safe_n};;;\r\n"));
        for (label, num) in &c.phone_numbers {
            let safe_lbl = label.replace(['\r', '\n', ':', ';'], "").to_ascii_uppercase();
            let vtype = if safe_lbl.is_empty() { "CELL" } else { safe_lbl.as_str() };
            vcf.push_str(&format!("TEL;TYPE={vtype}:{}\r\n", num.replace(['\r', '\n'], "")));
        }
        if let Some(ref em) = c.email
            && !em.trim().is_empty()
        {
            vcf.push_str(&format!("EMAIL:{}\r\n", em.replace(['\r', '\n'], "")));
        }
        if let Some(ref org) = c.company
            && !org.trim().is_empty()
        {
            vcf.push_str(&format!("ORG:{}\r\n", org.replace(['\r', '\n'], "")));
        }
        vcf.push_str("END:VCARD\r\n");
    }
    let vcf_path = dir.join("contacts.vcf");
    std::fs::write(&vcf_path, vcf).map_err(|e| format!("contacts.vcf write failed: {e}"))?;
    written.push(vcf_path);

    // 2. messages.json
    let msg_json_path = dir.join("messages.json");
    let msg_json = serde_json::to_string_pretty(&data.threads)
        .map_err(|e| format!("messages.json serialize failed: {e}"))?;
    std::fs::write(&msg_json_path, msg_json).map_err(|e| format!("messages.json write failed: {e}"))?;
    written.push(msg_json_path);

    // 3. messages.csv
    let mut mcsv = String::from("thread,phone_number,timestamp,sender,from_me,body\r\n");
    for t in &data.threads {
        for m in &t.messages {
            mcsv.push_str(&format!(
                "{},{},{},{},{},{}\r\n",
                csv_cell(&t.title),
                csv_cell(&t.phone_number),
                csv_cell(&m.timestamp.to_rfc3339()),
                csv_cell(&m.sender),
                if m.from_me { "true" } else { "false" },
                csv_cell(&m.body),
            ));
        }
    }
    let mcsv_path = dir.join("messages.csv");
    std::fs::write(&mcsv_path, mcsv).map_err(|e| format!("messages.csv write failed: {e}"))?;
    written.push(mcsv_path);

    // 4. calls.csv
    let mut ccsv = String::from("name,number,direction,timestamp,duration_secs\r\n");
    for c in &data.calls {
        ccsv.push_str(&format!(
            "{},{},{},{},{}\r\n",
            csv_cell(&c.name),
            csv_cell(&c.number),
            csv_cell(&format!("{:?}", c.direction)),
            csv_cell(&c.timestamp.to_rfc3339()),
            c.duration_secs,
        ));
    }
    let ccsv_path = dir.join("calls.csv");
    std::fs::write(&ccsv_path, ccsv).map_err(|e| format!("calls.csv write failed: {e}"))?;
    written.push(ccsv_path);

    // 5. apps.csv
    let mut acsv = String::from("name,package_name,category,favorite\r\n");
    for a in &data.apps {
        acsv.push_str(&format!(
            "{},{},{},{}\r\n",
            csv_cell(&a.name),
            csv_cell(&a.package_name),
            csv_cell(&a.category),
            if a.favorite { "true" } else { "false" },
        ));
    }
    let acsv_path = dir.join("apps.csv");
    std::fs::write(&acsv_path, acsv).map_err(|e| format!("apps.csv write failed: {e}"))?;
    written.push(acsv_path);

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_roundtrip_vault_and_passphrase_and_tamper_detection() {
        let vault = Vault::from_raw_key([42u8; 32]);
        let data = AppData::with_sample_data();
        let tmp = std::env::temp_dir().join(format!("rlbak_test_{}", uuid::Uuid::new_v4().simple()));
        let vault_bak = tmp.join("vault.rlbak");
        let pw_bak = tmp.join("pw.rlbak");

        write_encrypted_backup(&vault_bak, &data, &vault, None).expect("vault backup ok");
        let pv = read_encrypted_backup(&vault_bak, &vault, None).expect("vault restore ok");
        assert_eq!(pv.contacts_count, data.contacts.len());
        assert_eq!(pv.threads_count, data.threads.len());

        write_encrypted_backup(&pw_bak, &data, &vault, Some("correct horse battery")).expect("pw backup ok");
        assert!(read_encrypted_backup(&pw_bak, &vault, Some("wrong")).is_err());
        let pv2 = read_encrypted_backup(&pw_bak, &vault, Some("correct horse battery")).expect("pw restore ok");
        assert_eq!(pv2.calls_count, data.calls.len());

        // Tamper test
        let mut tampered = std::fs::read(&pw_bak).unwrap();
        let idx = tampered.len() / 2;
        tampered[idx] ^= 0xFF;
        std::fs::write(&pw_bak, tampered).unwrap();
        assert!(read_encrypted_backup(&pw_bak, &vault, Some("correct horse battery")).is_err());

        let exported = export_portable_bundle(&tmp.join("export"), &data).expect("export ok");
        assert_eq!(exported.len(), 5);
        let vcf = std::fs::read_to_string(tmp.join("export").join("contacts.vcf")).unwrap();
        assert!(vcf.contains("BEGIN:VCARD"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
