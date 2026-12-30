//! Release discovery has its own credential-free HTTP client.
//! Discovering a release never downloads or starts an executable.
pub mod download;
pub mod install;
pub mod signed;

use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const RELEASES: &str = "https://api.github.com/repos/kum1te/neisora/releases?per_page=30";
const LATEST: &str = "https://api.github.com/repos/kum1te/neisora/releases/latest";
const RELEASE_PREFIX: &str = "https://github.com/kum1te/neisora/releases/";
const MAX_RELEASES_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Package {
    WindowsInstaller,
    WindowsPortable,
    LinuxAppImage,
    LinuxPortable,
    MacArm,
}
impl Package {
    fn suffix(self) -> &'static str {
        match self {
            Self::WindowsInstaller => "windows-x64-setup.exe",
            Self::WindowsPortable => "windows-x64-portable.zip",
            Self::LinuxAppImage => "linux-x64.AppImage",
            Self::LinuxPortable => "linux-x64-portable.tar.gz",
            Self::MacArm => "macos-arm64.dmg",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Available {
    pub version: String,
    pub page: String,
    pub notes: String,
    pub filename: String,
    pub url: String,
    pub size: u64,
    /// Integrity metadata supplied by the official GitHub release API.
    /// This does not replace publisher signature verification at installation.
    pub sha256: String,
}

fn select(
    releases: Vec<Release>,
    current: &str,
    package: Package,
    previews: bool,
) -> Result<Option<Available>, &'static str> {
    let current = Version::parse(current).map_err(|_| "Некорректная версия приложения")?;
    let mut candidates: Vec<_> = releases
        .into_iter()
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            if version <= current
                || release.draft
                || (!previews && (release.prerelease || !version.pre.is_empty()))
            {
                return None;
            }
            Some((version, release))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    // Do not suggest an older release when the newest one lacks a valid package.
    let Some((version, release)) = candidates.into_iter().next() else {
        return Ok(None);
    };
    let page = format!("{RELEASE_PREFIX}tag/{}", release.tag_name);
    if release.html_url != page {
        return Err("Неожиданный адрес выпуска");
    }
    let filename = format!("neisora-{version}-{}", package.suffix());
    let expected = format!("{RELEASE_PREFIX}download/{}/{filename}", release.tag_name);
    let mut assets = release.assets.into_iter().filter(|a| a.name == filename);
    let asset = assets
        .next()
        .ok_or("В выпуске пока нет сборки для этой платформы")?;
    if assets.next().is_some()
        || asset.browser_download_url != expected
        || !(1024..=2 * 1024 * 1024 * 1024_u64).contains(&asset.size)
    {
        return Err("Некорректный пакет обновления");
    }
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("У пакета обновления нет контрольной суммы")?
        .to_ascii_lowercase();
    Ok(Some(Available {
        version: version.to_string(),
        page,
        notes: release
            .body
            .unwrap_or_default()
            .chars()
            .take(24000)
            .collect(),
        filename,
        url: expected,
        size: asset.size,
        sha256,
    }))
}

/// Bounded, read-only discovery. Does not share cookies, headers or Google context.
pub async fn check(
    current: &str,
    package: Package,
    previews: bool,
) -> Result<Option<Available>, String> {
    Version::parse(current).map_err(|_| "Некорректная версия приложения".to_owned())?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent("neisora-update-check")
        .build()
        .map_err(|_| "Не удалось проверить обновления")?;
    let response = client
        .get(if previews { RELEASES } else { LATEST })
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| "Не удалось проверить обновления")?;
    let data: Vec<Release> = if previews {
        crate::network::json(response, MAX_RELEASES_BYTES).await?
    } else {
        vec![crate::network::json(response, MAX_RELEASES_BYTES).await?]
    };
    select(data, current, package, previews).map_err(str::to_owned)
}

/// Cached release metadata is revalidated before presentation. Installation
/// still requires a fresh publisher signature and the signed artifact digest.
pub fn cached(
    directory: &std::path::Path,
    current: &str,
    package: Package,
    previews: bool,
) -> Option<Available> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(directory.join("update-candidate.json"))
        .ok()?
        .take(128 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 128 * 1024 {
        return None;
    }
    let a: Available = serde_json::from_slice(&bytes).ok()?;
    let version = Version::parse(&a.version).ok()?;
    let release = Release {
        tag_name: format!("v{}", a.version),
        draft: false,
        prerelease: !version.pre.is_empty(),
        html_url: a.page,
        body: Some(a.notes),
        assets: vec![Asset {
            name: a.filename,
            browser_download_url: a.url,
            size: a.size,
            digest: Some(format!("sha256:{}", a.sha256)),
        }],
    };
    select(vec![release], current, package, previews)
        .ok()
        .flatten()
}
pub fn save_cached(
    directory: &std::path::Path,
    candidate: Option<&Available>,
) -> Result<(), String> {
    let file = directory.join("update-candidate.json");
    match candidate {
        Some(a) => crate::api::private_write(
            &file,
            &serde_json::to_vec(a).map_err(|_| "Не удалось сохранить обновление")?,
        ),
        None => match std::fs::remove_file(file) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Не удалось сохранить настройки обновлений".into()),
        },
    }
}

/// User decisions survive restarts. A manual check bypasses the daily schedule,
/// while notifications always respect mute, snooze and the skipped version.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub automatic: bool,
    pub notifications: bool,
    pub previews: bool,
    pub last_check: u64,
    pub remind_after: u64,
    pub skipped_version: Option<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            automatic: true,
            notifications: true,
            previews: false,
            last_check: 0,
            remind_after: 0,
            skipped_version: None,
        }
    }
}
impl Preferences {
    pub fn read(directory: &std::path::Path) -> Self {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(directory.join("updates.json"))
            .ok()
            .and_then(|f| f.take(8193).read_to_end(&mut bytes).ok())
            .filter(|n| *n <= 8192)
            .and_then(|_| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|p| p.valid())
            .unwrap_or_default()
    }
    fn valid(&self) -> bool {
        self.skipped_version
            .as_ref()
            .is_none_or(|v| v.len() <= 128 && Version::parse(v).is_ok())
    }
    pub fn save(&self, directory: &std::path::Path) -> Result<(), String> {
        if !self.valid() {
            return Err("Проверь настройки обновлений".into());
        }
        let bytes =
            serde_json::to_vec(self).map_err(|_| "Не удалось сохранить настройки обновлений")?;
        crate::api::private_write(&directory.join("updates.json"), &bytes)
    }
    pub fn due(&self, now: u64, manual: bool) -> bool {
        manual
            || (self.automatic
                && (self.last_check == 0 || now.saturating_sub(self.last_check) >= 86400))
    }
    pub fn show(&self, version: &str, now: u64) -> bool {
        self.notifications
            && now >= self.remind_after
            && self.skipped_version.as_deref() != Some(version)
    }
    pub fn remind_tomorrow(&mut self, now: u64) {
        self.remind_after = now.saturating_add(86400);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn fixture(version: &str) -> Value {
        let tag = format!("v{version}");
        let file = format!("neisora-{version}-linux-x64.AppImage");
        json!({"tag_name":tag,"draft":false,"prerelease":false,
          "html_url":format!("{RELEASE_PREFIX}tag/{tag}"),"body":"Release notes",
          "assets":[{"name":file,"size":12345,"digest":format!("sha256:{}","ab".repeat(32)),
          "browser_download_url":format!("{RELEASE_PREFIX}download/{tag}/{file}")}]})
    }
    fn choose(
        items: Vec<Value>,
        current: &str,
        previews: bool,
    ) -> Result<Option<Available>, String> {
        select(
            serde_json::from_value(json!(items)).unwrap(),
            current,
            Package::LinuxAppImage,
            previews,
        )
        .map_err(str::to_owned)
    }
    #[test]
    fn cached_release_is_validated_against_platform_channel_and_current_version() {
        let dir = tempfile::tempdir().unwrap();
        let a = choose(vec![fixture("2.1.0")], "2.0.3", false)
            .unwrap()
            .unwrap();
        save_cached(dir.path(), Some(&a)).unwrap();
        assert!(cached(dir.path(), "2.0.3", Package::LinuxAppImage, false).is_some());
        assert!(cached(dir.path(), "2.1.0", Package::LinuxAppImage, false).is_none());
        assert!(cached(dir.path(), "2.0.3", Package::WindowsPortable, false).is_none());
        let mut bad = a;
        bad.url = "https://example.org/program".into();
        save_cached(dir.path(), Some(&bad)).unwrap();
        assert!(cached(dir.path(), "2.0.3", Package::LinuxAppImage, false).is_none());
        save_cached(dir.path(), None).unwrap();
    }
    #[test]
    fn decisions_survive_restart_and_manual_checks_ignore_daily_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Preferences::read(dir.path());
        assert!(p.due(100, true) && p.due(100, false));
        p.last_check = 100;
        assert!(!p.due(101, false) && p.due(86500, false));
        assert!(!p.due(99, false)); // clock went backwards
        p.automatic = false;
        assert!(p.due(200, true) && !p.due(100000, false));
        p.skipped_version = Some("2.1.0".into());
        p.remind_tomorrow(100);
        assert!(!p.show("2.2.0", 101));
        assert!(!p.show("2.1.0", 86500) && p.show("2.2.0", 86500));
        p.notifications = false;
        p.save(dir.path()).unwrap();
        let saved = Preferences::read(dir.path());
        assert!(!saved.notifications && !saved.automatic);
        assert_eq!(saved.skipped_version.as_deref(), Some("2.1.0"));
        assert!(!saved.show("2.3.0", 1000000));
        p.skipped_version = Some("../../invalid".into());
        assert!(p.save(dir.path()).is_err());
    }
    #[test]
    fn uses_semantic_versions_and_excludes_prereleases_by_default() {
        let items = vec![
            fixture("2.9.0"),
            fixture("2.10.0"),
            fixture("3.0.0-alpha.1"),
        ];
        assert_eq!(
            choose(items.clone(), "2.8.0", false)
                .unwrap()
                .unwrap()
                .version,
            "2.10.0"
        );
        assert_eq!(
            choose(items, "2.8.0", true).unwrap().unwrap().version,
            "3.0.0-alpha.1"
        );
        assert!(choose(vec![fixture("2.0.3")], "2.1.0-alpha.1", false)
            .unwrap()
            .is_none());
        assert!(choose(vec![fixture("2.1.0")], "2.1.0", true)
            .unwrap()
            .is_none());
        assert!(choose(vec![], "invalid", false).is_err());
    }
    #[test]
    fn rejects_foreign_urls_missing_digests_and_ambiguous_assets() {
        let mut release = fixture("2.1.0");
        release["assets"][0]["browser_download_url"] = json!("https://example.org/program");
        assert!(choose(vec![release], "2.0.3", false).is_err());
        let mut release = fixture("2.1.0");
        release["assets"][0]["digest"] = Value::Null;
        assert!(choose(vec![release], "2.0.3", false).is_err());
        let mut release = fixture("2.1.0");
        let duplicate = release["assets"][0].clone();
        release["assets"].as_array_mut().unwrap().push(duplicate);
        assert!(choose(vec![release], "2.0.3", false).is_err());
    }
    #[test]
    fn never_falls_back_to_old_packages_when_newest_is_incomplete() {
        let mut newest = fixture("2.2.0");
        newest["assets"] = json!([]);
        assert!(choose(vec![fixture("2.1.0"), newest], "2.0.3", false).is_err());
        let mut draft = fixture("9.0.0");
        draft["draft"] = json!(true);
        assert!(choose(vec![draft], "2.0.3", true).unwrap().is_none());
    }
}
