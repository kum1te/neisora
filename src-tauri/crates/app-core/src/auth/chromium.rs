use super::{youtube_cookies_to_netscape, WebCookie};
use aes::Aes128;
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use pbkdf2::pbkdf2_hmac;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

type Aes128CbcDecryptor = cbc::Decryptor<Aes128>;

const CHROME_EPOCH_OFFSET_SECONDS: i64 = 11_644_473_600;
const COOKIE_DB_LIMIT: u64 = 128 * 1024 * 1024;
const COOKIE_ROW_LIMIT: usize = 512;
const PROFILE_ENTRY_LIMIT: usize = 4096;

struct ChromiumCookie {
    host: String,
    path: String,
    name: String,
    value: Vec<u8>,
    encrypted_value: Vec<u8>,
    expires_unix: Option<i64>,
    secure: bool,
    http_only: bool,
}

/// Import only YouTube cookies from a Chromium profile on Linux.
///
/// The profile database is opened read-only. Linux Chromium v10 cookies use
/// Chromium's fixed `peanuts` compatibility key; v11 cookies use the browser's
/// Safe Storage secret from the default Secret Service collection.
pub async fn read_chromium_youtube_cookies(home: &Path, browser: &str) -> Result<String, String> {
    let database = find_cookie_database(home, browser)?;
    let (meta_version, cookies) =
        tokio::task::spawn_blocking(move || read_cookie_database(&database))
            .await
            .map_err(|_| "Не удалось прочитать хранилище cookies браузера".to_owned())??;

    let needs_safe_storage = cookies
        .iter()
        .any(|cookie| cookie.value.is_empty() && cookie.encrypted_value.starts_with(b"v11"));
    let safe_storage = if needs_safe_storage {
        Some(
            tokio::time::timeout(
                std::time::Duration::from_secs(30),
                read_safe_storage_password(browser),
            )
            .await
            .map_err(|_| "Системное хранилище ключей не ответило вовремя".to_owned())??,
        )
    } else {
        None
    };

    rows_to_cookie_jar(meta_version, cookies, safe_storage.as_deref())
}

fn rows_to_cookie_jar(
    meta_version: i64,
    mut cookies: Vec<ChromiumCookie>,
    safe_storage: Option<&[u8]>,
) -> Result<String, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut valid = Vec::new();
    for mut cookie in cookies.drain(..) {
        if cookie.expires_unix.is_some_and(|expiry| expiry <= now) {
            continue;
        }
        if cookie.value.is_empty() {
            let key_password = match cookie.encrypted_value.get(..3) {
                Some(b"v10") => b"peanuts".as_slice(),
                Some(b"v11") => safe_storage.unwrap_or_default(),
                _ => continue,
            };
            let Some(value) = decrypt_cookie_value(
                &cookie.encrypted_value,
                key_password,
                &cookie.host,
                meta_version >= 24,
            )
            .or_else(|| {
                decrypt_cookie_value(
                    &cookie.encrypted_value,
                    b"",
                    &cookie.host,
                    meta_version >= 24,
                )
            }) else {
                continue;
            };
            cookie.value = value;
        }
        if std::str::from_utf8(&cookie.value).is_err() {
            continue;
        }
        valid.push(cookie);
    }
    let accepted = valid
        .iter()
        .map(|cookie| WebCookie {
            domain: &cookie.host,
            path: &cookie.path,
            name: &cookie.name,
            value: std::str::from_utf8(&cookie.value).expect("validated above"),
            expires_unix: cookie.expires_unix,
            secure: cookie.secure,
            http_only: cookie.http_only,
        })
        .collect::<Vec<_>>();
    let jar = youtube_cookies_to_netscape(&accepted);
    if jar.lines().count() <= 1 {
        return Err("Не найдены действующие cookies YouTube в выбранном браузере".into());
    }
    Ok(jar)
}

fn browser_roots(home: &Path, browser: &str) -> Result<Vec<PathBuf>, String> {
    let candidates = match browser {
        "brave" => vec![
            ".config/BraveSoftware/Brave-Browser",
            ".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser",
        ],
        "chrome" => vec![
            ".config/google-chrome",
            ".var/app/com.google.Chrome/config/google-chrome",
        ],
        "chromium" => vec![
            ".config/chromium",
            "snap/chromium/common/chromium",
            ".var/app/org.chromium.Chromium/config/chromium",
        ],
        "vivaldi" => vec![".config/vivaldi"],
        _ => return Err("Этот Chromium-браузер не поддерживается".into()),
    };
    let canonical_home =
        std::fs::canonicalize(home).map_err(|_| "Не найден домашний каталог".to_owned())?;
    let roots = candidates
        .into_iter()
        .filter_map(|relative| std::fs::canonicalize(home.join(relative)).ok())
        .filter(|root| root.starts_with(&canonical_home) && root.is_dir())
        .collect::<Vec<_>>();
    if roots.is_empty() {
        return Err("Не найден профиль выбранного браузера".into());
    }
    Ok(roots)
}

fn find_cookie_database(home: &Path, browser: &str) -> Result<PathBuf, String> {
    let roots = browser_roots(home, browser)?;
    let mut found = Vec::new();
    let mut visited = 0usize;
    let mut inspected_entries = 0usize;
    for root in roots {
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if depth > 4 || visited >= 1024 || inspected_entries >= PROFILE_ENTRY_LIMIT {
                continue;
            }
            visited += 1;
            let Ok(dir_entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            let mut entries = Vec::new();
            for entry in dir_entries
                .take(PROFILE_ENTRY_LIMIT - inspected_entries)
                .flatten()
            {
                inspected_entries += 1;
                entries.push(entry);
            }
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    stack.push((entry.path(), depth + 1));
                    continue;
                }
                if !file_type.is_file() || entry.file_name() != "Cookies" {
                    continue;
                }
                let Ok(path) = std::fs::canonicalize(entry.path()) else {
                    continue;
                };
                if !path.starts_with(&root) {
                    continue;
                }
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if metadata.len() == 0 || metadata.len() > COOKIE_DB_LIMIT {
                    continue;
                }
                let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
                found.push((modified, path));
            }
        }
    }
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found
        .into_iter()
        .next()
        .map(|(_, path)| path)
        .ok_or_else(|| "Не найдено хранилище cookies выбранного браузера".into())
}

fn read_cookie_database(path: &Path) -> Result<(i64, Vec<ChromiumCookie>), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|_| "Не удалось открыть хранилище cookies браузера".to_owned())?;
    if metadata.len() > COOKIE_DB_LIMIT {
        return Err("Хранилище cookies браузера превышает допустимый размер".into());
    }
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "Не удалось открыть хранилище cookies браузера".to_owned())?;
    connection
        .busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| "Хранилище cookies браузера занято".to_owned())?;

    let meta_version = connection
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or(0);
    let columns = connection
        .prepare("PRAGMA table_info(cookies)")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|_| "В браузере не найдено совместимое хранилище cookies".to_owned())?;
    let secure_column = if columns.iter().any(|column| column == "is_secure") {
        "is_secure"
    } else if columns.iter().any(|column| column == "secure") {
        "secure"
    } else {
        return Err("В браузере не найдено совместимое хранилище cookies".into());
    };
    let http_only_column = if columns.iter().any(|column| column == "is_httponly") {
        Some("is_httponly")
    } else if columns.iter().any(|column| column == "httponly") {
        Some("httponly")
    } else {
        None
    };
    let sql = format!(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, {secure_column}, {}
         FROM cookies
         WHERE lower(host_key) IN ('.youtube.com', 'youtube.com', '.music.youtube.com', 'music.youtube.com')
         LIMIT {COOKIE_ROW_LIMIT}",
        http_only_column.unwrap_or("0")
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|_| "В браузере не найдено совместимое хранилище cookies".to_owned())?;
    let rows = statement
        .query_map([], |row| {
            let expires_utc = row.get::<_, i64>(5)?;
            Ok(ChromiumCookie {
                host: row.get(0)?,
                name: row.get(1)?,
                value: row.get::<_, String>(2)?.into_bytes(),
                encrypted_value: row.get(3)?,
                path: row.get(4)?,
                expires_unix: (expires_utc != 0)
                    .then_some(expires_utc.div_euclid(1_000_000) - CHROME_EPOCH_OFFSET_SECONDS),
                secure: row.get(6)?,
                http_only: row.get(7)?,
            })
        })
        .map_err(|_| "Не удалось прочитать cookies браузера".to_owned())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Не удалось прочитать cookies браузера".to_owned())?;
    Ok((meta_version, rows))
}

async fn read_safe_storage_password(browser: &str) -> Result<Vec<u8>, String> {
    use secret_service::{EncryptionType, SecretService};

    let label = match browser {
        "chrome" => "Chrome Safe Storage",
        "brave" => "Brave Safe Storage",
        "chromium" => "Chromium Safe Storage",
        // yt-dlp follows Chromium's Chrome keyring label on Linux for Vivaldi.
        "vivaldi" => "Chrome Safe Storage",
        _ => return Err("Этот Chromium-браузер не поддерживается".into()),
    };
    let service = SecretService::connect(EncryptionType::Dh)
        .await
        .map_err(|_| "Не удалось подключиться к системному хранилищу ключей".to_owned())?;
    let collection = service
        .get_default_collection()
        .await
        .map_err(|_| "Не удалось открыть системное хранилище ключей".to_owned())?;
    let items = collection
        .get_all_items()
        .await
        .map_err(|_| "Не удалось прочитать ключи выбранного браузера".to_owned())?;
    for item in items.into_iter().take(4096) {
        if !matches!(item.get_label().await, Ok(item_label) if item_label == label) {
            continue;
        }
        if item.unlock().await.is_err() {
            continue;
        }
        if let Ok(secret) = item.get_secret().await {
            if !secret.is_empty() && secret.len() <= 4096 {
                return Ok(secret);
            }
        }
    }
    Err("В системном хранилище не найден ключ выбранного браузера".into())
}

fn decrypt_cookie_value(
    encrypted: &[u8],
    password: &[u8],
    host: &str,
    hash_prefix: bool,
) -> Option<Vec<u8>> {
    if encrypted.len() <= 3 || !matches!(encrypted.get(..3)?, b"v10" | b"v11") {
        return None;
    }
    let salt = b"saltysalt";
    let mut key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(password, salt, 1, &mut key);
    let iv = [b' '; 16];
    let mut decrypted = Aes128CbcDecryptor::new((&key).into(), (&iv).into())
        .decrypt_padded_vec_mut::<Pkcs7>(&encrypted[3..])
        .ok()?;
    if hash_prefix {
        if decrypted.len() < 32 {
            return None;
        }
        let expected = Sha256::digest(host.as_bytes());
        if decrypted[..32] != expected[..] {
            return None;
        }
        decrypted.drain(..32);
    }
    std::str::from_utf8(&decrypted).ok()?;
    Some(decrypted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cbc::cipher::BlockEncryptMut;
    use rusqlite::Connection;

    fn encrypt_cookie(password: &[u8], host: &str, value: &[u8], hash_prefix: bool) -> Vec<u8> {
        let mut key = [0u8; 16];
        pbkdf2_hmac::<Sha1>(password, b"saltysalt", 1, &mut key);
        let iv = [b' '; 16];
        let mut plaintext = Vec::new();
        if hash_prefix {
            plaintext.extend_from_slice(&Sha256::digest(host.as_bytes()));
        }
        plaintext.extend_from_slice(value);
        let ciphertext = cbc::Encryptor::<Aes128>::new((&key).into(), (&iv).into())
            .encrypt_padded_vec_mut::<Pkcs7>(&plaintext);
        [b"v10".as_slice(), ciphertext.as_slice()].concat()
    }

    #[test]
    fn chromium_v10_cookie_decryption_handles_meta_hash_prefix() {
        let host = ".youtube.com";
        let encrypted = encrypt_cookie(b"peanuts", host, b"synthetic-session", true);
        assert_eq!(
            decrypt_cookie_value(&encrypted, b"peanuts", host, true).as_deref(),
            Some(b"synthetic-session".as_slice())
        );
        assert!(decrypt_cookie_value(&encrypted, b"peanuts", ".google.com", true).is_none());
    }

    #[test]
    fn chromium_v11_cookie_decryption_uses_safe_storage_key() {
        let host = ".youtube.com";
        let mut encrypted = encrypt_cookie(b"synthetic-safe-storage", host, b"v11-session", true);
        encrypted[..3].copy_from_slice(b"v11");
        assert_eq!(
            decrypt_cookie_value(&encrypted, b"synthetic-safe-storage", host, true).as_deref(),
            Some(b"v11-session".as_slice())
        );
        assert!(decrypt_cookie_value(&encrypted, b"wrong-key", host, true).is_none());
    }

    #[tokio::test]
    async fn chromium_import_reads_only_bounded_youtube_rows_from_synthetic_database() {
        let root = std::env::temp_dir().join(format!(
            "neisora-chromium-fixture-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home = root.join("home");
        let profile = home.join(".config/google-chrome/Default/Network");
        std::fs::create_dir_all(&profile).unwrap();
        let database_path = profile.join("Cookies");
        let database = Connection::open(&database_path).unwrap();
        database
            .execute_batch(
                "CREATE TABLE meta (key TEXT, value TEXT);
                 INSERT INTO meta VALUES ('version', '24');
                 CREATE TABLE cookies (
                    host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB,
                    path TEXT, expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER
                 );",
            )
            .unwrap();
        let encrypted = encrypt_cookie(b"peanuts", ".youtube.com", b"synthetic-session", true);
        database
            .execute(
                "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '/', 0, 1, 1)",
                (".youtube.com", "SAPISID", encrypted),
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO cookies VALUES (?1, ?2, ?3, X'', '/', 0, 1, 1)",
                (".google.com", "SID", "foreign-session"),
            )
            .unwrap();
        drop(database);

        let (version, rows) = read_cookie_database(&database_path).unwrap();
        assert_eq!(version, 24);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].host, ".youtube.com");
        let jar = read_chromium_youtube_cookies(&home, "chrome")
            .await
            .unwrap();
        assert!(jar.contains("SAPISID\tsynthetic-session"));
        assert!(!jar.contains("foreign-session"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chromium_profile_search_does_not_follow_directory_symlinks() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!(
            "neisora-chromium-symlink-fixture-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home = root.join("home");
        let outside = root.join("outside");
        std::fs::create_dir_all(home.join(".config/google-chrome")).unwrap();
        std::fs::create_dir_all(outside.join("Default/Network")).unwrap();
        let database = Connection::open(outside.join("Default/Network/Cookies")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE meta (key TEXT, value TEXT);
                 CREATE TABLE cookies (
                    host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB,
                    path TEXT, expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER
                 );",
            )
            .unwrap();
        drop(database);
        symlink(
            &outside.join("Default"),
            home.join(".config/google-chrome/Default"),
        )
        .unwrap();

        assert!(read_chromium_youtube_cookies(&home, "chrome")
            .await
            .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
