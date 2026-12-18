//! Export and import of what the app keeps: settings with the TVs, pairing
//! tokens, and the window placement, as in LTF MediaBox. The file is
//! encrypted with AES-256-GCM under a key derived from a password, so it can
//! be opened on any PC with that password and by no one without it.

use crate::credentials::Credentials;
use ring::{aead, pbkdf2, rand::SecureRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};

/// File extension of an export.
pub const EXTENSION: &str = "ltfsamsung";
const MAGIC: &[u8; 12] = b"LTFSAMSUNG\x00\x01";
const ITERATIONS: u32 = 600_000;
const SALT: usize = 16;
const NONCE: usize = 12;
const HEADER: usize = MAGIC.len() + 4 + SALT + NONCE;

/// Files kept by the app, by their path inside the app data folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    pub app_version: String,
    /// The tokens in plain form: the saved copy is tied to one Windows account.
    pub keys: Credentials,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Files that are the user's data rather than a cache: an import removes
/// them when the export did not have them.
const OWN_FILES: [&str; 2] = ["settings.json", "window.json"];

fn skipped(name: &str) -> bool {
    // Tokens go in plain form; temporary files of an unfinished write are not
    // data.
    name == "credentials.dat" || name.starts_with('.') || name.ends_with(".tmp")
}

/// Read every file of the app data folder.
pub fn collect(folder: &Path, keys: Credentials) -> Result<Bundle, String> {
    fn walk(
        folder: &Path,
        prefix: &str,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("Cannot read the app data folder".into()),
        };
        for entry in entries {
            let entry = entry.map_err(|_| "Cannot read the app data folder")?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if skipped(&name) {
                continue;
            }
            let relative = format!("{prefix}{name}");
            let kind = entry
                .file_type()
                .map_err(|_| "Cannot read the app data folder")?;
            if kind.is_dir() {
                walk(&entry.path(), &format!("{relative}/"), files)?;
            } else if kind.is_file() {
                let data =
                    std::fs::read(entry.path()).map_err(|_| format!("Cannot read {relative}"))?;
                files.insert(relative, data);
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(folder, "", &mut files)?;
    Ok(Bundle {
        app_version: env!("CARGO_PKG_VERSION").into(),
        keys,
        files,
    })
}

fn derive(password: &str, salt: &[u8], iterations: u32) -> Result<aead::LessSafeKey, String> {
    let iterations = NonZeroU32::new(iterations).ok_or("The file is damaged")?;
    let mut key = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        salt,
        password.as_bytes(),
        &mut key,
    );
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| "Encryption failed")?;
    Ok(aead::LessSafeKey::new(key))
}

/// Encrypt a bundle with a password.
pub fn seal(bundle: &Bundle, password: &str) -> Result<Vec<u8>, String> {
    seal_with(bundle, password, ITERATIONS)
}

fn seal_with(bundle: &Bundle, password: &str, iterations: u32) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Err("Enter a password".into());
    }
    let random = ring::rand::SystemRandom::new();
    let mut salt = [0u8; SALT];
    let mut nonce = [0u8; NONCE];
    random
        .fill(&mut salt)
        .and_then(|()| random.fill(&mut nonce))
        .map_err(|_| "Encryption failed")?;
    let mut output = Vec::with_capacity(HEADER);
    output.extend_from_slice(MAGIC);
    output.extend(iterations.to_le_bytes());
    output.extend(salt);
    output.extend(nonce);
    let mut data = serde_json::to_vec(bundle).map_err(|_| "Cannot store the data")?;
    derive(password, &salt, iterations)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(&output[..]),
            &mut data,
        )
        .map_err(|_| "Encryption failed")?;
    output.extend(data);
    Ok(output)
}

/// Decrypt an export. A wrong password and a changed file look the same.
pub fn open(data: &[u8], password: &str) -> Result<Bundle, String> {
    if data.len() < HEADER || &data[..MAGIC.len()] != MAGIC {
        return Err("This is not an LTF Samsung Companion export".into());
    }
    let (header, sealed) = data.split_at(HEADER);
    let mut at = MAGIC.len();
    let iterations = u32::from_le_bytes(header[at..at + 4].try_into().unwrap_or_default());
    at += 4;
    let salt = &header[at..at + SALT];
    at += SALT;
    let nonce: [u8; NONCE] = header[at..at + NONCE]
        .try_into()
        .map_err(|_| "The file is damaged")?;
    // Far more rounds than any export has would only stall the app.
    if iterations > 10 * ITERATIONS {
        return Err("The file is damaged".into());
    }
    let mut sealed = sealed.to_vec();
    let plain = derive(password, salt, iterations)?
        .open_in_place(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(header),
            &mut sealed,
        )
        .map_err(|_| "Wrong password, or the file is damaged")?;
    let bundle: Bundle =
        serde_json::from_slice(plain).map_err(|_| "The file is damaged".to_owned())?;
    for name in bundle.files.keys() {
        place(Path::new("."), name)?;
    }
    Ok(bundle)
}

/// Where a file of the bundle goes; only plain names inside the folder.
fn place(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let relative = Path::new(name);
    let plain = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if name.is_empty()
        || !plain
        || relative
            .components()
            .any(|part| skipped(&part.as_os_str().to_string_lossy()))
    {
        return Err("The file is damaged".into());
    }
    Ok(folder.join(relative))
}

/// Write a bundle into the app data folder, tokens included.
pub fn restore(bundle: &Bundle, folder: &Path) -> Result<(), String> {
    for (name, data) in &bundle.files {
        let path = place(folder, name)?;
        std::fs::create_dir_all(path.parent().ok_or("Invalid app data folder")?)
            .map_err(|_| "Cannot create the app data folder")?;
        atomicwrites::AtomicFile::new(&path, atomicwrites::AllowOverwrite)
            .write(|file| std::io::Write::write_all(file, data))
            .map_err(|_| format!("Cannot write {name}"))?;
    }
    for name in OWN_FILES {
        if !bundle.files.contains_key(name) {
            match std::fs::remove_file(folder.join(name)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("Cannot replace {name}"));
                }
                _ => {}
            }
        }
    }
    crate::credentials::save_to(&folder.join("credentials.dat"), &bundle.keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bundle {
        Bundle {
            app_version: "1.0.0".into(),
            keys: Credentials {
                tokens: [("tv".to_owned(), "secret".to_owned())].into(),
                ip_tokens: [("tv".to_owned(), "ip-secret".to_owned())].into(),
            },
            files: [("settings.json".to_owned(), b"{}".to_vec())].into(),
        }
    }

    #[test]
    fn sealed_bundle_opens_only_with_its_password() {
        let sealed = seal_with(&sample(), "correct horse", 1000).unwrap();
        assert!(!sealed.windows(6).any(|part| part == b"secret"));
        assert_eq!(open(&sealed, "correct horse").unwrap(), sample());
        assert!(open(&sealed, "wrong").is_err());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&changed, "correct horse").is_err());
        assert!(open(b"not an export", "correct horse").is_err());
        assert!(seal_with(&sample(), "", 1000).is_err());
    }

    #[test]
    fn names_outside_the_folder_are_refused() {
        let folder = Path::new("data");
        assert!(place(folder, "data/list.json").is_ok());
        for name in ["../x", "C:/x", "/x", "", "credentials.dat"] {
            assert!(place(folder, name).is_err(), "{name}");
        }
    }

    #[test]
    fn collect_and_restore_round_trip() {
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("settings.json"), b"{\"a\":1}").unwrap();
        std::fs::write(source.path().join("credentials.dat"), b"tied").unwrap();
        let bundle = collect(source.path(), sample().keys).unwrap();
        assert_eq!(bundle.files.keys().collect::<Vec<_>>(), ["settings.json"]);
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("window.json"), b"old").unwrap();
        restore(&bundle, target.path()).unwrap();
        assert_eq!(
            std::fs::read(target.path().join("settings.json")).unwrap(),
            b"{\"a\":1}"
        );
        assert!(!target.path().join("window.json").exists());
        let keys = crate::credentials::load_from(&target.path().join("credentials.dat"))
            .unwrap()
            .unwrap();
        assert_eq!(keys.tokens["tv"], "secret");
    }
}