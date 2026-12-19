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
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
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
        let bytes = unsafe {
            std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec()
        };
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
        let account = std::str::from_utf8(token)
            .map_err(|_| "macOS Keychain 凭据令牌无效".to_string())?;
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
        let account = std::str::from_utf8(token)
            .map_err(|_| "macOS Keychain 凭据令牌无效".to_string())?;
        let _ = delete_generic_password(SERVICE, account);
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn protect_impl(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据加密当前仅支持 Windows DPAPI 或 macOS Keychain".into())
}

#[cfg(any(windows, target_os = "macos"))]
fn protect_impl(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    imp::protect(plaintext)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn unprotect_impl(_ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    Err("凭据解密当前仅支持 Windows DPAPI 或 macOS Keychain".into())
}

#[cfg(any(windows, target_os = "macos"))]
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

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn dpapi_roundtrips_a_secret() {
        let cipher = super::protect(b"local-test-password").unwrap();
        assert_ne!(cipher, b"local-test-password");
        assert_eq!(super::unprotect(&cipher).unwrap(), b"local-test-password");
    }
}
