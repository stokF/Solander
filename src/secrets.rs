//! Your Steam key works like a password for your Steam data, so it's kept in
//! Windows Credential Manager (as "Steam Web API key.Solander" under Generic
//! Credentials) rather than in the library or the settings file.
//! Other systems, used only while developing, keep it in a private file
//! beside the library.

use std::{fs, io, path::PathBuf};

use crate::{
    APP_NAME,
    platform::{self, OLD_NAME},
};

const ACCOUNT: &str = "Steam Web API key";

/// Where the key is kept, for telling you.
pub fn steam_key_place() -> &'static str {
    if cfg!(windows) {
        "Windows Credential Manager"
    } else {
        "a private file beside your library"
    }
}

pub fn steam_key() -> Option<String> {
    let key = if cfg!(windows) {
        read_credential(APP_NAME).or_else(|| carry_over(OLD_NAME, APP_NAME))
    } else {
        fs::read_to_string(key_file()).ok()
    }?;
    let key = key.trim().to_owned();
    (!key.is_empty()).then_some(key)
}

pub fn save_steam_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if cfg!(windows) {
        write_credential(APP_NAME, key)
    } else {
        write_private(&key_file(), key).map_err(|error| error.to_string())
    }
}

pub fn forget_steam_key() -> Result<(), String> {
    if cfg!(windows) {
        // Under the old name too, or it would only be carried over again.
        delete_credential(OLD_NAME).and(delete_credential(APP_NAME))
    } else {
        match fs::remove_file(key_file()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// A key saved before the app was renamed moves to its new name.
fn carry_over(old: &str, new: &str) -> Option<String> {
    let key = read_credential(old)?;
    if write_credential(new, &key).is_ok() {
        let _ = delete_credential(old);
    }
    Some(key)
}

fn credential(service: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, ACCOUNT).map_err(|error| error.to_string())
}

fn read_credential(service: &str) -> Option<String> {
    credential(service).ok()?.get_password().ok()
}

fn write_credential(service: &str, key: &str) -> Result<(), String> {
    credential(service)?
        .set_password(key)
        .map_err(|error| error.to_string())
}

fn delete_credential(service: &str) -> Result<(), String> {
    match credential(service)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn key_file() -> PathBuf {
    platform::database_path().with_file_name("steam-key")
}

fn write_private(path: &PathBuf, text: &str) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real Credential Manager, under names only this test uses. (Other
    /// systems get keyring's stand-in, which forgets everything at once.)
    #[test]
    #[cfg(windows)]
    fn a_key_saved_under_the_old_name_is_carried_over() {
        let (old, new) = ("Solander test (old name)", "Solander test");
        let clean_up = || {
            delete_credential(old).unwrap();
            delete_credential(new).unwrap();
        };
        clean_up();
        assert_eq!(read_credential(new), None);
        assert_eq!(carry_over(old, new), None);
        write_credential(old, "abc").unwrap();
        assert_eq!(carry_over(old, new).as_deref(), Some("abc"));
        assert_eq!(read_credential(new).as_deref(), Some("abc"));
        assert_eq!(read_credential(old), None);
        clean_up();
        assert_eq!(read_credential(new), None);
    }

    #[test]
    fn the_development_file_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("steam-key");
        write_private(&path, "abc").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "abc");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
