//! Optional Discord Rich Presence for the Qt shell. Only the worker
//! touches IPC. Playback sends a latest-value snapshot, never a queue of ticks.
use super::{state, Item};
use neisora_player::player::PlayerState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
use tokio::net::windows::named_pipe::NamedPipeClient as IpcStream;
#[cfg(unix)]
use tokio::net::UnixStream as IpcStream;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
    time::{sleep, timeout},
};

// Discord snowflakes must stay strings across the QML boundary.
const APPLICATION_ID: &str = "1581729487677030604";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub id: String,
    pub enabled: bool,
    pub local: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            id: APPLICATION_ID.into(),
            enabled: false,
            local: false,
        }
    }
}
impl Config {
    pub fn valid(&self) -> bool {
        (!self.enabled && self.id.is_empty())
            || ((17..=20).contains(&self.id.len())
                && !self.id.starts_with('0')
                && self.id.bytes().all(|b| b.is_ascii_digit())
                && self.id.parse::<u64>().is_ok())
    }
}

#[derive(Clone, Debug)]
struct Song {
    app: String,
    generation: u64,
    start: u64,
    duration: u64,
    activity: Value,
}
#[derive(Clone, Debug, Default)]
enum Desired {
    #[default]
    Idle,
    Playing(Song),
    Exit,
}
fn label(raw: &str) -> String {
    let mut s = String::new();
    for c in raw.trim().chars().filter(|c| !c.is_control()) {
        if s.len() + c.len_utf8() > 128 {
            break;
        }
        s.push(c);
    }
    s
}
// Only accept public artwork paths. Do not pass through arbitrary provider URLs.
fn public_cover(raw: &str) -> Option<&str> {
    if raw.len() > 512 || !raw.starts_with("https://") {
        return None;
    }
    let url = url::Url::parse(raw).ok()?;
    if url.as_str() != raw
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().strip_prefix('/')?;
    match url.host_str()? {
        "lh3.googleusercontent.com" | "lh3.ggpht.com" => {
            let (key, size) = path.split_once("=w")?;
            let (w, h) = size.split_once("-h")?;
            let h = h.split('-').next()?;
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                || w != h
                || w.parse::<u32>().ok()? == 0
                || !size.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            {
                return None;
            }
        }
        "cdn-images.dzcdn.net" => {
            let (key, file) = path.strip_prefix("images/cover/")?.split_once('/')?;
            let (w, h) = file.split_once('-')?.0.split_once('x')?;
            if key.len() != 32
                || !key.bytes().all(|c| c.is_ascii_hexdigit())
                || w != h
                || w.parse::<u32>().ok()? == 0
                || !file
                    .strip_suffix(".jpg")?
                    .bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'-' | b'x'))
            {
                return None;
            }
        }
        _ => return None,
    }
    Some(raw)
}

fn activity(item: &Item, start: u64, duration: u64, cover: Option<&str>) -> Value {
    let title = label(&item.title);
    let artist = label(item.subtitle.split('•').next().unwrap_or_default());
    let mut a = json!({"type":2,"details":if title.is_empty(){"neisora"}else{&title},"timestamps":{"start":start}});
    if duration > 0 {
        a["timestamps"]["end"] = json!(start.saturating_add(duration));
    }
    if !artist.is_empty() {
        a["state"] = json!(artist);
    }
    let id = &item.id;
    // Never forward file paths, provider endpoints, signed streams or private image URLs.
    if item.source.as_deref() != Some("local")
        && id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        let image = cover
            .or_else(|| public_cover(&item.image))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
        a["assets"] = json!({"large_image":image});
        a["buttons"] = json!([{"label":"YouTube Music","url":format!("https://music.youtube.com/watch?v={id}")}]);
    }
    a
}

pub(super) struct Discord {
    config: Mutex<Config>,
    cover: Mutex<Option<(u64, String)>>,
    path: PathBuf,
    tx: watch::Sender<Desired>,
    worker: Mutex<Option<tokio::task::JoinHandle<()>>>,
}
impl Discord {
    pub fn new(dir: &Path, rt: &tokio::runtime::Runtime) -> Self {
        let path = dir.join("discord.json");
        let config = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= 256)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|b| serde_json::from_slice::<Config>(&b).ok())
            .filter(|cfg| cfg.valid() && !cfg.id.is_empty())
            .unwrap_or_default();
        let (tx, rx) = watch::channel(Desired::Idle);
        let worker = rt.spawn(run(rx));
        Self {
            config: Mutex::new(config),
            path,
            tx,
            cover: Mutex::new(None),
            worker: Mutex::new(Some(worker)),
        }
    }
    pub fn publish(&self) {
        state(json!({"discord":&*self.config.lock().unwrap(),"discordDefaultId":APPLICATION_ID}));
    }
    pub fn save(&self, mut next: Config) -> Result<(), String> {
        if !next.valid() {
            return Err("Проверь Application ID".into());
        }
        if next.id.is_empty() {
            next.id = APPLICATION_ID.into();
        }
        let mut cfg = self.config.lock().unwrap();
        neisora_core::api::private_write(
            &self.path,
            &serde_json::to_vec(&next).map_err(|e| e.to_string())?,
        )?;
        *cfg = next;
        self.clear();
        state(json!({"discord":&*cfg,"discordError":false}));
        Ok(())
    }
    pub fn clear(&self) {
        self.tx.send_if_modified(|d| {
            if matches!(d, Desired::Playing(_)) {
                *d = Desired::Idle;
                true
            } else {
                false
            }
        });
    }
    // Keep a late catalog match across pause, seek and RPC reconnect.
    pub fn upgrade_cover(&self, generation: u64, raw: &str, still_current: impl FnOnce() -> bool) {
        let Some(image) = public_cover(raw) else {
            return;
        };
        self.tx.send_if_modified(|d| {
            if !still_current() {
                return false;
            }
            *self.cover.lock().unwrap() = Some((generation, image.to_owned()));
            let Desired::Playing(song) = d else {
                return false;
            };
            if song.generation != generation {
                return false;
            }
            let Some(old) = song.activity.pointer_mut("/assets/large_image") else {
                return false;
            };
            if old.as_str() == Some(image) {
                return false;
            }
            *old = json!(image);
            true
        });
    }
    pub fn sample(
        &self,
        generation: u64,
        item: Option<&Item>,
        v: &PlayerState,
        still_current: impl FnOnce() -> bool,
    ) {
        let cfg = self.config.lock().unwrap();
        if !cfg.enabled {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let start = now.saturating_sub(v.position.round() as u64);
        let duration = v.duration.round() as u64;
        self.tx.send_if_modified(|d| {
            if matches!(d, Desired::Exit) || !still_current() {
                return false;
            }
            let Some(item) = item.filter(|i| {
                v.active
                    && !v.paused
                    && !v.buffering
                    && (cfg.local || i.source.as_deref() != Some("local"))
            }) else {
                if matches!(d, Desired::Idle) {
                    return false;
                }
                *d = Desired::Idle;
                return true;
            };
            if let Desired::Playing(old) = d {
                if old.generation == generation
                    && old.app == cfg.id
                    && old.start.abs_diff(start) <= 2
                    && old.duration == duration
                {
                    return false;
                }
            }
            let cached = self.cover.lock().unwrap();
            let cover = cached
                .as_ref()
                .filter(|(g, _)| *g == generation)
                .map(|(_, image)| image.as_str());
            *d = Desired::Playing(Song {
                app: cfg.id.clone(),
                generation,
                start,
                duration,
                activity: activity(item, start, duration, cover),
            });
            true
        });
    }
    pub async fn shutdown(&self) {
        self.tx.send_replace(Desired::Exit);
        let task = self.worker.lock().unwrap().take();
        if let Some(task) = task {
            let _ = timeout(Duration::from_millis(450), task).await;
        }
    }
}

const DEADLINE: Duration = Duration::from_secs(3);
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
async fn send(s: &mut IpcStream, op: u32, body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(body.len() + 8);
    frame.extend(op.to_le_bytes());
    frame.extend((body.len() as u32).to_le_bytes());
    frame.extend(body);
    s.write_all(&frame).await
}
async fn packet(s: &mut IpcStream) -> io::Result<Value> {
    let first = s.read_u8().await?;
    remainder(s, first).await
}
async fn remainder(s: &mut IpcStream, first: u8) -> io::Result<Value> {
    let mut op = [first; 4];
    s.read_exact(&mut op[1..]).await?;
    let op = u32::from_le_bytes(op);
    let len = s.read_u32_le().await?;
    if len > 65536 {
        return Err(invalid());
    }
    let mut b = vec![0; len as usize];
    s.read_exact(&mut b).await?;
    match op {
        1 => serde_json::from_slice(&b).map_err(|_| invalid()),
        3 => {
            send(s, 4, &b).await?;
            Ok(Value::Null)
        }
        4 => Ok(Value::Null),
        _ => Err(invalid()),
    }
}
async fn handshake(s: &mut IpcStream, id: &str) -> io::Result<()> {
    send(s, 0, json!({"v":1,"client_id":id}).to_string().as_bytes()).await?;
    loop {
        let event = packet(s).await?;
        if event["evt"] == "READY" {
            return Ok(());
        }
        if !event.is_null() {
            return Err(invalid());
        }
    }
}
#[cfg(windows)]
async fn connect() -> io::Result<IpcStream> {
    use tokio::net::windows::named_pipe::ClientOptions;
    for n in 0..10 {
        if let Ok(pipe) = ClientOptions::new().open(format!(r"\\.\pipe\discord-ipc-{n}")) {
            if neisora_core::platform::windows::same_user_pipe(&pipe).unwrap_or(false) {
                return Ok(pipe);
            }
        }
    }
    Err(io::ErrorKind::NotFound.into())
}
#[cfg(unix)]
async fn connect() -> io::Result<IpcStream> {
    let uid = neisora_core::platform::effective_uid();
    #[cfg(target_os = "linux")]
    let dirs = {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
        [
            runtime.clone(),
            runtime.join("app/com.discordapp.Discord"),
            runtime.join("snap.discord"),
        ]
    };
    #[cfg(not(target_os = "linux"))]
    let dirs = [std::env::temp_dir(), PathBuf::from("/tmp")];
    for dir in dirs {
        for n in 0..10 {
            if let Ok(s) = IpcStream::connect(dir.join(format!("discord-ipc-{n}"))).await {
                if s.peer_cred()?.uid() == uid {
                    return Ok(s);
                }
            }
        }
    }
    Err(io::ErrorKind::NotFound.into())
}
fn status(code: &str) {
    state(json!({"discordStatus":code}));
}
async fn set(s: &mut IpcStream, activity: &Value, nonce: u64) -> io::Result<()> {
    let nonce = nonce.to_string();
    let payload = json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":activity},"nonce":nonce});
    send(s, 1, payload.to_string().as_bytes()).await?;
    loop {
        let event = packet(s).await?;
        if event["evt"] == "ERROR" {
            return Err(invalid());
        }
        if event["nonce"] == nonce && event["cmd"] == "SET_ACTIVITY" {
            return Ok(());
        }
    }
}
async fn session(s: &mut IpcStream, id: &str, rx: &mut watch::Receiver<Desired>) -> io::Result<()> {
    timeout(DEADLINE, handshake(s, id)).await??;
    let mut nonce = 0;
    loop {
        let next = rx.borrow_and_update().clone();
        nonce += 1;
        match next {
            Desired::Playing(song) if song.app == id => {
                timeout(DEADLINE, set(s, &song.activity, nonce)).await??;
                status("live");
            }
            _ => {
                if nonce > 1 {
                    let _ = timeout(Duration::from_millis(350), set(s, &Value::Null, nonce)).await;
                }
                return Ok(());
            }
        }
        loop {
            tokio::select! {
                changed=rx.changed()=>{changed.map_err(|_|invalid())?;break}
                first=s.read_u8()=>{
                    let event=timeout(DEADLINE,remainder(s,first?)).await??;
                    if event["evt"]=="ERROR"{return Err(invalid())}
                }
            }
        }
    }
}
async fn run(mut rx: watch::Receiver<Desired>) {
    loop {
        let next = rx.borrow_and_update().clone();
        let song = match next {
            Desired::Exit => return,
            Desired::Idle => {
                status("idle");
                if rx.changed().await.is_err() {
                    return;
                }
                continue;
            }
            Desired::Playing(song) => song,
        };
        let result = timeout(DEADLINE, connect()).await;
        if let Ok(Ok(mut socket)) = result {
            if session(&mut socket, &song.app, &mut rx).await.is_ok() {
                continue;
            }
            status("error");
        } else {
            status("waiting");
        }
        tokio::select! {_=sleep(Duration::from_secs(10))=>{},_=rx.changed()=>{}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "123456789012345678";
    fn track() -> Item {
        serde_json::from_value(json!({"id":"abcdefghijk","title":"Тест","subtitle":"Artist • Album","image":"private","kind":"song","endpoint":{"url":"secret"},"play":null,"duration":"3:30","selected":false})).unwrap()
    }
    #[test]
    fn only_application_ids_are_accepted() {
        for (id, enabled, valid) in [
            (ID, true, true),
            ("", false, true),
            ("", true, false),
            ("123", false, false),
            ("18446744073709551616", true, false),
            ("12345678901234567a", true, false),
        ] {
            let input = json!({"action":"discord","id":id,"enabled":enabled,"local":false});
            assert_eq!(
                crate::commands::parse(input.to_string().as_bytes()).is_some(),
                valid
            );
        }
    }
    #[test]
    fn only_public_links_and_track_labels_leave_the_player() {
        let mut item = track();
        let data = activity(&item, 10, 210, None);
        assert_eq!(data["type"], 2);
        assert_eq!(data["state"], "Artist");
        assert_eq!(data["timestamps"]["end"], 220);
        assert_eq!(
            data["buttons"][0]["url"],
            "https://music.youtube.com/watch?v=abcdefghijk"
        );
        assert!(!data.to_string().contains("secret"));
        assert!(!data.to_string().contains("private"));
        item.source = Some("local".into());
        item.title = "Ж🎵".repeat(90);
        let data = activity(&item, 1, 0, None);
        assert!(data.get("assets").is_none() && data.get("buttons").is_none());
        assert!(data["details"].as_str().unwrap().len() <= 128);
        assert!(data["timestamps"].get("end").is_none());
    }
    #[test]
    fn square_public_artwork_or_video_fallback() {
        let mut item = track();
        for image in ["https://lh3.googleusercontent.com/album=w544-h544-l90-rj","https://cdn-images.dzcdn.net/images/cover/0123456789abcdef0123456789abcdef/500x500-000000-80-0-0.jpg"]{
            item.image=image.into();
            let data=activity(&item,10,210,None);
            assert_eq!(data["assets"],json!({"large_image":image}));
        }
        for image in [
            "file:///tmp/cover.jpg",
            "https://lh3.googleusercontent.com.evil.test/album=w512-h512",
            "https://lh3.googleusercontent.com/album=w512-h512?token=x",
            "https://lh3.googleusercontent.com/a/user=w512-h512",
            "https://lh3.googleusercontent.com/album=w640-h360",
        ] {
            item.image = image.into();
            assert_eq!(
                activity(&item, 10, 210, None)["assets"],
                json!({"large_image":"https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg"})
            );
        }
    }
    #[test]
    fn suppresses_ticks_private_tracks_and_obsolete_generations() {
        let (tx, mut rx) = watch::channel(Desired::Idle);
        let rpc = Discord {
            config: Mutex::new(Config {
                id: ID.into(),
                enabled: true,
                local: false,
            }),
            path: PathBuf::new(),
            tx,
            cover: Mutex::new(None),
            worker: Mutex::new(None),
        };
        let mut v = PlayerState {
            paused: false,
            buffering: false,
            active: true,
            duration: 210.0,
            ..Default::default()
        };
        let mut item = track();
        rpc.sample(1, Some(&item), &v, || true);
        assert!(matches!(*rx.borrow_and_update(), Desired::Playing(_)));
        rpc.sample(1, Some(&item), &v, || true);
        rpc.sample(2, Some(&item), &v, || false);
        assert!(!rx.has_changed().unwrap());
        let album = "https://lh3.googleusercontent.com/album=w800-h800";
        rpc.upgrade_cover(1, album, || true);
        assert!(
            matches!(&*rx.borrow_and_update(),Desired::Playing(s) if s.activity["assets"]["large_image"]==album)
        );
        rpc.upgrade_cover(
            0,
            "https://lh3.googleusercontent.com/previous=w800-h800",
            || false,
        );
        assert!(!rx.has_changed().unwrap());
        v.position = 90.;
        rpc.sample(1, Some(&item), &v, || true);
        assert!(rx.has_changed().unwrap());
        assert!(
            matches!(&*rx.borrow_and_update(),Desired::Playing(s) if s.activity["assets"]["large_image"]==album)
        );
        v.paused = true;
        rpc.sample(1, Some(&item), &v, || true);
        assert!(matches!(*rx.borrow_and_update(), Desired::Idle));
        v.paused = false;
        rpc.sample(1, Some(&item), &v, || true);
        assert!(
            matches!(&*rx.borrow_and_update(),Desired::Playing(s) if s.activity["assets"]["large_image"]==album)
        );
        rpc.sample(2, Some(&item), &v, || true);
        rpc.upgrade_cover(1, album, || false);
        assert!(
            matches!(&*rx.borrow_and_update(),Desired::Playing(s) if s.activity["assets"]["large_image"]!=album)
        );
        rpc.clear();
        assert!(matches!(*rx.borrow_and_update(), Desired::Idle));
        item.source = Some("local".into());
        rpc.sample(2, Some(&item), &v, || true);
        assert!(!rx.has_changed().unwrap());
    }
    #[cfg(unix)]
    async fn read(s: &mut IpcStream, op: u32) -> Value {
        assert_eq!(s.read_u32_le().await.unwrap(), op);
        let mut b = vec![0; s.read_u32_le().await.unwrap() as usize];
        s.read_exact(&mut b).await.unwrap();
        serde_json::from_slice(&b).unwrap()
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn ipc_handshake_ping_publish_ack_and_clear() {
        let (mut client, mut server) = IpcStream::pair().unwrap();
        let (tx, mut rx) = watch::channel(Desired::Playing(Song {
            app: ID.into(),
            generation: 1,
            start: 1,
            duration: 2,
            activity: activity(&track(), 1, 2, None),
        }));
        let peer = async move {
            assert_eq!(read(&mut server, 0).await, json!({"v":1,"client_id":ID}));
            send(&mut server, 3, b"{}").await.unwrap();
            assert_eq!(read(&mut server, 4).await, json!({}));
            send(&mut server, 1, br#"{"evt":"READY"}"#).await.unwrap();
            for clear in [false, true] {
                let msg = read(&mut server, 1).await;
                assert_eq!(msg["cmd"], "SET_ACTIVITY");
                assert_eq!(msg["args"]["activity"].is_null(), clear);
                let ack = json!({"cmd":"SET_ACTIVITY","nonce":msg["nonce"]});
                send(&mut server, 1, ack.to_string().as_bytes())
                    .await
                    .unwrap();
                if !clear {
                    tx.send_replace(Desired::Idle);
                }
            }
        };
        timeout(DEADLINE, async {
            let (result, _) = tokio::join!(session(&mut client, ID, &mut rx), peer);
            result.unwrap();
        })
        .await
        .unwrap();
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn late_ready_after_opt_out_cannot_publish_the_track() {
        let (mut client, mut server) = IpcStream::pair().unwrap();
        let (tx, mut rx) = watch::channel(Desired::Playing(Song {
            app: ID.into(),
            generation: 1,
            start: 1,
            duration: 2,
            activity: activity(&track(), 1, 2, None),
        }));
        let peer = async move {
            read(&mut server, 0).await;
            tx.send_replace(Desired::Idle);
            send(&mut server, 1, br#"{"evt":"READY"}"#).await.unwrap();
            server
        };
        let (result, mut server) = tokio::join!(session(&mut client, ID, &mut rx), peer);
        result.unwrap();
        drop(client);
        assert_eq!(server.read(&mut [0; 1]).await.unwrap(), 0);
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_oversized_ipc_frames() {
        let (mut client, mut server) = IpcStream::pair().unwrap();
        server.write_u32_le(1).await.unwrap();
        server.write_u32_le(65537).await.unwrap();
        assert_eq!(
            packet(&mut client).await.unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
