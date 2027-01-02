//! Tiny safe wrapper around the platform credential backend.
//!
//! rs-shell keeps SSH passwords/private-key passphrases and the model API key
//! in a separate local `secrets.json`. Each value is encrypted with the
//! current OS user's credential store before it is written, so the file only
//! contains an opaque token that the same user can decrypt. Other apps cannot
//! use the data by simply copying the JSON file.
//!
//! - Windows: `CryptProtectData` (DPAPI, current-user scope).
//! - macOS: Keychain generic password (`SecItem`).
//! - Linux: AES-256-GCM with a random per-user key file (`credentials.key`,
//!   mode `0600`) in the config directory; see the Linux backend for the
//!   trade-off against the Secret Service API.
//! - Other: not supported (returns a friendly error).

/// Encrypt bytes with the current Windows user's DPAPI key.
pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    protect_impl(plaintext)
}

/// Decrypt bytes previously returned by [`protect`] for the current user.
pub fn unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    unprotect_impl(ciphertext)
}

/// Remove the platform credential item for a token (macOS Keychain only).
/// No-op on platforms without a per-item credential store.
pub fn delete(token: &[u8]) -> Result<(), String> {
    delete_impl(token)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    fn from_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // DPAPI allocated this buffer; ownership comes back to us through
        // LocalFree after the copy.
        let bytes =
            unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec() };
        unsafe {
            LocalFree(blob.pbData as *mut c_void);
        }
        bytes
    }

    pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
        if plaintext.is_empty() {
            return Ok(Vec::new());
        }
        let input = blob(plaintext);
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(format!(
                "Windows DPAPI 加密失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(from_blob(output))
    }

    pub fn unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        if ciphertext.is_empty() {
            return Ok(Vec::new());
        }
        let input = blob(ciphertext);
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(format!(
                "Windows DPAPI 解密失败（密钥不属于当前 Windows 用户或文件损坏）：{}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(from_blob(output))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    use uuid::Uuid;

    const SERVICE: &str = "io.rs-shell.credentials";

    pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
        if plaintext.is_empty() {
            return Ok(Vec::new());
        }
        // A cryptographically random, opaque token. It carries no information
        // about the plaintext (no unsalted hash), so the `secrets.json` blob is
        // useless to an attacker without access to this user's Keychain.
        let token = Uuid::new_v4().to_string();
        set_generic_password(SERVICE, &token, plaintext)
            .map_err(|error| format!("macOS Keychain 加密失败：{error}"))?;
        Ok(token.into_bytes())
    }

    pub fn unprotect(token: &[u8]) -> Result<Vec<u8>, String> {
        if token.is_empty() {
            return Ok(Vec::new());
        }
        let account =
            std::str::from_utf8(token).map_err(|_| "macOS Keychain 凭据令牌无效".to_string())?;
        get_generic_password(SERVICE, account)
            .map_err(|error| format!("macOS Keychain 解密失败：{error}"))
    }

    /// Remove the Keychain item for a token. Best-effort: a missing item is
    /// ignored so callers can clean up stale tokens without worrying about
    /// whether the item still exists.
    pub fn delete(token: &[u8]) -> Result<(), String> {
        if token.is_empty() {
            return Ok(());
        }
        let account =
            std::str::from_utf8(token).map_err(|_| "macOS Keychain 凭据令牌无效".to_string())?;
        let _ = delete_generic_password(SERVICE, account);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod imp {
    //! Linux backend: AES-256-GCM with a per-user random key file.
    //!
    //! Trade-off vs. the Secret Service API (gnome-keyring / KWallet over
    //! D-Bus): Secret Service needs a running session bus + keyring daemon,
    //! which headless servers, containers and CI do not have, and pulls in a
    //! D-Bus stack. A `0600` key file next to the config works everywhere and
    //! keeps `secrets.json` ciphertext-only, at the cost that anyone who can
    //! read both files as this user can decrypt — the same trust boundary as
    //! an unlocked desktop keyring. `aes-gcm` is already in the workspace
    //! dependency tree (via russh), so this adds no new crate.

    use aes_gcm::aead::{Aead, Generate, Key, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// Blob layout: magic + 12-byte nonce + AES-GCM ciphertext (incl. tag).
    const MAGIC: &[u8; 4] = b"RSL1";
    const KEY_LEN: usize = 32;
    const NONCE_LEN: usize = 12;

    /// Serializes first-use key creation so two threads cannot race to
    /// generate different keys and overwrite each other.
    static KEY_LOCK: Mutex<()> = Mutex::new(());

    /// Same directory resolution as `core::config::default_config_path`:
    /// `RS_SHELL_CONFIG_DIR` wins, then `~/.config/rs-shell`, with the legacy
    /// `RS-shell` directory honoured when it already holds a config.
    fn key_path() -> Result<PathBuf, String> {
        if let Ok(dir) = std::env::var("RS_SHELL_CONFIG_DIR") {
            let dir = dir.trim();
            if !dir.is_empty() {
                return Ok(PathBuf::from(dir).join("credentials.key"));
            }
        }
        let base = dirs::config_dir()
            .ok_or_else(|| "无法确定 Linux 配置目录（HOME 未设置）".to_string())?;
        let preferred = base.join("rs-shell");
        let legacy = base.join("RS-shell");
        let dir = if !preferred.join("config.json").exists() && legacy.join("config.json").exists()
        {
            legacy
        } else {
            preferred
        };
        Ok(dir.join("credentials.key"))
    }

    fn read_key(path: &PathBuf) -> Result<Option<[u8; KEY_LEN]>, String> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let key: [u8; KEY_LEN] = bytes.try_into().map_err(|_| {
                    format!(
                        "Linux 凭据密钥文件损坏（长度应为 {KEY_LEN} 字节）：{}",
                        path.display()
                    )
                })?;
                // Tighten permissions if some earlier version or a manual
                // copy left the key group/world-readable.
                if let Ok(meta) = std::fs::metadata(path) {
                    if meta.permissions().mode() & 0o077 != 0 {
                        let _ =
                            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
                    }
                }
                Ok(Some(key))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!(
                "读取 Linux 凭据密钥文件失败 {}：{error}",
                path.display()
            )),
        }
    }

    fn load_or_create_key() -> Result<[u8; KEY_LEN], String> {
        let path = key_path()?;
        if let Some(key) = read_key(&path)? {
            return Ok(key);
        }
        let _guard = KEY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Re-check under the lock: another thread may have created it.
        if let Some(key) = read_key(&path)? {
            return Ok(key);
        }
        if let Some(parent) = path.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(|error| {
                    format!("创建 Linux 凭据目录失败 {}：{error}", parent.display())
                })?;
        }
        let key = Key::<Aes256Gcm>::generate();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|error| format!("创建 Linux 凭据密钥文件失败 {}：{error}", path.display()))?;
        file.write_all(&key)
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("写入 Linux 凭据密钥文件失败 {}：{error}", path.display()))?;
        let mut bytes = [0u8; KEY_LEN];
        bytes.copy_from_slice(&key);
        Ok(bytes)
    }

    pub fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
        if plaintext.is_empty() {
            return Ok(Vec::new());
        }
        let key = load_or_create_key()?;
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
        let nonce = Nonce::generate();
        let ciphertext = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| "Linux 凭据加密失败".to_string())?;
        let mut blob = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ciphertext.len());
        blob.extend_from_slice(MAGIC);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ciphertext);
        Ok(blob)
    }

    pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
        if blob.is_empty() {
            return Ok(Vec::new());
        }
        if blob.len() <= MAGIC.len() + NONCE_LEN || &blob[..MAGIC.len()] != MAGIC {
            return Err("Linux 凭据数据格式无效（可能来自其他平台或已损坏）".into());
        }
        let key = load_or_create_key()?;
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key));
        let nonce = Nonce::try_from(&blob[MAGIC.len()..MAGIC.len() + NONCE_LEN])
            .map_err(|_| "Linux 凭据数据格式无效".to_string())?;
        cipher
            .decrypt(&nonce, &blob[MAGIC.len() + NONCE_LEN..])
            .map_err(|_| {
                "Linux 凭据解密失败（密钥文件与 secrets.json 不匹配或数据损坏）".to_string()
            })
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn protect_impl(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据加密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件".into())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn protect_impl(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    imp::protect(plaintext)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn unprotect_impl(_ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据解密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件".into())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn unprotect_impl(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    imp::unprotect(ciphertext)
}

#[cfg(target_os = "macos")]
fn delete_impl(token: &[u8]) -> Result<(), String> {
    imp::delete(token)
}

#[cfg(not(target_os = "macos"))]
fn delete_impl(_token: &[u8]) -> Result<(), String> {
    Ok(())
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    #[test]
    fn platform_backend_roundtrips_a_secret() {
        // Keep the Linux key file out of the real user config directory.
        #[cfg(target_os = "linux")]
        std::env::set_var(
            "RS_SHELL_CONFIG_DIR",
            std::env::temp_dir().join(format!("rs-shell-dpapi-test-{}", std::process::id())),
        );
        let cipher = super::protect(b"local-test-password").unwrap();
        assert_ne!(cipher, b"local-test-password");
        assert_eq!(super::unprotect(&cipher).unwrap(), b"local-test-password");
    }
}
