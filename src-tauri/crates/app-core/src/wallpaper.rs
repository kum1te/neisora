//! In-process Linux desktop wallpaper discovery and change notifications.
//!
//! This intentionally supports desktop settings stores directly. It never
//! shells out to a desktop utility or accepts remote wallpaper URLs.

use std::{io::Read, path::PathBuf};

const CONFIG_LIMIT: u64 = 1024 * 1024;

fn bounded_text(path: &std::path::Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(CONFIG_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > CONFIG_LIMIT {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn local_path(value: &str) -> Option<PathBuf> {
    if value.starts_with("file:") {
        let url = reqwest::Url::parse(value).ok()?;
        if url
            .host_str()
            .is_some_and(|host| !host.is_empty() && host != "localhost")
        {
            return None;
        }
        return url.to_file_path().ok();
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

fn hyprland_path(config: &str) -> Option<PathBuf> {
    serde_json::from_str::<serde_json::Value>(config)
        .ok()?
        .pointer("/background/wallpaperPath")
        .and_then(serde_json::Value::as_str)
        .and_then(local_path)
}

fn plasma_path(config: &str) -> Option<PathBuf> {
    let mut image_section = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            image_section = line.contains("[Wallpaper][org.kde.image][General]");
        }
        if image_section {
            if let Some(value) = line.strip_prefix("Image=") {
                if let Some(path) = local_path(value) {
                    return Some(path);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn gsettings(schema_id: &str, key: &str) -> Option<String> {
    use gio::{prelude::*, SettingsSchemaSource};
    let schema = SettingsSchemaSource::default()?.lookup(schema_id, true)?;
    if !schema.has_key(key) {
        return None;
    }
    let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    Some(settings.string(key).to_string())
}

#[cfg(target_os = "linux")]
fn gnome_path(desktop: &str) -> Option<PathBuf> {
    let schema_id = if desktop.contains("cinnamon") {
        "org.cinnamon.desktop.background"
    } else if desktop.contains("mate") {
        "org.mate.background"
    } else {
        "org.gnome.desktop.background"
    };
    let dark =
        gsettings("org.gnome.desktop.interface", "color-scheme").as_deref() == Some("prefer-dark");
    let keys = if desktop.contains("mate") {
        ["picture-filename", ""]
    } else if dark {
        ["picture-uri-dark", "picture-uri"]
    } else {
        ["picture-uri", "picture-uri-dark"]
    };
    keys.into_iter()
        .filter(|key| !key.is_empty())
        .find_map(|key| gsettings(schema_id, key).and_then(|value| local_path(&value)))
}

#[cfg(not(target_os = "linux"))]
fn gnome_path(_desktop: &str) -> Option<PathBuf> {
    None
}

/// Resolve a local wallpaper path from supported Linux desktop settings.
pub fn current_path() -> Result<PathBuf, String> {
    let config_dir = dirs::config_dir().ok_or("Не найден каталог настроек рабочего стола")?;
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();

    if desktop.contains("hypr") || desktop.is_empty() {
        if let Some(path) = bounded_text(&config_dir.join("illogical-impulse/config.json"))
            .as_deref()
            .and_then(hyprland_path)
        {
            return Ok(path);
        }
    }

    if desktop.contains("gnome")
        || desktop.contains("unity")
        || desktop.contains("cinnamon")
        || desktop.contains("mate")
    {
        if let Some(path) = gnome_path(&desktop) {
            return Ok(path);
        }
    }

    if desktop.contains("kde") {
        if let Some(path) =
            bounded_text(&config_dir.join("plasma-org.kde.plasma.desktop-appletsrc"))
                .as_deref()
                .and_then(plasma_path)
        {
            return Ok(path);
        }
    }

    Err("Не удалось определить локальные обои этого рабочего стола".into())
}

pub struct WallpaperChanges {
    _watcher: notify::RecommendedWatcher,
    receiver: tokio::sync::mpsc::Receiver<()>,
}

impl WallpaperChanges {
    pub async fn changed(&mut self) -> Option<()> {
        self.receiver.recv().await?;
        // Atomic saves can deliver separate rename-to and paired rename events.
        // Consume a short burst before re-reading the final file once.
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        while self.receiver.try_recv().is_ok() {}
        Some(())
    }
}

/// Watch the relevant local desktop settings file without polling or spawning
/// a helper process. The watcher lives as long as the returned value.
pub fn watch_changes() -> Result<WallpaperChanges, String> {
    let config_dir = dirs::config_dir().ok_or("Не найден каталог настроек рабочего стола")?;
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut targets = Vec::new();
    if desktop.contains("hypr") || desktop.is_empty() {
        targets.push(config_dir.join("illogical-impulse/config.json"));
    }
    if desktop.contains("kde") {
        targets.push(config_dir.join("plasma-org.kde.plasma.desktop-appletsrc"));
    }
    if desktop.contains("gnome")
        || desktop.contains("unity")
        || desktop.contains("cinnamon")
        || desktop.contains("mate")
    {
        targets.push(config_dir.join("dconf/user"));
    }
    watch_targets(targets)
}

fn watch_targets(targets: Vec<PathBuf>) -> Result<WallpaperChanges, String> {
    use notify::{EventKind, Watcher};
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let settings_paths = targets.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading desktop settings generates Access events too. Forwarding them
        // would make refresh -> read -> refresh loop forever. Keep directory
        // watches for atomic replacement, but only react to the settings file.
        let changed = event.is_ok_and(|event| {
            event.need_rescan()
                || (matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) && event.paths.iter().any(|path| settings_paths.contains(path)))
        });
        if changed {
            let _ = sender.try_send(());
        }
    })
    .map_err(|_| "Не удалось следить за настройками обоев")?;
    let mut watched = 0;
    for target in targets {
        // Watch the containing directory because desktop settings are often
        // written with atomic rename, which replaces the watched inode.
        let Some(path) = target.parent().filter(|parent| parent.is_dir()) else {
            continue;
        };
        if watcher
            .watch(path, notify::RecursiveMode::NonRecursive)
            .is_ok()
        {
            watched += 1;
        }
    }
    if watched == 0 {
        return Err("Нет поддерживаемого локального wallpaper settings file".into());
    }
    Ok(WallpaperChanges {
        _watcher: watcher,
        receiver,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn settings_reads_do_not_refresh_but_atomic_replacements_do() {
        use std::time::{Duration, SystemTime, UNIX_EPOCH};
        struct Directory(PathBuf);
        impl Drop for Directory {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let directory = Directory(std::env::temp_dir().join(format!(
            "neisora-wallpaper-watch-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        )));
        std::fs::create_dir(&directory.0).unwrap();
        let target = directory.0.join("config.json");
        std::fs::write(&target, b"original").unwrap();
        let mut changes = watch_targets(vec![target.clone()]).unwrap();
        for _ in 0..10 {
            std::fs::read(&target).unwrap();
        }
        std::fs::write(directory.0.join("unrelated.json"), b"unrelated").unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(200), changes.changed())
                .await
                .is_err()
        );

        let replacement = directory.0.join("replacement.tmp");
        std::fs::write(&replacement, b"replaced").unwrap();
        std::fs::rename(replacement, &target).unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), changes.changed())
                .await
                .unwrap(),
            Some(())
        );
        std::fs::read(&target).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(200), changes.changed())
                .await
                .is_err()
        );

        std::fs::write(&target, b"modified").unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), changes.changed())
                .await
                .unwrap(),
            Some(())
        );
    }

    fn sample_wallpaper() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Music\wall paper.jpg")
        } else {
            PathBuf::from("/tmp/wall paper.jpg")
        }
    }

    #[test]
    fn hyprland_json_accepts_only_local_absolute_paths() {
        let path = sample_wallpaper();
        let url = reqwest::Url::from_file_path(&path).unwrap();
        for value in [path.to_str().unwrap(), url.as_str()] {
            let config = serde_json::json!({"background":{"wallpaperPath":value}});
            assert_eq!(hyprland_path(&config.to_string()).as_ref(), Some(&path));
        }
        for value in [
            r#"{"background":{"wallpaperPath":"https://example.org/wall.jpg"}}"#,
            r#"{"background":{"wallpaperPath":"relative.jpg"}}"#,
            r#"{"background":{"wallpaperPath":"file://example.org/wall.jpg"}}"#,
            "{invalid",
        ] {
            assert!(hyprland_path(value).is_none());
        }
    }

    #[test]
    fn plasma_reads_only_image_wallpaper_section() {
        let path = sample_wallpaper();
        let url = reqwest::Url::from_file_path(&path).unwrap();
        let config=format!("[Other]\nImage={url}\n[Containments][4][Wallpaper][org.kde.image][General]\nImage={url}\n");
        assert_eq!(plasma_path(&config), Some(path));
        assert!(plasma_path(&format!("[Other]\nImage={url}")).is_none());
        assert!(plasma_path("[Other]\nImage=/wrong.jpg").is_none());
    }
}
