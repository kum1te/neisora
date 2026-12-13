//! One-time, read-only import of application UI preferences from WebKitGTK.
//! This never opens browser profiles or cookie stores. The caller must own the
//! application's config-profile lock before importing its matching data directory.
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use std::{collections::BTreeMap, path::Path, time::Duration};

const ERROR: &str = "Не удалось перенести настройки прежнего интерфейса";
const MARKER: &str = "webkit-ui-imported-v1";
const LIMIT: u64 = 16 * 1024 * 1024;

fn offset_key(key: &str) -> Option<String> {
    let key = key.strip_prefix("lyrics-offset:")?;
    if let Some((id, version)) = key.split_once(":lrclib:") {
        let version = version.parse::<u64>().ok()?;
        return (crate::lyric_choices::valid_id(id)
            && (1..=9_007_199_254_740_991).contains(&version))
        .then(|| format!("{id}:{version}"));
    }
    (crate::lyric_choices::valid_id(key) || crate::model::valid_local_track_id(key))
        .then(|| format!("{key}:auto"))
}

fn decode(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Text(raw) if raw.len() <= 160 => String::from_utf8(raw.to_vec()).ok(),
        ValueRef::Blob(raw) if raw.len() <= 160 && raw.len() % 2 == 0 => {
            let units: Vec<_> = raw
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// Import only the built-in Tauri application's origin, with its webview closed.
/// Native preferences already present always win; old storage remains intact.
pub fn import_webkit_ui(
    data_directory: &Path,
    config_directory: &Path,
) -> Result<bool, &'static str> {
    if config_directory.join(MARKER).exists() {
        return Ok(false);
    }
    let mut source = None;
    // Prefer the packaged application. The remaining two names are this project's
    // configured development origin, used only when no production origin exists.
    for name in [
        "tauri_localhost_0.localstorage",
        "http_127.0.0.1_1421.localstorage",
        "http_localhost_1421.localstorage",
    ] {
        let path = data_directory.join("localstorage").join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) => {
                source = Some((path, metadata));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(ERROR),
        }
    }
    let Some((path, metadata)) = source else {
        return Ok(false);
    };
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(ERROR);
    }
    if std::fs::metadata(path.with_extension("localstorage-wal")).is_ok_and(|m| m.len() > LIMIT) {
        return Err(ERROR);
    }
    let connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| ERROR)?;
    connection
        .busy_timeout(Duration::from_millis(250))
        .map_err(|_| ERROR)?;
    connection
        .execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(|_| ERROR)?;
    let mut statement = connection
        .prepare(
            "SELECT key,value FROM ItemTable WHERE length(key)<=80 AND length(value)<=160 AND \
         (key IN ('playback:repeat','player:lyrics-visible') OR key LIKE 'lyrics-offset:%') \
         ORDER BY key LIMIT 4003",
        )
        .map_err(|_| ERROR)?;
    let mut rows = statement.query([]).map_err(|_| ERROR)?;
    let mut repeat = None;
    let mut visible = None;
    let mut imported = BTreeMap::new();
    while let Some(row) = rows.next().map_err(|_| ERROR)? {
        let key: String = row.get(0).map_err(|_| ERROR)?;
        let Some(value) = decode(row.get_ref(1).map_err(|_| ERROR)?) else {
            continue;
        };
        match key.as_str() {
            "playback:repeat" if matches!(value.as_str(), "off" | "all" | "one") => {
                repeat = Some(value)
            }
            "player:lyrics-visible" if matches!(value.as_str(), "true" | "false") => {
                visible = Some(value)
            }
            _ => {
                if let Some(key) = offset_key(&key) {
                    if let Ok(value) = value.trim().parse::<f64>() {
                        if value.is_finite() {
                            imported.insert(key, value.clamp(-30., 30.));
                        }
                    }
                }
            }
        }
    }
    if imported.len() > 4000 {
        return Err(ERROR);
    }
    let offsets_path = config_directory.join("lyric-offsets.json");
    let mut offsets: BTreeMap<String, f64> = match std::fs::metadata(&offsets_path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Ok(metadata) if metadata.len() <= 256_000 => {
            serde_json::from_slice(&std::fs::read(&offsets_path).map_err(|_| ERROR)?)
                .map_err(|_| ERROR)?
        }
        _ => return Err(ERROR),
    };
    for (key, value) in imported {
        offsets.entry(key).or_insert(value);
    }
    if offsets.len() > 4000
        || offsets.keys().any(|key| key.len() > 80)
        || offsets.values().any(|v| !v.is_finite() || v.abs() > 30.)
    {
        return Err(ERROR);
    }
    let raw = serde_json::to_vec(&offsets).map_err(|_| ERROR)?;
    if raw.len() > 256_000 {
        return Err(ERROR);
    }
    if !offsets.is_empty() {
        crate::api::private_write(&offsets_path, &raw).map_err(|_| ERROR)?;
    }
    for (name, value) in [("repeat.txt", repeat), ("lyrics-visible.txt", visible)] {
        if let Some(value) = value {
            let destination = config_directory.join(name);
            if !destination.exists() {
                crate::api::private_write(&destination, value.as_bytes()).map_err(|_| ERROR)?;
            }
        }
    }
    crate::api::private_write(&config_directory.join(MARKER), b"1").map_err(|_| ERROR)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_other_origins_and_rejects_symlinked_application_storage() {
        let root = std::env::temp_dir().join(format!(
            "neisora-ui-migration-boundary-{}",
            std::process::id()
        ));
        let data = root.join("data");
        let config = root.join("config");
        std::fs::create_dir_all(data.join("localstorage")).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        let unrelated = data.join("localstorage/https_accounts.google.com_0.localstorage");
        std::fs::write(
            &unrelated,
            b"synthetic unrelated origin; never opened as SQLite",
        )
        .unwrap();
        assert!(!import_webkit_ui(&data, &config).unwrap());
        std::os::unix::fs::symlink(
            &unrelated,
            data.join("localstorage/tauri_localhost_0.localstorage"),
        )
        .unwrap();
        assert!(import_webkit_ui(&data, &config).is_err());
        assert_eq!(std::fs::read_dir(&config).unwrap().count(), 0);
        assert_eq!(
            std::fs::read(&unrelated).unwrap(),
            b"synthetic unrelated origin; never opened as SQLite"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn imports_utf16_preferences_once_and_preserves_native_values_and_old_storage() {
        let root =
            std::env::temp_dir().join(format!("neisora-ui-migration-{}", std::process::id()));
        let data = root.join("data");
        let config = root.join("config");
        std::fs::create_dir_all(data.join("localstorage")).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        let path = data.join("localstorage/tauri_localhost_0.localstorage");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch("CREATE TABLE ItemTable (key TEXT UNIQUE,value BLOB NOT NULL)")
            .unwrap();
        for (key, value) in [
            ("playback:repeat", "one"),
            ("player:lyrics-visible", "false"),
            ("lyrics-offset:abcdefghijk:lrclib:1", "-0.5"),
            (
                "lyrics-offset:local:0123456789abcdef0123456789abcdef01234567",
                "1.5",
            ),
            ("lyrics-offset:../../invalid", "4"),
            ("lyrics-offset:bcdefghijkl", "Infinity"),
            ("synthetic-unrelated-key", "fixture-only"),
        ] {
            let encoded: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
            connection
                .execute(
                    "INSERT INTO ItemTable VALUES (?1,?2)",
                    rusqlite::params![key, encoded],
                )
                .unwrap();
        }
        drop(connection);
        let original = std::fs::read(&path).unwrap();
        std::fs::write(config.join("repeat.txt"), b"all").unwrap();
        std::fs::write(
            config.join("lyric-offsets.json"),
            br#"{"abcdefghijk:1":2.0}"#,
        )
        .unwrap();
        assert!(import_webkit_ui(&data, &config).unwrap());
        assert_eq!(std::fs::read(config.join("repeat.txt")).unwrap(), b"all");
        assert_eq!(
            std::fs::read(config.join("lyrics-visible.txt")).unwrap(),
            b"false"
        );
        let offsets: BTreeMap<String, f64> =
            serde_json::from_slice(&std::fs::read(config.join("lyric-offsets.json")).unwrap())
                .unwrap();
        assert_eq!(offsets.len(), 2);
        assert_eq!(offsets["abcdefghijk:1"], 2.0);
        assert_eq!(
            offsets["local:0123456789abcdef0123456789abcdef01234567:auto"],
            1.5
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(!import_webkit_ui(&data, &config).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
}
