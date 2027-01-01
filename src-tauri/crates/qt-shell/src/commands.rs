//! The UI can request only these intents. Validate bounds before any service I/O.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
enum Command {
    Initialize,
    MultiHost {
        name: String,
        #[serde(default, rename = "allowRelays")]
        allow_relays: bool,
        #[serde(default)]
        relays: String,
    },
    MultiJoin {
        name: String,
        invitation: String,
        #[serde(default, rename = "allowRelays")]
        allow_relays: bool,
        #[serde(default)]
        relays: String,
    },
    MultiLeave,
    MultiCopy,
    MultiRemove {
        id: String,
    },
    MultiResync,
    #[cfg(feature = "ui-fixtures")]
    MultiFixtureDisconnect,
    #[cfg(feature = "ui-fixtures")]
    MultiFixtureHold,
    #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
    MultiFixturePlay {
        number: u64,
    },
    UpdateCheck,
    UpdateCancel,
    UpdatePreferences {
        automatic: bool,
        notifications: bool,
        previews: bool,
    },
    UpdateDismiss {
        operation: String,
    },
    UpdateInstall {
        version: String,
    },
    BanArtist {
        key: String,
        artist: String,
        #[serde(default)]
        generation: String,
    },
    BanTrack {
        key: String,
        #[serde(default)]
        generation: String,
    },
    UnbanTrack {
        id: String,
    },
    EnableBans {
        enabled: bool,
    },
    Discord {
        id: String,
        enabled: bool,
        local: bool,
    },
    SystemOutput {
        key: String,
    },
    Language {
        code: String,
    },
    Statistics {
        operation: String,
        days: u32,
    },
    Stop,
    RepeatMode {
        mode: String,
    },
    VisualizerActive {
        enabled: bool,
    },
    LyricsVisibility {
        enabled: bool,
    },
    VisualizerPreferences {
        mode: String,
        intensity: f64,
        sensitivity: Option<f64>,
        speed: f64,
    },
    PlaylistPick {
        key: String,
    },
    PlaylistTracks,
    PlaylistList {
        #[serde(default)]
        more: bool,
    },
    PlaylistSearch {
        query: String,
    },
    PlaylistChoose {
        key: String,
    },
    PlaylistClose {
        generation: String,
    },
    PlaylistResetSearch,
    MoreFeed,
    SaveCollection {
        saved: bool,
        generation: String,
    },
    PlaylistCreate {
        title: String,
        #[serde(default)]
        description: String,
        privacy: String,
        #[serde(default)]
        source: String,
        #[serde(default)]
        generation: String,
        #[serde(default, rename = "trackId")]
        track_id: String,
    },
    PlaylistChange {
        change: Value,
        generation: String,
    },
    Like {
        liked: bool,
        id: String,
        generation: String,
    },
    Share {
        key: String,
        #[serde(default)]
        generation: String,
    },
    ShareService {
        youtube: bool,
    },
    Equalizer {
        profiles: super::equalizer::Profiles,
        operation: String,
        name: String,
        revision: String,
    },
    CopyShare,
    OpenShare,
    Diagnostics,
    CopyDiagnostics,
    ExportDiagnostics,
    ExportLogs,
    ClearDiagnostics,
    DismissNotice,
    Lyrics {
        #[serde(default)]
        refresh: bool,
    },
    LyricVersions {
        #[serde(default)]
        query: String,
    },
    LyricPreview {
        id: u64,
    },
    LyricSelect {
        id: u64,
    },
    LyricReset,
    LyricOffset {
        #[serde(default)]
        delta: Option<f64>,
    },
    Settings,
    Login {
        browser: String,
    },
    CancelLogin,
    Logout,
    Theme {
        id: String,
    },
    ThemeSave {
        theme: neisora_core::appearance::Theme,
    },
    ThemeDelete {
        id: String,
    },
    FollowWallpaper {
        enabled: bool,
    },
    PlaylistItem {
        key: String,
        generation: String,
        operation: String,
    },
    AudioOutput {
        id: String,
    },
    AudioRefresh,
    CheckListening {
        generation: String,
    },
    ListeningSync {
        enabled: bool,
    },
    Sleep {
        mode: String,
        #[serde(default)]
        minutes: u32,
    },
    Back,
    Forward,
    Refresh,
    Home,
    Overview,
    Mixes,
    Liked,
    History,
    ClearHistory,
    Library {
        category: String,
    },
    RemoveQueued {
        positions: Vec<usize>,
        generation: String,
    },
    MoveQueued {
        from: usize,
        to: usize,
        generation: String,
    },
    ClearFollowing {
        generation: String,
    },
    MoreQueue {
        generation: String,
    },
    UndoQueue,
    Local {
        #[serde(default)]
        query: String,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        album: String,
    },
    Search {
        query: String,
        #[serde(default)]
        filter: neisora_core::search::Filter,
    },
    BanSearch {
        query: String,
        #[serde(default)]
        filter: neisora_core::search::Filter,
    },
    Details {
        key: String,
        #[serde(default)]
        artist: Option<usize>,
        #[serde(default)]
        album: bool,
        #[serde(default)]
        generation: String,
    },
    Browse {
        key: String,
    },
    Play {
        key: String,
    },
    Enqueue {
        key: String,
        #[serde(default)]
        next: bool,
    },
    Select {
        index: usize,
        generation: String,
    },
    Next,
    Previous,
    Toggle,
    Seek {
        value: f64,
        generation: String,
    },
    Volume {
        value: f64,
    },
    VolumeLive {
        value: f64,
    },
    Repeat,
    Shuffle,
    Artwork {
        image: String,
        #[serde(default)]
        large: bool,
    },
    AddFolder {
        url: String,
    },
    RemoveFolder {
        id: String,
    },
    ScanLocal,
    MoreLocal,
    SmokePlay,
    SmokeRemote,
}

pub(super) fn parse(raw: &[u8]) -> Option<(String, Value, Option<u64>)> {
    let mut value: Value = serde_json::from_slice(raw).ok()?;
    let account = match value.as_object_mut()?.remove("account") {
        Some(value) => Some(value.as_str()?.parse::<u64>().ok()?),
        None => None,
    };
    let command: Command = serde_json::from_value(value.clone()).ok()?;
    let canonical = serde_json::to_value(&command).ok()?;
    if value.as_object()?.keys().any(|key| {
        !canonical
            .as_object()
            .is_some_and(|allowed| allowed.contains_key(key))
    }) {
        return None;
    }
    let bounded = |s: &str, max| s.len() <= max && !s.chars().any(|c| c == '\0');
    let valid = match command {
        Command::MultiHost { name, relays, .. } => {
            neisora_multilistening::protocol::text_valid(&name, 32) && bounded(&relays, 2048)
        }
        Command::MultiJoin {
            name,
            invitation,
            relays,
            ..
        } => {
            neisora_multilistening::protocol::text_valid(&name, 32)
                && bounded(&relays, 2048)
                && bounded(&invitation, 8192)
        }
        Command::MultiRemove { id } => {
            !id.is_empty() && id.len() <= 20 && id.bytes().all(|c| c.is_ascii_digit())
        }
        #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
        Command::MultiFixturePlay { number } => (1..=3).contains(&number),
        Command::UpdateDismiss { operation } => {
            matches!(operation.as_str(), "later" | "skip" | "mute")
        }
        Command::UpdateInstall { version } => bounded(&version, 128) && !version.is_empty(),
        Command::Discord { id, enabled, local } => {
            super::discord::Config { id, enabled, local }.valid()
        }
        Command::Language { code } => matches!(code.as_str(), "ru" | "en"),
        Command::Statistics { operation, days } => {
            matches!(
                operation.as_str(),
                "show" | "hide" | "enable" | "disable" | "clear"
            ) && matches!(days, 1 | 7 | 30 | 365)
        }
        Command::SystemOutput { key } => {
            key.is_empty() || (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        Command::Equalizer {
            profiles,
            operation,
            name,
            revision,
        } => {
            profiles.valid()
                && matches!(
                    operation.as_str(),
                    "edit" | "new" | "select" | "remove" | "link" | "unlink"
                )
                && bounded(&name, 144)
                && revision.parse::<u64>().is_ok()
        }
        Command::RepeatMode { mode } => ["off", "all", "one"].contains(&mode.as_str()),
        Command::VisualizerPreferences {
            mode,
            intensity,
            sensitivity,
            speed,
        } => {
            ["off", "ribbon", "rings", "waves", "orbit", "dunes"].contains(&mode.as_str())
                && sensitivity.is_none_or(|v| (0.0..=1.0).contains(&v))
                && intensity.is_finite()
                && (0.0..=1.0).contains(&intensity)
                && speed.is_finite()
                && (0.5..=2.0).contains(&speed)
        }
        Command::Like { id, generation, .. } => {
            id.len() == 11
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                && generation.parse::<u64>().is_ok()
        }
        Command::Share { key, generation } => {
            bounded(&key, 128) && (key != "current" || generation.parse::<u64>().is_ok())
        }
        Command::CheckListening { generation } | Command::SaveCollection { generation, .. } => {
            generation.parse::<u64>().is_ok()
        }
        Command::PlaylistCreate {
            title,
            description,
            privacy,
            source,
            generation,
            track_id,
        } => {
            !title.trim().is_empty()
                && title.chars().count() <= 150
                && !title
                    .chars()
                    .any(|c| c.is_control() || c == '<' || c == '>')
                && description.chars().count() <= 5000
                && ["PRIVATE", "UNLISTED", "PUBLIC"].contains(&privacy.as_str())
                && ["", "current", "queue", "choice"].contains(&source.as_str())
                && (source.is_empty() || generation.parse::<u64>().is_ok())
                && (source != "current"
                    || track_id.len() == 11
                        && track_id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'))
        }
        Command::PlaylistClose { generation } => generation.parse::<u64>().is_ok(),
        Command::PlaylistChange { change, generation } => {
            generation.parse::<u64>().is_ok()
                && serde_json::from_value::<neisora_core::playlists::Change>(change).is_ok()
        }
        Command::LyricVersions { query } => bounded(&query, 800) && query.chars().count() <= 200,
        Command::LyricPreview { id } | Command::LyricSelect { id } => {
            id > 0 && id <= 9_007_199_254_740_991
        }
        Command::LyricOffset { delta } => delta.is_none_or(|d| d.is_finite() && d.abs() <= 30.0),
        Command::Library { category } => {
            ["playlists", "albums", "songs"].contains(&category.as_str())
        }
        Command::RemoveQueued {
            positions,
            generation,
        } => {
            !positions.is_empty()
                && positions.len() <= 2000
                && positions.iter().all(|i| *i < 100_000)
                && generation.parse::<u64>().is_ok()
        }
        Command::MoveQueued {
            from,
            to,
            generation,
        } => from < 100_000 && to < 100_000 && generation.parse::<u64>().is_ok(),
        Command::ClearFollowing { generation } => generation.parse::<u64>().is_ok(),
        Command::MoreQueue { generation } => generation.parse::<u64>().is_ok(),
        Command::Login { browser } => [
            "native-login",
            "firefox",
            "chrome",
            "chromium",
            "brave",
            "vivaldi",
        ]
        .contains(&browser.as_str()),
        Command::Theme { id } => bounded(&id, 100),
        Command::PlaylistItem {
            key,
            generation,
            operation,
        } => {
            bounded(&key, 256)
                && generation.parse::<u64>().is_ok()
                && ["remove", "up", "down"].contains(&operation.as_str())
        }
        Command::ThemeDelete { id } => bounded(&id, 100) && id.starts_with("custom-"),
        Command::ThemeSave { theme } => {
            bounded(&theme.id, 100)
                && theme.id.starts_with("custom-")
                && !theme.name.trim().is_empty()
                && bounded(&theme.name, 100)
                && [
                    &theme.accent,
                    &theme.background,
                    &theme.surface,
                    &theme.text,
                ]
                .iter()
                .all(|s| {
                    s.len() == 7
                        && s.starts_with('#')
                        && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
                })
        }
        Command::AudioOutput { id } => {
            bounded(&id, 1024) && !id.is_empty() && !id.chars().any(char::is_control)
        }
        Command::Sleep { mode, minutes } => {
            (mode == "off" || mode == "track") && minutes == 0
                || mode == "minutes" && (1..=1440).contains(&minutes)
        }
        Command::Search { query, .. } | Command::PlaylistSearch { query } => {
            !query.trim().is_empty() && bounded(&query, 512)
        }
        Command::BanSearch { query, filter } => {
            bounded(&query, 512)
                && matches!(
                    filter,
                    neisora_core::search::Filter::Songs | neisora_core::search::Filter::Artists
                )
        }
        Command::Details {
            key,
            artist,
            generation,
            ..
        } => {
            bounded(&key, 128)
                && artist.is_none_or(|a| a < 16)
                && (key != "current" || generation.parse::<u64>().is_ok())
        }
        Command::Local {
            query,
            artist,
            album,
        } => [&query, &artist, &album].iter().all(|s| bounded(s, 512)),
        Command::BanArtist {
            key,
            artist,
            generation,
        } => {
            bounded(&artist, 512)
                && !artist.is_empty()
                && bounded(&key, 128)
                && (key != "current" || generation.parse::<u64>().is_ok())
        }
        Command::UnbanTrack { id } => bounded(&id, 1024),
        Command::BanTrack { key, generation } => {
            bounded(&key, 128) && (key != "current" || generation.parse::<u64>().is_ok())
        }
        Command::Play { key }
        | Command::Browse { key }
        | Command::PlaylistPick { key }
        | Command::PlaylistChoose { key } => bounded(&key, 128),
        Command::Enqueue { key, next } => {
            let _ = next;
            bounded(&key, 128)
        }
        Command::Select { index, generation } => {
            index < 100_000 && generation.parse::<u64>().is_ok()
        }
        Command::Seek { value, generation } => {
            value.is_finite()
                && (0.0..=604800.0).contains(&value)
                && generation.parse::<u64>().is_ok()
        }
        Command::Volume { value } | Command::VolumeLive { value } => {
            value.is_finite() && (0.0..=100.0).contains(&value)
        }
        Command::Artwork { image, .. } => bounded(&image, 16 * 1024),
        Command::AddFolder { url } => {
            bounded(&url, 16 * 1024)
                && url::Url::parse(&url).is_ok_and(|u| {
                    u.scheme() == "file"
                        && u.query().is_none()
                        && u.fragment().is_none()
                        && u.to_file_path().is_ok()
                })
        }
        Command::RemoveFolder { id } => id.len() == 40 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        _ => true,
    };
    if !valid {
        return None;
    }
    Some((value["action"].as_str()?.to_owned(), value, account))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensitivity_bounds_and_legacy_preferences() {
        for (value, allowed) in [
            (-0.1, false),
            (0., true),
            (0.45, true),
            (1., true),
            (1.01, false),
        ] {
            let cmd = serde_json::json!({"action":"visualizer-preferences","mode":"waves","speed":1,"intensity":0.55,"sensitivity":value});
            assert_eq!(parse(cmd.to_string().as_bytes()).is_some(), allowed);
        }
        let old: neisora_core::appearance::VisualizerPreferences =
            serde_json::from_str(r#"{"mode":"dunes","intensity":0.8,"speed":1.2}"#).unwrap();
        assert_eq!(
            (old.sensitivity, old.intensity, old.speed),
            (0.45, 0.8, 1.2)
        );
    }

    #[test]
    fn rejects_unknown_commands_nonlocal_folders_and_invalid_payloads_before_io() {
        for raw in [
            r#"{"action":"run","path":"/bin/sh"}"#,
            r#"{"action":"add-folder","url":"https://outside.invalid/music"}"#,
            r#"{"action":"select","index":-1,"generation":"1"}"#,
            r#"{"action":"volume","value":101}"#,
            r#"{"action":"home","injected":true}"#,
            r#"{"action":"home","account":1}"#,
            r#"{"action":"home","account":"invalid"}"#,
            r#"{"action":"like","liked":true,"id":"short","generation":"1"}"#,
            r#"{"action":"playlist-change","generation":"1","change":{"action":"delete","playlistId":"PLtest","extra":true}}"#,
            r##"{"action":"theme-save","theme":{"id":"custom-test","name":"Fixture","accent":"#wrong!","background":"#000000","surface":"#111111","text":"#ffffff"}}"##,
            r#"{"action":"theme-delete","id":"violet"}"#,
            r#"{"action":"playlist-item","key":"1:0:1","generation":"1","operation":"execute"}"#,
            r#"{"action":"more-queue","generation":"invalid"}"#,
            r#"{"action":"playlist-close"}"#,
            r#"{"action":"playlist-close","generation":"invalid"}"#,
            r#"{"action":"seek","value":12}"#,
            r#"{"action":"seek","value":12,"generation":"invalid"}"#,
            r#"{"action":"seek","value":-1,"generation":"1"}"#,
        ] {
            assert!(
                parse(raw.as_bytes()).is_none(),
                "accepted synthetic payload: {raw}"
            );
        }
        assert_eq!(
            parse(br#"{"action":"home","account":"2"}"#).unwrap().2,
            Some(2)
        );
        assert!(parse(br#"{"action":"local","query":"test"}"#).is_some());
        assert!(parse(br#"{"action":"playlist-close","generation":"17"}"#).is_some());
        assert!(parse(br#"{"action":"seek","value":12,"generation":"1"}"#).is_some());
        let dir = std::env::temp_dir().join("synthetic-music");
        let folder = url::Url::from_file_path(dir).unwrap();
        let command = serde_json::json!({"action":"add-folder","url":folder.as_str()});
        assert!(parse(command.to_string().as_bytes()).is_some());
    }
}

#[cfg(test)]
mod multi_tests {
    use super::*;
    #[test]
    fn room_commands_are_explicit_and_bounded() {
        assert!(parse(br#"{"action":"multi-host","name":"Host"}"#).is_some());
        assert!(parse(br#"{"action":"multi-host","name":"Host","allowRelays":true}"#).is_some());
        assert!(parse(br#"{"action":"multi-host","name":"Host","allowRelays":"true"}"#).is_none());
        assert!(
            parse(br#"{"action":"multi-host","name":"Host","url":"https://unexpected/"}"#)
                .is_none()
        );
        assert!(parse(br#"{"action":"multi-remove","id":"../../x"}"#).is_none());
        let oversized=serde_json::to_vec(&serde_json::json!({"action":"multi-join","name":"Guest","invitation":"a".repeat(8193)})).unwrap();
        assert!(parse(&oversized).is_none());
        assert!(parse(br#"{"action":"multi-remote-control","command":"pause"}"#).is_none());
    }
}

#[test]
fn catalog_and_navigation_commands_are_typed_and_bounded() {
    for raw in [
        r#"{"action":"search","query":"Synthetic","filter":"artists"}"#,
        r#"{"action":"search","query":"Synthetic","filter":"albums"}"#,
        r#"{"action":"ban-search","query":"","filter":"songs"}"#,
        r#"{"action":"details","key":"current","generation":"2","artist":0}"#,
    ] {
        assert!(parse(raw.as_bytes()).is_some(), "{raw}")
    }
    for raw in [
        r#"{"action":"search","query":"Synthetic","filter":"arbitrary"}"#,
        r#"{"action":"ban-search","query":"Synthetic","filter":"albums"}"#,
        r#"{"action":"details","key":"current","artist":0}"#,
        r#"{"action":"details","key":"row","artist":16}"#,
        r#"{"action":"details","key":"row","endpoint":{"url":"https://outside.invalid"}}"#,
    ] {
        assert!(parse(raw.as_bytes()).is_none(), "{raw}")
    }
}
