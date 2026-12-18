//! Samsung pairing tokens, encrypted for the current Windows account with
//! DPAPI. Kept apart from `settings.rs`, which is plain JSON.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Pairing tokens by device id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Credentials {
    /// Remote-control channel (port 8002).
    pub tokens: BTreeMap<String, String>,
    /// IP Control (port 1516).
    pub ip_tokens: BTreeMap<String, String>,
}

pub fn path() -> Result<PathBuf, String> {
    Ok(crate::settings::config_path()?.with_file_name("credentials.dat"))
}

/// Encrypt or decrypt with the data protection key of the Windows account.
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    protect_with(data, encrypt, 0)
}

/// Encrypt or decrypt with the key of this PC, for the service, which runs
/// under another account. The file it goes to is what keeps it private.
pub fn protect_for_machine(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    const CRYPTPROTECT_LOCAL_MACHINE: u32 = 0x4;
    protect_with(data, encrypt, CRYPTPROTECT_LOCAL_MACHINE)
}

fn protect_with(data: &[u8], encrypt: bool, scope: u32) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| "Credentials are too large")?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    unsafe {
        let done = if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN | scope,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN | scope,
                &mut output,
            )
        };
        if done == 0 || output.pbData.is_null() {
            return Err(if encrypt {
                "Could not encrypt the pairing tokens".into()
            } else {
                "The saved pairing tokens belong to another Windows account or are damaged".into()
            });
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

/// Read the saved tokens; `None` when there are none yet.
pub fn load_from(path: &Path) -> Result<Option<Credentials>, String> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot read the saved pairing tokens".into()),
    };
    serde_json::from_slice(&protect(&data, false)?)
        .map(Some)
        .map_err(|_| "The saved pairing tokens are damaged".into())
}

pub fn load() -> Result<Credentials, String> {
    Ok(load_from(&path()?)?.unwrap_or_default())
}

pub fn save_to(path: &Path, credentials: &Credentials) -> Result<(), String> {
    let data = serde_json::to_vec(credentials).map_err(|_| "Cannot store the pairing tokens")?;
    let data = protect(&data, true)?;
    std::fs::create_dir_all(path.parent().ok_or("Invalid credentials path")?)
        .map_err(|_| "Cannot create the settings folder")?;
    atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
        .write(|file| std::io::Write::write_all(file, &data))
        .map_err(|_| "Cannot save the pairing tokens".into())
}

pub fn save(credentials: &Credentials) -> Result<(), String> {
    save_to(&path()?, credentials)
}
