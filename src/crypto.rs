use aes_gcm::{
    aead::{Aead, Generate, Key, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};
use rustls_pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::fs;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use zeroize::ZeroizeOnDrop;

const ENC_PREFIX: &str = "v1:";

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

pub fn format_fingerprint(der: &[u8]) -> String {
    let digest = sha256_bytes(der);
    digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn constant_time_eq_str(a: &str, b: &str) -> bool {
    let ha = sha256_bytes(a.as_bytes());
    let hb = sha256_bytes(b.as_bytes());
    bool::from(ha.ct_eq(&hb))
}

pub fn random_token_hex() -> String {
    let k = Key::<Aes256Gcm>::generate();
    hex::encode(k.as_slice())
}

pub fn random_pin_6() -> String {
    let k = Key::<Aes256Gcm>::generate();
    let bytes = k.as_slice();
    let val = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
    format!("{val:06}")
}

/// AES-256-GCM vault whose 256-bit master key is wrapped with Windows DPAPI on disk.
#[derive(ZeroizeOnDrop)]
pub struct Vault {
    key_bytes: [u8; 32],
}

impl Vault {
    pub fn from_raw_key(key_bytes: [u8; 32]) -> Self {
        Self { key_bytes }
    }

    pub fn load_or_create(key_path: &Path) -> Result<(Self, bool), String> {
        if key_path.exists() {
            let wrapped = fs::read(key_path)
                .map_err(|e| format!("Failed reading DPAPI vault key: {e}"))?;
            let raw = dpapi_unprotect(&wrapped)?;
            if raw.len() != 32 {
                return Err("Vault key has invalid length.".into());
            }
            let mut key_bytes = [0u8; 32];
            key_bytes.copy_from_slice(&raw);
            return Ok((Self { key_bytes }, false));
        }
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating vault key directory: {e}"))?;
        }
        let generated = Key::<Aes256Gcm>::generate();
        let mut key_bytes = [0u8; 32];
        key_bytes.copy_from_slice(generated.as_slice());
        let wrapped = dpapi_protect(&key_bytes)?;
        fs::write(key_path, wrapped)
            .map_err(|e| format!("Failed saving DPAPI vault key: {e}"))?;
        Ok((Self { key_bytes }, true))
    }

    pub fn encrypt_bytes(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let key = Key::<Aes256Gcm>::from(self.key_bytes);
        let cipher = Aes256Gcm::new(&key);
        let nonce = Nonce::generate();
        let ct = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| "AES-256-GCM encryption failed".to_string())?;
        let mut out = Vec::with_capacity(12 + ct.len());
        out.extend_from_slice(nonce.as_slice());
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn decrypt_bytes(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        if data.len() < 12 + 16 {
            return Err("Encrypted payload is truncated.".into());
        }
        let key = Key::<Aes256Gcm>::from(self.key_bytes);
        let cipher = Aes256Gcm::new(&key);
        let nonce = Nonce::try_from(&data[..12])
            .map_err(|_| "Invalid AES-256-GCM nonce length".to_string())?;
        cipher
            .decrypt(&nonce, &data[12..])
            .map_err(|_| "AES-256-GCM decryption/authentication failed (data tampered or wrong key)".to_string())
    }

    pub fn encrypt_str(&self, plaintext: &str) -> Result<String, String> {
        let blob = self.encrypt_bytes(plaintext.as_bytes())?;
        Ok(format!("{ENC_PREFIX}{}", B64.encode(blob)))
    }

    pub fn decrypt_str(&self, stored: &str) -> Result<String, String> {
        let Some(b64) = stored.strip_prefix(ENC_PREFIX) else {
            return Err("Missing encryption envelope prefix.".into());
        };
        let blob = B64
            .decode(b64)
            .map_err(|e| format!("Invalid base64 ciphertext: {e}"))?;
        let pt = self.decrypt_bytes(&blob)?;
        String::from_utf8(pt).map_err(|e| format!("Decrypted payload is not UTF-8: {e}"))
    }
}

#[allow(dead_code)]
#[derive(Clone)]
pub struct TlsIdentity {
    pub server_config: Arc<rustls::ServerConfig>,
    pub fingerprint_colon: String,
    pub fingerprint_hex: String,
    pub san_ips: Vec<String>,
    pub cert_path: std::path::PathBuf,
    pub key_path: std::path::PathBuf,
}

impl TlsIdentity {
    pub fn load_or_create(
        tls_dir: &Path,
        san_ips: &[String],
        regen_on_missing_sans: bool,
        vault: &Vault,
    ) -> Result<Self, String> {
        fs::create_dir_all(tls_dir).map_err(|e| format!("Failed creating TLS dir: {e}"))?;
        let cert_path = tls_dir.join("server_cert.pem");
        let key_path = tls_dir.join("server_key.enc");
        let sans_path = tls_dir.join("san_ips.json");

        if cert_path.exists() && key_path.exists() {
            if let Ok(id) = Self::try_load(&cert_path, &key_path, &sans_path, vault) {
                if !regen_on_missing_sans || id.covers_ips(san_ips) {
                    return Ok(id);
                }
            }
        }
        Self::generate_and_save(&cert_path, &key_path, &sans_path, san_ips, vault)
    }

    pub fn rotate(tls_dir: &Path, san_ips: &[String], vault: &Vault) -> Result<Self, String> {
        fs::create_dir_all(tls_dir).map_err(|e| format!("Failed creating TLS dir: {e}"))?;
        let cert_path = tls_dir.join("server_cert.pem");
        let key_path = tls_dir.join("server_key.enc");
        let sans_path = tls_dir.join("san_ips.json");
        Self::generate_and_save(&cert_path, &key_path, &sans_path, san_ips, vault)
    }

    pub fn covers_ips(&self, required: &[String]) -> bool {
        required.iter().all(|ip| {
            ip.parse::<IpAddr>().is_err() || self.san_ips.iter().any(|s| s == ip)
        })
    }

    fn try_load(
        cert_path: &Path,
        key_path: &Path,
        sans_path: &Path,
        vault: &Vault,
    ) -> Result<Self, String> {
        let cert_pem = fs::read(cert_path).map_err(|e| e.to_string())?;
        let enc_key = fs::read(key_path).map_err(|e| e.to_string())?;
        let key_pem = vault.decrypt_bytes(&enc_key)?;
        let san_ips: Vec<String> = fs::read_to_string(sans_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self::build_from_pem(&cert_pem, &key_pem, san_ips, cert_path, key_path)
    }

    fn generate_and_save(
        cert_path: &Path,
        key_path: &Path,
        sans_path: &Path,
        san_ips: &[String],
        vault: &Vault,
    ) -> Result<Self, String> {
        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "RustLink Local Companion");
        dn.push(DnType::OrganizationName, "RustLink");
        params.distinguished_name = dn;

        let mut unique_ips: Vec<String> = Vec::new();
        let mut sans = vec![
            SanType::DnsName("localhost".try_into().map_err(|e| format!("{e}"))?),
            SanType::IpAddress(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        ];
        for raw_ip in san_ips {
            if let Ok(ip) = raw_ip.parse::<IpAddr>() {
                let norm = ip.to_string();
                if norm != "127.0.0.1" && !unique_ips.contains(&norm) {
                    unique_ips.push(norm);
                    sans.push(SanType::IpAddress(ip));
                }
            }
        }
        unique_ips.sort();
        params.subject_alt_names = sans;

        let key_pair = KeyPair::generate().map_err(|e| format!("KeyPair generate failed: {e}"))?;
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| format!("Self-signed cert failed: {e}"))?;
        let cert_pem = cert.pem();
        let key_pem = key_pair.serialize_pem();

        fs::write(cert_path, cert_pem.as_bytes())
            .map_err(|e| format!("Failed writing cert PEM: {e}"))?;
        let enc_key = vault.encrypt_bytes(key_pem.as_bytes())?;
        fs::write(key_path, enc_key)
            .map_err(|e| format!("Failed writing encrypted private key: {e}"))?;
        let _ = fs::write(
            sans_path,
            serde_json::to_string(&unique_ips).unwrap_or_else(|_| "[]".into()),
        );

        Self::build_from_pem(cert_pem.as_bytes(), key_pem.as_bytes(), unique_ips, cert_path, key_path)
    }

    fn build_from_pem(
        cert_pem: &[u8],
        key_pem: &[u8],
        san_ips: Vec<String>,
        cert_path: &Path,
        key_path: &Path,
    ) -> Result<Self, String> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let _ = rustls::crypto::CryptoProvider::install_default((*provider).clone());
        let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Invalid cert PEM: {e}"))?;
        let first = certs.first().ok_or("Empty certificate chain")?;
        let fingerprint_colon = format_fingerprint(first.as_ref());
        let fingerprint_hex = sha256_hex(first.as_ref());

        let key = PrivateKeyDer::from_pem_slice(key_pem)
            .map_err(|e| format!("Invalid private key PEM: {e}"))?;

        let mut cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("rustls protocol version config failed: {e}"))?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| format!("rustls ServerConfig failed: {e}"))?;
        cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

        Ok(Self {
            server_config: Arc::new(cfg),
            fingerprint_colon,
            fingerprint_hex,
            san_ips,
            cert_path: cert_path.to_path_buf(),
            key_path: key_path.to_path_buf(),
        })
    }
}

// --- Windows DPAPI wrapper (binds vault master key to the logged-in Windows user account) ---

#[cfg(target_os = "windows")]
#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[cfg(target_os = "windows")]
#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut core::ffi::c_void,
        p_prompt_struct: *mut core::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut core::ffi::c_void,
        p_prompt_struct: *mut core::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

#[cfg(target_os = "windows")]
fn dpapi_protect(input: &[u8]) -> Result<Vec<u8>, String> {
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    let mut in_copy = input.to_vec();
    let in_blob = DataBlob {
        cb_data: in_copy.len() as u32,
        pb_data: in_copy.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: core::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return Err("Windows DPAPI CryptProtectData failed.".into());
    }
    let slice = unsafe { core::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let out = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data as *mut core::ffi::c_void);
    }
    Ok(out)
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(input: &[u8]) -> Result<Vec<u8>, String> {
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    let mut in_copy = input.to_vec();
    let in_blob = DataBlob {
        cb_data: in_copy.len() as u32,
        pb_data: in_copy.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: core::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            core::ptr::null_mut(),
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return Err("Windows DPAPI CryptUnprotectData failed.".into());
    }
    let slice = unsafe { core::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let out = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data as *mut core::ffi::c_void);
    }
    Ok(out)
}

#[cfg(not(target_os = "windows"))]
fn dpapi_protect(input: &[u8]) -> Result<Vec<u8>, String> {
    Ok(input.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn dpapi_unprotect(input: &[u8]) -> Result<Vec<u8>, String> {
    Ok(input.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_roundtrip_and_tamper_detection() {
        let vault = Vault::from_raw_key([42u8; 32]);
        let ct = vault.encrypt_str("hello encrypted world").unwrap();
        assert!(ct.starts_with("v1:"));
        assert!(!ct.contains("hello"));
        let pt = vault.decrypt_str(&ct).unwrap();
        assert_eq!(pt, "hello encrypted world");

        // Flip a byte -> GCM auth tag must fail
        let mut raw = vault.encrypt_bytes(b"secret").unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        assert!(vault.decrypt_bytes(&raw).is_err());
    }

    #[test]
    fn dpapi_roundtrip() {
        let sample = b"rustlink-dpapi-test-32-byte-key!";
        let wrapped = dpapi_protect(sample).unwrap();
        let unwrapped = dpapi_unprotect(&wrapped).unwrap();
        assert_eq!(unwrapped.as_slice(), sample);
    }

    #[test]
    fn tls_identity_encrypts_private_key_and_rotates() {
        let dir = std::env::temp_dir().join(format!("rustlink_tls_test_{}", uuid::Uuid::new_v4().simple()));
        let vault = Vault::from_raw_key([11u8; 32]);
        let ips1 = vec!["192.168.1.10".to_string(), "100.72.10.5".to_string()];
        let id1 = TlsIdentity::load_or_create(&dir, &ips1, true, &vault).unwrap();
        let enc_key_bytes = fs::read(&id1.key_path).unwrap();
        let enc_lossy = String::from_utf8_lossy(&enc_key_bytes);
        assert!(!enc_lossy.contains("PRIVATE KEY"));
        assert!(id1.covers_ips(&ips1));
        assert!(!id1.covers_ips(&["10.0.0.5".to_string()]));

        // Reloading with covered IPs must preserve the exact same certificate fingerprint
        let id1_reloaded = TlsIdentity::load_or_create(&dir, &ips1, true, &vault).unwrap();
        assert_eq!(id1.fingerprint_colon, id1_reloaded.fingerprint_colon);

        // Reloading with a new IP when regen_on_missing_sans=true rotates to include the new SAN
        let ips2 = vec!["192.168.1.10".to_string(), "100.72.10.5".to_string(), "10.0.0.5".to_string()];
        let id2 = TlsIdentity::load_or_create(&dir, &ips2, true, &vault).unwrap();
        assert_ne!(id1.fingerprint_colon, id2.fingerprint_colon);
        assert!(id2.covers_ips(&ips2));

        // Explicit rotation must generate a new certificate fingerprint
        let id3 = TlsIdentity::rotate(&dir, &ips2, &vault).unwrap();
        assert_ne!(id2.fingerprint_colon, id3.fingerprint_colon);

        let _ = fs::remove_dir_all(&dir);
    }
}
