//! Framework-neutral rules for collecting a YouTube session.
//!
//! UI shells may host or import a session, but they must share the same origin
//! allowlist and only persist cookies scoped to YouTube Music.

/// Return whether a URL may be shown inside the restricted Google login surface.
pub fn login_url_allowed(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && (host == "google.com"
            || host.ends_with(".google.com")
            || host == "youtube.com"
            || host.ends_with(".youtube.com"))
}

/// A cookie collected by a UI's restricted login surface.
pub struct WebCookie<'a> {
    pub domain: &'a str,
    pub path: &'a str,
    pub name: &'a str,
    pub value: &'a str,
    pub expires_unix: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
}

#[cfg(target_os = "linux")]
mod chromium;
#[cfg(target_os = "linux")]
pub use chromium::read_chromium_youtube_cookies;

/// Serialize only YouTube cookies to the Netscape format consumed by `Api`.
/// Invalid or unrelated cookies are discarded, including values that could
/// inject additional cookie-file rows.
pub fn youtube_cookies_to_netscape(cookies: &[WebCookie<'_>]) -> String {
    let mut jar = "# Netscape HTTP Cookie File\n".to_owned();
    for cookie in cookies.iter().take(256) {
        let host = cookie.domain.trim_start_matches('.');
        if !matches!(host, "youtube.com" | "music.youtube.com")
            || !crate::api::valid_cookie_fields(cookie.name, cookie.value)
            || cookie.path.is_empty()
            || !cookie.path.starts_with('/')
            || cookie.path.contains(['\t', '\r', '\n'])
        {
            continue;
        }
        let expires = cookie.expires_unix.unwrap_or(0);
        if [cookie.domain, cookie.name, cookie.path, cookie.value]
            .iter()
            .any(|field| field.len() > crate::api::COOKIE_JAR_LIMIT)
        {
            continue;
        }
        let row = format!(
            "{}{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            if cookie.http_only { "#HttpOnly_" } else { "" },
            cookie.domain,
            if cookie.domain.starts_with('.') {
                "TRUE"
            } else {
                "FALSE"
            },
            cookie.path,
            if cookie.secure { "TRUE" } else { "FALSE" },
            expires,
            cookie.name,
            cookie.value,
        );
        if row.len() <= crate::api::COOKIE_JAR_LIMIT - jar.len() {
            jar.push_str(&row);
        }
    }
    jar
}

/// Import an explicitly requested Firefox session without mixing profiles.
/// Firefox may list several installation defaults; an empty last entry must
/// not hide the only profile that actually has a YouTube login.
#[cfg(target_os = "linux")]
pub fn read_firefox_youtube_cookies(home: &std::path::Path) -> Result<String, String> {
    let profiles = firefox_profiles(home);
    if profiles.is_empty() {
        return Err(
            "Не найден профиль Firefox. Войди в YouTube Music в Firefox и повтори импорт.".into(),
        );
    }
    let mut selected = None;
    for profile in profiles {
        let jar = firefox_profile_cookies(&profile)?;
        let header = crate::api::cookie_header(&jar);
        let authenticated = header.split("; ").any(|pair| {
            pair.split_once('=').is_some_and(|(name, value)| {
                matches!(name, "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID")
                    && !value.is_empty()
            })
        });
        if authenticated {
            if selected.is_some() {
                return Err("В Firefox несколько профилей с входом YouTube. Используй отдельное окно Google, чтобы выбрать аккаунт.".into());
            }
            selected = Some(jar);
        }
    }
    selected.ok_or_else(|| "В профилях Firefox нет действующего входа YouTube Music. Сначала войди в music.youtube.com в Firefox.".into())
}

// Only fixed messages may leave the storage layer. SQLite errors may contain
// local paths or details that should never appear in the UI.
#[cfg(target_os = "linux")]
fn firefox_storage_error(error: rusqlite::Error) -> String {
    use rusqlite::ErrorCode::*;
    match error.sqlite_error_code() {
        Some(DatabaseBusy | DatabaseLocked) => "Хранилище cookies Firefox занято",
        Some(PermissionDenied | CannotOpen | ReadOnly | SystemIoFailure) => {
            "Не удалось открыть хранилище cookies Firefox"
        }
        Some(DatabaseCorrupt | NotADatabase) => "Не удалось прочитать cookies Firefox",
        _ => "Не удалось проверить формат данных Firefox. Попробуй вход через Google.",
    }
    .to_owned()
}

#[cfg(target_os = "linux")]
fn firefox_profile_cookies(profile: &std::path::Path) -> Result<String, String> {
    use rusqlite::{Connection, OpenFlags};
    use std::time::{SystemTime, UNIX_EPOCH};
    let cookie_file = profile.join("cookies.sqlite");
    let canonical_file = std::fs::canonicalize(&cookie_file)
        .map_err(|_| "Не удалось открыть хранилище cookies Firefox".to_owned())?;
    if !canonical_file.starts_with(&profile) {
        return Err("Хранилище cookies находится за пределами профиля Firefox".into());
    }
    if std::fs::metadata(&canonical_file)
        .map(|metadata| metadata.len() > 128 * 1024 * 1024)
        .unwrap_or(true)
    {
        return Err("Хранилище cookies Firefox превышает допустимый размер".into());
    }

    let connection = Connection::open_with_flags(
        canonical_file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "Не удалось открыть хранилище cookies Firefox".to_owned())?;
    connection
        .busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| "Хранилище cookies Firefox занято".to_owned())?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    // Third-party partitions and containers must never overwrite the ordinary
    // session's same-name cookies. Older synthetic/Firefox schemas may lack it.
    let has_scopes = connection
        .prepare("PRAGMA table_info(moz_cookies)")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(firefox_storage_error)?
        .iter()
        .any(|name| name == "originAttributes");
    let scope = if has_scopes {
        " AND originAttributes = ''"
    } else {
        ""
    };
    let query = format!("SELECT host, path, isSecure, expiry, name, value, isHttpOnly
             FROM moz_cookies
             WHERE lower(host) IN ('.youtube.com', 'youtube.com', '.music.youtube.com', 'music.youtube.com')
               AND length(host) <= 512 AND length(path) <= 4096
               AND length(name) <= 512 AND length(value) <= 4096
               AND (expiry = 0 OR expiry > ?1)
             {scope} LIMIT 256");
    let mut statement = connection.prepare(&query).map_err(firefox_storage_error)?;
    let rows = statement
        .query_map([now], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, bool>(6)?,
            ))
        })
        .map_err(|_| "Не удалось прочитать cookies Firefox".to_owned())?;
    let rows = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Не удалось прочитать cookies Firefox".to_owned())?;
    let cookies = rows
        .iter()
        .map(|row| WebCookie {
            domain: &row.0,
            path: &row.1,
            secure: row.2,
            expires_unix: Some(row.3),
            name: &row.4,
            value: &row.5,
            http_only: row.6,
        })
        .collect::<Vec<_>>();
    Ok(youtube_cookies_to_netscape(&cookies))
}

#[cfg(target_os = "linux")]
fn firefox_profiles(home: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(canonical_home) = std::fs::canonicalize(home) else {
        return Vec::new();
    };
    let roots = [
        ".mozilla/firefox",
        ".config/mozilla/firefox",
        "snap/firefox/common/.mozilla/firefox",
        ".var/app/org.mozilla.firefox/.mozilla/firefox",
    ];
    let mut profiles = Vec::new();
    for relative_root in roots {
        let Ok(root) = std::fs::canonicalize(home.join(relative_root)) else {
            continue;
        };
        if !root.starts_with(&canonical_home) {
            continue;
        }
        let Ok(config_path) = std::fs::canonicalize(root.join("profiles.ini")) else {
            continue;
        };
        if !config_path.starts_with(&root)
            || std::fs::metadata(&config_path)
                .map(|m| m.len() > 64 * 1024)
                .unwrap_or(true)
        {
            continue;
        }
        let Ok(config) = std::fs::read_to_string(config_path) else {
            continue;
        };
        for selected in parse_firefox_profile_paths(&config) {
            let candidate = if selected.is_absolute() {
                selected
            } else {
                root.join(selected)
            };
            let Ok(profile) = std::fs::canonicalize(candidate) else {
                continue;
            };
            if !profile.starts_with(&root) || !profile.join("cookies.sqlite").is_file() {
                continue;
            }
            let Ok(file) = std::fs::canonicalize(profile.join("cookies.sqlite")) else {
                continue;
            };
            if file.starts_with(&profile) && !profiles.contains(&profile) {
                profiles.push(profile);
                if profiles.len() >= 32 {
                    return profiles;
                }
            }
        }
    }
    profiles
}

#[cfg(target_os = "linux")]
fn parse_firefox_profile_paths(config: &str) -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut section = String::new();
    let mut installs = Vec::new();
    let mut profiles = Vec::new();
    let mut path = None;
    let mut relative = true;
    let finish =
        |section: &str, path: Option<String>, relative: bool, profiles: &mut Vec<PathBuf>| {
            if section.starts_with("Profile") {
                if let Some(path) = path {
                    let path = PathBuf::from(path);
                    if relative || path.is_absolute() {
                        profiles.push(path);
                    }
                }
            }
        };
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            finish(&section, path.take(), relative, &mut profiles);
            section = line[1..line.len() - 1].to_owned();
            relative = true;
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Default" if section.starts_with("Install") => {
                    installs.push(PathBuf::from(value.trim()))
                }
                "Path" => path = Some(value.trim().to_owned()),
                "IsRelative" => relative = value.trim() != "0",
                _ => {}
            }
        }
    }
    finish(&section, path, relative, &mut profiles);
    for path in profiles {
        if !installs.contains(&path) {
            installs.push(path);
        }
    }
    installs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn storage_errors_are_distinct_and_do_not_disclose_sqlite_details() {
        use rusqlite::{ffi, Error};
        for (code, expected) in [
            (ffi::SQLITE_BUSY, "Хранилище cookies Firefox занято"),
            (ffi::SQLITE_LOCKED, "Хранилище cookies Firefox занято"),
            (
                ffi::SQLITE_CANTOPEN,
                "Не удалось открыть хранилище cookies Firefox",
            ),
            (ffi::SQLITE_CORRUPT, "Не удалось прочитать cookies Firefox"),
            (
                ffi::SQLITE_ERROR,
                "Не удалось проверить формат данных Firefox. Попробуй вход через Google.",
            ),
        ] {
            let error = Error::SqliteFailure(ffi::Error::new(code), Some("private-path".into()));
            assert_eq!(firefox_storage_error(error), expected);
        }
    }

    #[test]
    fn login_accepts_only_https_google_and_youtube_origins() {
        for raw in [
            "https://accounts.google.com/",
            "https://music.youtube.com/",
            "https://www.youtube.com/",
        ] {
            assert!(login_url_allowed(&raw.parse().unwrap()), "{raw}");
        }
        for raw in [
            "http://accounts.google.com/",
            "https://accounts.google.com.evil.org/",
            "https://user@accounts.google.com/",
            "https://accounts.google.com:8443/",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!login_url_allowed(&raw.parse().unwrap()), "{raw}");
        }
    }

    #[test]
    fn oversized_cookie_row_cannot_truncate_the_next_valid_row() {
        let large = "x".repeat(crate::api::COOKIE_JAR_LIMIT);
        let cookies = [large.as_str(), "synthetic"].map(|value| WebCookie {
            domain: ".youtube.com",
            path: "/",
            name: "SAPISID",
            value,
            expires_unix: None,
            secure: true,
            http_only: true,
        });
        let jar = youtube_cookies_to_netscape(&cookies);
        assert!(jar.len() < crate::api::COOKIE_JAR_LIMIT);
        assert_eq!(crate::api::cookie_header(&jar), "SAPISID=synthetic");
    }

    #[test]
    fn cookie_serialization_scopes_domains_and_rejects_row_injection() {
        let cookies = [
            WebCookie {
                domain: ".youtube.com",
                path: "/",
                name: "SAPISID",
                value: "synthetic-secret",
                expires_unix: Some(1_900_000_000),
                secure: true,
                http_only: true,
            },
            WebCookie {
                domain: "google.com",
                path: "/",
                name: "SID",
                value: "foreign",
                expires_unix: None,
                secure: true,
                http_only: true,
            },
            WebCookie {
                domain: "music.youtube.com",
                path: "/",
                name: "BAD\nINJECTED",
                value: "value",
                expires_unix: None,
                secure: true,
                http_only: false,
            },
        ];
        assert_eq!(
            youtube_cookies_to_netscape(&cookies),
            "# Netscape HTTP Cookie File\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t1900000000\tSAPISID\tsynthetic-secret\n"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_default_profile_parser_prefers_install_section() {
        let config = "[Profile0]\nName=old\nIsRelative=1\nPath=Profiles/old\nDefault=1\n\n[InstallABC]\nDefault=Profiles/current.default-release\n";
        assert_eq!(
            parse_firefox_profile_paths(config)[0],
            std::path::PathBuf::from("Profiles/current.default-release")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_import_reads_only_active_youtube_rows_from_synthetic_profile() {
        use rusqlite::Connection;

        let root = std::env::temp_dir().join(format!(
            "neisora-firefox-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home = root.join("home");
        let profile = home.join(".mozilla/firefox/fixture.default-release");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(
            home.join(".mozilla/firefox/profiles.ini"),
            "[InstallTEST]\nDefault=fixture.default-release\n",
        )
        .unwrap();
        let database = Connection::open(profile.join("cookies.sqlite")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE moz_cookies (
                    host TEXT, path TEXT, isSecure INTEGER, expiry INTEGER,
                    name TEXT, value TEXT, isHttpOnly INTEGER
                 );",
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO moz_cookies VALUES (?1, '/', 1, 0, ?2, ?3, 1)",
                (".youtube.com", "SAPISID", "synthetic-session"),
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO moz_cookies VALUES (?1, '/', 1, 0, ?2, ?3, 1)",
                (".google.com", "SID", "must-not-export"),
            )
            .unwrap();
        database.close().unwrap();

        let jar = read_firefox_youtube_cookies(&home).unwrap();
        assert!(jar.contains("SAPISID\tsynthetic-session"));
        assert!(!jar.contains("must-not-export"));
        assert_eq!(std::fs::read_dir(&profile).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_import_finds_session_across_installs_without_mixing_scopes_or_profiles() {
        use rusqlite::Connection;
        let root = std::env::temp_dir().join(format!(
            "neisora-firefox-multiple-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let firefox = root.join(".mozilla/firefox");
        for profile in ["signed-in", "empty"] {
            std::fs::create_dir_all(firefox.join(profile)).unwrap();
            let db = Connection::open(firefox.join(profile).join("cookies.sqlite")).unwrap();
            db.execute_batch(
                "CREATE TABLE moz_cookies (
                host TEXT, path TEXT, isSecure INTEGER, expiry INTEGER,
                name TEXT, value TEXT, isHttpOnly INTEGER, originAttributes TEXT
            );",
            )
            .unwrap();
        }
        std::fs::write(
            firefox.join("profiles.ini"),
            "[InstallFIRST]\nDefault=signed-in\n[InstallLAST]\nDefault=empty\n",
        )
        .unwrap();
        let db = Connection::open(firefox.join("signed-in/cookies.sqlite")).unwrap();
        db.execute_batch("INSERT INTO moz_cookies VALUES
            ('.youtube.com','/',1,0,'SAPISID','synthetic-session',1,''),
            ('.youtube.com','/',1,0,'SAPISID','partition-must-not-overwrite',1,'partitionKey=(https,example.org)');").unwrap();
        let jar = read_firefox_youtube_cookies(&root).unwrap();
        assert!(jar.contains("synthetic-session"));
        assert!(!jar.contains("partition-must-not-overwrite"));
        let other = Connection::open(firefox.join("empty/cookies.sqlite")).unwrap();
        other
            .execute_batch(
                "INSERT INTO moz_cookies VALUES
            ('.youtube.com','/',1,0,'SAPISID','different-account',1,'');",
            )
            .unwrap();
        assert!(read_firefox_youtube_cookies(&root)
            .unwrap_err()
            .starts_with("В Firefox несколько профилей"));
        drop(other);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_import_rejects_cookie_database_symlink_escape() {
        use rusqlite::Connection;
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!(
            "neisora-firefox-symlink-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let home = root.join("home");
        let firefox_root = home.join(".mozilla/firefox");
        let profile = firefox_root.join("fixture.default-release");
        let outside = root.join("outside.sqlite");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(
            firefox_root.join("profiles.ini"),
            "[InstallTEST]\nDefault=fixture.default-release\n",
        )
        .unwrap();
        let database = Connection::open(&outside).unwrap();
        database
            .execute_batch(
                "CREATE TABLE moz_cookies (
                    host TEXT, path TEXT, isSecure INTEGER, expiry INTEGER,
                    name TEXT, value TEXT, isHttpOnly INTEGER
                 );",
            )
            .unwrap();
        drop(database);
        symlink(&outside, profile.join("cookies.sqlite")).unwrap();

        assert!(read_firefox_youtube_cookies(&home).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
