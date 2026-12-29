use crate::display::Res;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreCred {
    pub username: String,
    pub password: String,
}

pub fn generate_password() -> String {
    let mut raw = [0u8; 64];
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            raw.as_mut_ptr(),
            raw.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    let mut out = String::with_capacity(32);
    if status == 0 {
        for &b in &raw {
            // Rejection sampling to avoid modulo bias (62 * 4 = 248)
            if b < 248 {
                out.push(ALPHABET[(b % ALPHABET.len() as u8) as usize] as char);
                if out.len() == 32 {
                    break;
                }
            }
        }
    }
    while out.len() < 32 {
        let mut extra = [0u8; 16];
        unsafe {
            BCryptGenRandom(
                null_mut(),
                extra.as_mut_ptr(),
                extra.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            );
        }
        for &b in &extra {
            if b < 248 {
                out.push(ALPHABET[(b % ALPHABET.len() as u8) as usize] as char);
                if out.len() == 32 {
                    break;
                }
            }
        }
    }
    out
}

pub fn protect(plain: &[u8]) -> Res<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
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
    if ok == 0 || output.pbData.is_null() {
        return Err("DPAPI 加密内部凭据失败".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(bytes)
}

pub fn unprotect(cipher: &[u8]) -> Res<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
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
    if ok == 0 || output.pbData.is_null() {
        return Err("DPAPI 解密内部凭据失败".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(bytes)
}

fn save_atomic(path: &Path, cred: &CoreCred) -> Res<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| "无法创建凭据目录")?;
    }
    let plain = serde_json::to_vec(cred).map_err(|_| "序列化凭据失败")?;
    let cipher = protect(&plain)?;
    let tmp = path.with_extension("cred.tmp");
    fs::write(&tmp, cipher).map_err(|_| "写入内部凭据失败")?;
    fs::rename(&tmp, path).map_err(|_| "保存内部凭据失败")?;
    Ok(())
}

pub fn regenerate(path: &Path) -> Res<CoreCred> {
    let cred = CoreCred {
        username: "airscreen".into(),
        password: generate_password(),
    };
    save_atomic(path, &cred)?;
    Ok(cred)
}

pub fn load_or_create(path: &Path) -> Res<(CoreCred, bool)> {
    if let Ok(cipher) = fs::read(path) {
        if let Ok(plain) = unprotect(&cipher) {
            if let Ok(cred) = serde_json::from_slice::<CoreCred>(&plain) {
                if !cred.username.is_empty() && cred.password.len() >= 16 {
                    return Ok((cred, false));
                }
            }
        }
    }
    let cred = regenerate(path)?;
    Ok((cred, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_password_is_32_ascii_alnum_and_unique() {
        let a = generate_password();
        let b = generate_password();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(a, b);
    }

    #[test]
    fn dpapi_roundtrip_and_corrupted_file_recovery() {
        let dir = std::env::temp_dir().join(format!("airscreen-cred-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("core.cred");

        let (cred1, created1) = load_or_create(&path).unwrap();
        assert!(created1);
        assert_eq!(cred1.username, "airscreen");
        assert_eq!(cred1.password.len(), 32);

        let (cred2, created2) = load_or_create(&path).unwrap();
        assert!(!created2);
        assert_eq!(cred1, cred2);

        let raw = fs::read(&path).unwrap();
        assert!(!raw.windows(cred1.password.len()).any(|w| w == cred1.password.as_bytes()));

        fs::write(&path, b"corrupted-not-dpapi-blob").unwrap();
        let (cred3, created3) = load_or_create(&path).unwrap();
        assert!(created3);
        assert_eq!(cred3.username, "airscreen");
        assert_eq!(cred3.password.len(), 32);
        assert_ne!(cred3.password, cred1.password);

        let _ = fs::remove_dir_all(&dir);
    }
}
