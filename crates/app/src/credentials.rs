//! Local credential vault.
//!
//! Plain passwords / API keys never go into `config.json`. They are encrypted
//! with the platform credential backend (Windows DPAPI, macOS Keychain, or
//! the Linux AES-256-GCM key file; all current-user scope) and written to
//! `secrets.json` as opaque `<prefix>:<hex>` blobs (`dpapi-v1:` on Windows,
//! `keychain-v1:` on macOS, `linux-v1:` on Linux).
//! The wire/export format also only carries these opaque blobs, never the
//! plaintext.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use rs_shell_core::config::UiLanguage;

use crate::i18n;

#[cfg(target_os = "macos")]
const PREFIX: &str = "keychain-v1:";
#[cfg(target_os = "linux")]
const PREFIX: &str = "linux-v1:";
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const PREFIX: &str = "dpapi-v1:";

/// Opaque blob prefix written into `secrets.json` for the current platform.
pub fn secret_prefix() -> &'static str {
    PREFIX
}

/// Export `protection` identifier describing the credential backend that
/// produced the stored blobs.
pub fn protection_label() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos-keychain-v1"
    }
    #[cfg(target_os = "linux")]
    {
        "linux-aes256gcm-keyfile-v1"
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        "windows-dpapi-current-user-v1"
    }
}

fn is_english() -> bool {
    i18n::language() == UiLanguage::En
}

/// Build an error message from a localized prefix and an untranslated
/// underlying error payload.
fn localized_error(
    english: bool,
    zh_prefix: &str,
    en_prefix: &str,
    error: impl std::fmt::Display,
) -> String {
    if english {
        format!("{en_prefix}{error}")
    } else {
        format!("{zh_prefix}{error}")
    }
}

/// Translate the platform credential-backend wrapper errors from
/// `rs_shell_dpapi` at the credential boundary, keeping the raw OS error
/// payload verbatim.
fn localize_dpapi_error(message: &str, english: bool) -> String {
    if !english {
        return message.to_string();
    }
    if let Some(rest) = message.strip_prefix("Windows DPAPI 加密失败：") {
        return format!("Windows DPAPI encryption failed: {rest}");
    }
    if let Some(rest) = message.strip_prefix("macOS Keychain 加密失败：") {
        return format!("macOS Keychain encryption failed: {rest}");
    }
    if let Some(rest) =
        message.strip_prefix("Windows DPAPI 解密失败（密钥不属于当前 Windows 用户或文件损坏）：")
    {
        return format!(
            "Windows DPAPI decryption failed (the key does not belong to the current Windows user, or the file is corrupted): {rest}"
        );
    }
    if let Some(rest) = message.strip_prefix("macOS Keychain 解密失败：") {
        return format!("macOS Keychain decryption failed: {rest}");
    }
    for (zh, en) in [
        ("Linux 凭据加密失败", "Linux credential encryption failed"),
        (
            "Linux 凭据解密失败（密钥文件与 secrets.json 不匹配或数据损坏）",
            "Linux credential decryption failed (the key file does not match secrets.json, or the data is corrupted)",
        ),
        (
            "Linux 凭据数据格式无效（可能来自其他平台或已损坏）",
            "Invalid Linux credential data (it may come from another platform or be corrupted)",
        ),
        ("Linux 凭据数据格式无效", "Invalid Linux credential data"),
    ] {
        if message == zh {
            return en.to_string();
        }
    }
    for (zh, en) in [
        (
            "读取 Linux 凭据密钥文件失败 ",
            "Could not read the Linux credential key file ",
        ),
        (
            "创建 Linux 凭据密钥文件失败 ",
            "Could not create the Linux credential key file ",
        ),
        (
            "写入 Linux 凭据密钥文件失败 ",
            "Could not write the Linux credential key file ",
        ),
        (
            "创建 Linux 凭据目录失败 ",
            "Could not create the Linux credential directory ",
        ),
        (
            "Linux 凭据密钥文件损坏（长度应为 32 字节）：",
            "The Linux credential key file is corrupted (it should be 32 bytes): ",
        ),
        (
            "无法确定 Linux 配置目录（HOME 未设置）",
            "Could not determine the Linux config directory (HOME is not set)",
        ),
    ] {
        if let Some(rest) = message.strip_prefix(zh) {
            return format!("{en}{rest}");
        }
    }
    match message {
        "凭据加密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件" => {
            "Credential encryption currently requires Windows DPAPI, macOS Keychain, or the Linux local key file".to_string()
        }
        "凭据解密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件" => {
            "Credential decryption currently requires Windows DPAPI, macOS Keychain, or the Linux local key file".to_string()
        }
        "macOS Keychain 凭据令牌无效" => "Invalid macOS Keychain credential token".to_string(),
        "macOS Keychain 中未找到该凭据（可能属于其他用户或已移除）" => {
            "Credential not found in the macOS Keychain (it may belong to another user or have been removed)".to_string()
        }
        _ => message.to_string(),
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(i18n::tr("加密凭据格式无效").into());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| i18n::tr("加密凭据格式无效").to_string())?;
        let low = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| i18n::tr("加密凭据格式无效").to_string())?;
        out.push(((high << 4) | low) as u8);
    }
    Ok(out)
}

pub fn encrypt_secret(plaintext: &str) -> Result<String, String> {
    let cipher = rs_shell_dpapi::protect(plaintext.as_bytes())
        .map_err(|error| localize_dpapi_error(&error, is_english()))?;
    Ok(format!("{PREFIX}{}", hex_encode(&cipher)))
}

pub fn decrypt_secret(stored: &str) -> Result<String, String> {
    let hex = stored
        .strip_prefix(PREFIX)
        .ok_or_else(|| i18n::tr("不支持的加密凭据格式").to_string())?;
    let bytes = hex_decode(hex)?;
    let plain = rs_shell_dpapi::unprotect(&bytes)
        .map_err(|error| localize_dpapi_error(&error, is_english()))?;
    String::from_utf8(plain).map_err(|_| i18n::tr("加密凭据解密后不是有效文本").to_string())
}

/// Best-effort removal of a previous platform credential item before it is
/// overwritten. Only meaningful on macOS (each token is a separate Keychain
/// item); on Windows the blob itself is the ciphertext and needs no cleanup.
#[cfg(target_os = "macos")]
fn cleanup_stored_secret(stored: &str) {
    let Some(hex) = stored.strip_prefix(PREFIX) else {
        return;
    };
    if let Ok(token) = hex_decode(hex) {
        let _ = rs_shell_dpapi::delete(&token);
    }
}

#[cfg(not(target_os = "macos"))]
fn cleanup_stored_secret(_stored: &str) {}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredProfileSecret {
    pub password: Option<String>,
    pub passphrase: Option<String>,
}

impl StoredProfileSecret {
    pub fn is_empty(&self) -> bool {
        self.password.is_none() && self.passphrase.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretStore {
    pub version: u32,
    pub profiles: BTreeMap<String, StoredProfileSecret>,
    /// Platform-encrypted model provider API key (`<prefix>:<hex>`).
    pub api_key: Option<String>,
    /// Per-provider encrypted API keys, keyed by provider id. `api_key` above
    /// remains the legacy/active-key slot for older configs.
    #[serde(default)]
    pub provider_api_keys: BTreeMap<String, String>,
    /// Per-API-connector encrypted credentials (bearer token / basic
    /// password), keyed by connector id. Plaintext never enters config.
    #[serde(default)]
    pub connector_api_secrets: BTreeMap<String, String>,
}

impl Default for SecretStore {
    fn default() -> Self {
        Self {
            version: 1,
            profiles: BTreeMap::new(),
            api_key: None,
            provider_api_keys: BTreeMap::new(),
            connector_api_secrets: BTreeMap::new(),
        }
    }
}

impl SecretStore {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut store: Self = serde_json::from_str(&text).unwrap_or_else(|error| {
            let message = if is_english() {
                format!(
                    "Ignoring unparseable credential store {}: {error}",
                    path.display()
                )
            } else {
                format!("忽略无法解析的凭据库 {}：{error}", path.display())
            };
            eprintln!("{message}");
            Self::default()
        });
        if store.version == 0 {
            store.version = 1;
        }
        store
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                localized_error(
                    is_english(),
                    "创建凭据目录失败：",
                    "Could not create the credential directory: ",
                    error,
                )
            })?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|error| {
            localized_error(
                is_english(),
                "序列化凭据库失败：",
                "Could not serialize the credential store: ",
                error,
            )
        })?;
        std::fs::write(path, text).map_err(|error| {
            localized_error(
                is_english(),
                "写入凭据库失败：",
                "Could not write the credential store: ",
                error,
            )
        })?;
        // Ciphertext only, but keep it owner-only on Unix anyway (Linux key
        // file sits in the same directory with 0600).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn password_for(&self, profile_id: &str) -> Result<Option<String>, String> {
        let Some(stored) = self.profiles.get(profile_id) else {
            return Ok(None);
        };
        let Some(blob) = stored.password.as_deref() else {
            return Ok(None);
        };
        decrypt_secret(blob).map(Some)
    }

    pub fn passphrase_for(&self, profile_id: &str) -> Result<Option<String>, String> {
        let Some(stored) = self.profiles.get(profile_id) else {
            return Ok(None);
        };
        let Some(blob) = stored.passphrase.as_deref() else {
            return Ok(None);
        };
        decrypt_secret(blob).map(Some)
    }

    fn set_profile_secret(
        &mut self,
        profile_id: &str,
        password: Option<&str>,
        passphrase: Option<&str>,
    ) -> Result<(), String> {
        let entry = self.profiles.entry(profile_id.to_string()).or_default();
        if let Some(password) = password {
            if let Some(old) = &entry.password {
                cleanup_stored_secret(old);
            }
            entry.password = if password.is_empty() {
                None
            } else {
                Some(encrypt_secret(password)?)
            };
        }
        if let Some(passphrase) = passphrase {
            if let Some(old) = &entry.passphrase {
                cleanup_stored_secret(old);
            }
            entry.passphrase = if passphrase.is_empty() {
                None
            } else {
                Some(encrypt_secret(passphrase)?)
            };
        }
        if entry.is_empty() {
            self.profiles.remove(profile_id);
        }
        Ok(())
    }

    pub fn store_profile_password(
        &mut self,
        profile_id: &str,
        password: Option<&str>,
    ) -> Result<(), String> {
        self.set_profile_secret(profile_id, password, None)
    }

    pub fn store_profile_passphrase(
        &mut self,
        profile_id: &str,
        passphrase: Option<&str>,
    ) -> Result<(), String> {
        self.set_profile_secret(profile_id, None, passphrase)
    }

    /// Replace both profile credentials together. Passing `Some("")` clears
    /// the corresponding entry, so saving a connection from the editor can
    /// remove a credential the user deliberately erased.
    pub fn store_profile_credentials(
        &mut self,
        profile_id: &str,
        password: Option<&str>,
        passphrase: Option<&str>,
    ) -> Result<(), String> {
        self.set_profile_secret(profile_id, password, passphrase)
    }

    pub fn remove_profile(&mut self, profile_id: &str) -> bool {
        let Some(secret) = self.profiles.remove(profile_id) else {
            return false;
        };
        if let Some(password) = &secret.password {
            cleanup_stored_secret(password);
        }
        if let Some(passphrase) = &secret.passphrase {
            cleanup_stored_secret(passphrase);
        }
        true
    }

    pub fn api_key(&self) -> Result<Option<String>, String> {
        let Some(blob) = self.api_key.as_deref() else {
            return Ok(None);
        };
        decrypt_secret(blob).map(Some)
    }

    pub fn store_api_key(&mut self, api_key: &str) -> Result<(), String> {
        if let Some(old) = &self.api_key {
            cleanup_stored_secret(old);
        }
        self.api_key = if api_key.trim().is_empty() {
            None
        } else {
            Some(encrypt_secret(api_key.trim())?)
        };
        Ok(())
    }

    pub fn provider_api_key(&self, provider_id: &str) -> Result<Option<String>, String> {
        let Some(blob) = self.provider_api_keys.get(provider_id) else {
            return Ok(None);
        };
        decrypt_secret(blob).map(Some)
    }

    pub fn store_provider_api_key(
        &mut self,
        provider_id: &str,
        api_key: &str,
    ) -> Result<(), String> {
        if provider_id.trim().is_empty() {
            return Ok(());
        }
        if let Some(old) = self.provider_api_keys.get(provider_id) {
            cleanup_stored_secret(old);
        }
        if api_key.trim().is_empty() {
            self.provider_api_keys.remove(provider_id);
        } else {
            self.provider_api_keys
                .insert(provider_id.to_string(), encrypt_secret(api_key.trim())?);
        }
        Ok(())
    }

    pub fn connector_api_secret(&self, connector_id: &str) -> Result<Option<String>, String> {
        let Some(blob) = self.connector_api_secrets.get(connector_id) else {
            return Ok(None);
        };
        decrypt_secret(blob).map(Some)
    }

    pub fn has_connector_api_secret(&self, connector_id: &str) -> bool {
        self.connector_api_secrets.contains_key(connector_id)
    }

    pub fn store_connector_api_secret(
        &mut self,
        connector_id: &str,
        secret: &str,
    ) -> Result<(), String> {
        if connector_id.trim().is_empty() {
            return Ok(());
        }
        if let Some(old) = self.connector_api_secrets.get(connector_id) {
            cleanup_stored_secret(old);
        }
        if secret.is_empty() {
            self.connector_api_secrets.remove(connector_id);
        } else {
            self.connector_api_secrets
                .insert(connector_id.to_string(), encrypt_secret(secret)?);
        }
        Ok(())
    }

    pub fn remove_connector_api_secret(&mut self, connector_id: &str) {
        if let Some(old) = self.connector_api_secrets.remove(connector_id) {
            cleanup_stored_secret(&old);
        }
    }

    pub fn remove_provider_api_key(&mut self, provider_id: &str) {
        if let Some(old) = self.provider_api_keys.remove(provider_id) {
            cleanup_stored_secret(&old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_store_encrypts_roundtrips_and_removes_credentials() {
        let mut store = SecretStore::default();
        let key = "unit-test-api-key-123";
        store.store_api_key(key).unwrap();
        let cipher = store.api_key.as_deref().unwrap();
        assert!(cipher.starts_with(PREFIX));
        assert!(!cipher.contains(key));
        assert_eq!(store.api_key().unwrap().as_deref(), Some(key));

        store
            .store_profile_password("profile-1", Some("unit-test-password"))
            .unwrap();
        store
            .store_profile_passphrase("profile-1", Some("unit-test-passphrase"))
            .unwrap();
        let json = serde_json::to_string(&store).unwrap();
        assert!(!json.contains("unit-test-password"));
        assert!(!json.contains("unit-test-passphrase"));
        let loaded: SecretStore = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.password_for("profile-1").unwrap().as_deref(),
            Some("unit-test-password")
        );
        assert_eq!(
            loaded.passphrase_for("profile-1").unwrap().as_deref(),
            Some("unit-test-passphrase")
        );

        store.store_profile_password("profile-1", Some("")).unwrap();
        assert!(store.password_for("profile-1").unwrap().is_none());
        assert_eq!(
            store.passphrase_for("profile-1").unwrap().as_deref(),
            Some("unit-test-passphrase")
        );
        assert!(store.remove_profile("profile-1"));
        assert!(!store.profiles.contains_key("profile-1"));
        store.store_api_key("").unwrap();
        assert!(store.api_key().unwrap().is_none());
    }

    #[test]
    fn provider_api_keys_are_isolated_and_roundtrip() {
        let mut store = SecretStore::default();
        store
            .store_provider_api_key("deepseek", "sk-deepseek")
            .unwrap();
        store.store_provider_api_key("glm", "sk-glm").unwrap();
        assert_eq!(
            store.provider_api_key("deepseek").unwrap().as_deref(),
            Some("sk-deepseek")
        );
        assert_eq!(
            store.provider_api_key("glm").unwrap().as_deref(),
            Some("sk-glm")
        );
        // Writing one provider's key never touches another or the legacy slot.
        store
            .store_provider_api_key("deepseek", "sk-deepseek-2")
            .unwrap();
        assert_eq!(
            store.provider_api_key("glm").unwrap().as_deref(),
            Some("sk-glm")
        );
        assert!(store.api_key().unwrap().is_none());
        let json = serde_json::to_string(&store).unwrap();
        assert!(!json.contains("sk-deepseek-2"));
        assert!(!json.contains("sk-glm"));
        let loaded: SecretStore = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.provider_api_key("deepseek").unwrap().as_deref(),
            Some("sk-deepseek-2")
        );
        assert_eq!(
            loaded.provider_api_key("glm").unwrap().as_deref(),
            Some("sk-glm")
        );
        store.store_provider_api_key("deepseek", "").unwrap();
        assert!(store.provider_api_key("deepseek").unwrap().is_none());
        assert!(!store.provider_api_keys.contains_key("deepseek"));
        store.remove_provider_api_key("glm");
        assert!(store.provider_api_key("glm").unwrap().is_none());
    }

    #[test]
    fn store_profile_credentials_replaces_both_slots_and_clears_on_empty() {
        let mut store = SecretStore::default();
        store
            .store_profile_credentials("profile-2", Some("unit-password"), Some("unit-passphrase"))
            .unwrap();
        assert_eq!(
            store.password_for("profile-2").unwrap().as_deref(),
            Some("unit-password")
        );
        assert_eq!(
            store.passphrase_for("profile-2").unwrap().as_deref(),
            Some("unit-passphrase")
        );

        store
            .store_profile_credentials("profile-2", Some(""), Some("new-passphrase"))
            .unwrap();
        assert!(store.password_for("profile-2").unwrap().is_none());
        assert_eq!(
            store.passphrase_for("profile-2").unwrap().as_deref(),
            Some("new-passphrase")
        );

        store
            .store_profile_credentials("profile-2", Some(""), Some(""))
            .unwrap();
        assert!(!store.profiles.contains_key("profile-2"));
    }

    #[test]
    fn malformed_credentials_report_errors_and_prefixes_are_localizable() {
        assert!(!hex_decode("zz").unwrap_err().is_empty());
        assert!(!hex_decode("abc").unwrap_err().is_empty());
        assert!(!decrypt_secret("plain-text").unwrap_err().is_empty());
        assert!(!decrypt_secret(&format!("{PREFIX}zz"))
            .unwrap_err()
            .is_empty());

        assert_eq!(
            localized_error(
                true,
                "写入凭据库失败：",
                "Could not write the credential store: ",
                "disk full"
            ),
            "Could not write the credential store: disk full"
        );
        assert_eq!(
            localized_error(
                false,
                "写入凭据库失败：",
                "Could not write the credential store: ",
                "disk full"
            ),
            "写入凭据库失败：disk full"
        );
    }

    #[test]
    fn dpapi_errors_are_localized_at_the_credential_boundary() {
        assert_eq!(
            localize_dpapi_error("Windows DPAPI 加密失败：Access is denied.", true),
            "Windows DPAPI encryption failed: Access is denied."
        );
        assert_eq!(
            localize_dpapi_error(
                "Windows DPAPI 解密失败（密钥不属于当前 Windows 用户或文件损坏）：Access is denied.",
                true
            ),
            "Windows DPAPI decryption failed (the key does not belong to the current Windows user, or the file is corrupted): Access is denied."
        );
        assert_eq!(
            localize_dpapi_error(
                "凭据加密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件",
                true
            ),
            "Credential encryption currently requires Windows DPAPI, macOS Keychain, or the Linux local key file"
        );
        assert_eq!(
            localize_dpapi_error(
                "凭据解密当前仅支持 Windows DPAPI、macOS Keychain 或 Linux 本地密钥文件",
                true
            ),
            "Credential decryption currently requires Windows DPAPI, macOS Keychain, or the Linux local key file"
        );
        assert_eq!(
            localize_dpapi_error(
                "Linux 凭据解密失败（密钥文件与 secrets.json 不匹配或数据损坏）",
                true
            ),
            "Linux credential decryption failed (the key file does not match secrets.json, or the data is corrupted)"
        );
        assert_eq!(
            localize_dpapi_error("macOS Keychain 加密失败：OSStatus -34018", true),
            "macOS Keychain encryption failed: OSStatus -34018"
        );
        assert_eq!(
            localize_dpapi_error(
                "macOS Keychain 中未找到该凭据（可能属于其他用户或已移除）",
                true
            ),
            "Credential not found in the macOS Keychain (it may belong to another user or have been removed)"
        );
        // Chinese mode keeps the original DPAPI messages untouched.
        assert_eq!(
            localize_dpapi_error("Windows DPAPI 加密失败：Access is denied.", false),
            "Windows DPAPI 加密失败：Access is denied."
        );
        assert_eq!(
            localize_dpapi_error("some other error", true),
            "some other error"
        );
    }
}
