use crate::diagnostics::{Diagnostics, Outcome, Stage};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
#[cfg(not(feature = "native-mpv"))]
use std::{path::Path, process::Stdio};
#[cfg(not(feature = "native-mpv"))]
use tokio::process::Child;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{watch, Mutex, Notify, Semaphore},
};

#[derive(Clone, Serialize)]
pub struct PlayerState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub buffering: bool,
    pub active: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: true,
            volume: 70.0,
            buffering: false,
            active: false,
        }
    }
}

#[derive(Clone)]
struct StreamInfo {
    alternate: Option<String>,
    url: String,
    headers: Vec<String>,
    user_agent: String,
}
impl StreamInfo {
    fn into_alternate(mut self) -> Option<Self> {
        self.url = self.alternate.take()?;
        Some(self)
    }
}
#[derive(Clone)]
struct ActivePlayback {
    id: String,
    generation: u64,
    entry: i64,
}
struct PendingPlayback<'a> {
    slot: &'a AtomicU64,
    generation: u64,
}
impl Drop for PendingPlayback<'_> {
    fn drop(&mut self) {
        let _ = self
            .slot
            .compare_exchange(self.generation, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}
pub struct Player {
    pub listening: Arc<crate::listening::Listening>,
    output: Arc<crate::audio_output::Output>,
    pub diagnostics: Arc<Diagnostics>,
    pub events: crate::player_events::PlayerEvents,
    sleep: Arc<crate::sleep_timer::SleepTimer>,
    api: crate::api::Api,
    directory: PathBuf,
    socket: crate::transport::Endpoint,
    #[cfg(not(feature = "native-mpv"))]
    child: Mutex<Option<Child>>,
    #[cfg(feature = "native-mpv")]
    equalizer: Mutex<crate::equalizer::Equalizer>,
    #[cfg(feature = "native-mpv")]
    native_server: Mutex<Option<crate::native_mpv_ipc::Server>>,
    #[cfg(feature = "native-mpv")]
    media_relay: Result<crate::media_relay::MediaRelay, String>,
    state: Arc<Mutex<PlayerState>>,
    streams: Mutex<HashMap<String, (Instant, StreamInfo)>>,
    flights: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    generation: Arc<AtomicU64>,
    recovery_budget: std::sync::Mutex<(u64, usize)>,
    pending_generation: AtomicU64,
    shutting_down: AtomicBool,
    mpv_epoch: Arc<AtomicU64>,
    playback: Arc<Mutex<Option<ActivePlayback>>>,
    session_epoch: AtomicU64,
    smooth: bool,
    transition: Mutex<()>,
    extraction_limit: Semaphore,
    play_change: Notify,
    visualizer: Arc<AtomicBool>,
    visualizer_wake: Arc<Notify>,
    seek_serial: AtomicU64,
    seek_lock: Mutex<()>,
    current_track: watch::Sender<String>,
}

fn fade_db(x: f64) -> f64 {
    let amplitude = 0.5 - 0.5 * (std::f64::consts::PI * x).cos();
    20. * amplitude.max(0.001).log10()
}

fn resume_position(position: f64) -> Result<f64, String> {
    if position.is_finite() && (0.0..=604800.0).contains(&position) {
        Ok(position)
    } else {
        Err("Некорректная позиция продолжения".into())
    }
}

pub fn retryable_stream_error(error: &str) -> bool {
    !matches!(
        error,
        "native_extractor:login_required"
            | "native_extractor:session_verification_required"
            | "native_extractor:offline"
            | "native_extractor:session_changed"
            | "native_extractor:rate_limited"
            | "native_extractor:response_mismatch"
    )
}

fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(feature = "native-only-extractor")]
fn native_extract_error_class(error: &str) -> &'static str {
    if error == "YouTube требует подтверждения сессии" {
        "session_verification_required"
    } else if error == "YouTube требует входа для этой записи" {
        "login_required"
    } else if error == "YouTube не вернул поток для этой записи" {
        "unplayable"
    } else if error == "Ошибка ответа плеера YouTube" {
        "player_error"
    } else if error == "Трансляция сейчас не идёт" {
        "offline"
    } else if error.contains("HTTP 403") {
        "http_403"
    } else if error.contains("HTTP 400 ") {
        "http_400"
    } else if error.contains("HTTP 429") {
        "rate_limited"
    } else if error.contains("Сессия YouTube устарела") {
        "login_required"
    } else if error.contains("адаптивные форматы") || error.contains("audio-only формат")
    {
        "missing_audio_formats"
    } else if error.contains("скрипт JS-плеера") || error.contains("адрес JS-плеера")
    {
        "player_script_unavailable"
    } else if error.contains("сигнатур") {
        "challenge_unavailable"
    } else if error == "Не удалось запросить публичный плеер YouTube"
        || error.starts_with("Запрос к YouTube:")
        || error.contains("вернул HTTP")
        || error.contains("ответ сервиса")
    {
        "network_or_http"
    } else if error.contains("Сессия изменилась") {
        "session_changed"
    } else if error.contains("не удалось прочитать конфигурацию") {
        "youtube_config_unavailable"
    } else if error.contains("YouTube вернул другой трек") {
        "response_mismatch"
    } else if error.contains("YouTube недоступен") {
        "network_or_http"
    } else {
        "provider_rejected"
    }
}

pub(crate) fn valid_media_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.host_str()
                .is_some_and(|h| h.ends_with(".googlevideo.com"))
    })
}

fn playback_end_is_broken(reason: &str, duration: f64, position: f64) -> bool {
    reason == "error"
        || (reason == "eof" && duration.is_finite() && duration > 0.0 && position + 2.0 < duration)
}
#[cfg(not(feature = "native-mpv"))]
async fn connect_mpv(child: &mut Child, socket: &Path) -> Result<crate::transport::Stream, String> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("mpv завершился при запуске: {status}"));
        }
        if let Ok(stream) = crate::transport::connect(socket).await {
            return Ok(stream);
        }
        if started.elapsed() >= Duration::from_secs(5) {
            return Err("mpv не отвечает: истекло время ожидания IPC".into());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
impl Player {
    #[cfg(feature = "native-mpv")]
    pub fn with_smooth_transitions(mut self) -> Self {
        self.smooth = true;
        self
    }

    // Only under transition. Separate attenuation keeps volume, MPRIS and
    // persistence unchanged even when the user edits volume during a fade.
    async fn gain(&self, db: f64) -> bool {
        self.send(json!(["set_property", "volume-gain", db]))
            .await
            .is_ok()
    }

    async fn ramp(&self, rising: bool) {
        let start = tokio::time::Instant::now();
        for step in 1..=12 {
            tokio::time::sleep_until(start + Duration::from_millis(step * 9)).await;
            let x = step as f64 / 12.;
            if !self.gain(fade_db(if rising { x } else { 1. - x })).await {
                break;
            }
        }
    }

    async fn resume_audio(&self) -> Result<(), String> {
        let faded = self.smooth && self.gain(-60.).await;
        let result = self.send(json!(["set_property", "pause", false])).await;
        if faded {
            if result.is_ok() {
                self.ramp(true).await;
            }
            self.gain(0.).await;
        }
        result.map(|_| ())
    }

    async fn quiet(&self, stop: bool) -> Result<(), String> {
        let s = self.snapshot().await;
        let fade = self.smooth && s.active && !s.paused && !s.buffering;
        if fade {
            self.ramp(false).await;
            // Let the last attenuated samples reach the output. Otherwise
            // mpv freezes the tail of the ramp and replays it on resume.
            tokio::time::sleep(Duration::from_millis(65)).await;
        }
        let cmd = if stop {
            json!(["stop"])
        } else {
            json!(["set_property", "pause", true])
        };
        let result = self.send(cmd).await;
        if fade {
            self.gain(0.).await;
        }
        result.map(|_| ())
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn new(
        directory: PathBuf,
        sleep: Arc<crate::sleep_timer::SleepTimer>,
        api: crate::api::Api,
    ) -> Self {
        let mut state = PlayerState::default();
        if let Ok(raw) = std::fs::read(directory.join("volume.json")) {
            if let Ok(volume) = serde_json::from_slice::<f64>(&raw) {
                if volume.is_finite() {
                    state.volume = volume.clamp(0.0, 100.0);
                }
            }
        }
        let events = crate::player_events::PlayerEvents::new();
        let listening = crate::listening::Listening::new(api.clone(), events.clone());
        Self {
            diagnostics: listening.diagnostics.clone(),
            listening,
            api,
            output: Arc::new(crate::audio_output::Output::new(directory.clone())),

            events,
            sleep,
            socket: crate::transport::endpoint(&directory),
            directory,
            #[cfg(not(feature = "native-mpv"))]
            child: Mutex::new(None),
            #[cfg(feature = "native-mpv")]
            equalizer: Mutex::default(),
            #[cfg(feature = "native-mpv")]
            native_server: Mutex::new(None),
            #[cfg(feature = "native-mpv")]
            media_relay: crate::media_relay::MediaRelay::new(),
            state: Arc::new(Mutex::new(state)),
            streams: Mutex::new(HashMap::new()),
            flights: Mutex::new(HashMap::new()),
            generation: Arc::new(AtomicU64::new(0)),
            recovery_budget: std::sync::Mutex::new((0, 0)),
            pending_generation: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            mpv_epoch: Arc::new(AtomicU64::new(0)),
            playback: Arc::new(Mutex::new(None)),
            session_epoch: AtomicU64::new(0),
            smooth: false,
            transition: Mutex::new(()),
            extraction_limit: Semaphore::new(2),
            play_change: Notify::new(),
            visualizer: Arc::new(AtomicBool::new(false)),
            visualizer_wake: Arc::new(Notify::new()),
            seek_serial: AtomicU64::new(0),
            seek_lock: Mutex::new(()),
            current_track: watch::channel(String::new()).0,
        }
    }

    /// Start background player services after the shell has constructed its
    /// shared owner. Timer effects return through the framework-neutral event hub.
    pub fn start(self: &Arc<Self>) {
        self.listening.start();
        self.sleep.start();
        let Some(mut expirations) = self.sleep.take_expiration_receiver() else {
            return;
        };
        let player = Arc::downgrade(self);
        tokio::spawn(async move {
            while expirations.recv().await.is_some() {
                let Some(player) = player.upgrade() else {
                    break;
                };
                let events = player.events.clone();
                events.publish(crate::player_events::PlayerEvent::SleepTimerState(
                    player.sleep.snapshot().await,
                ));
                if let Err(error) = player.pause_for_sleep().await {
                    events.publish(crate::player_events::PlayerEvent::Error(format!(
                        "Таймер сна: не удалось остановить музыку. {error}"
                    )));
                } else {
                    events.publish(crate::player_events::PlayerEvent::SleepTimerFired);
                }
            }
        });
    }

    async fn ensure(&self) -> Result<(), String> {
        #[cfg(feature = "native-mpv")]
        {
            self.ensure_native().await
        }
        #[cfg(not(feature = "native-mpv"))]
        {
            self.ensure_process().await
        }
    }

    #[cfg(not(feature = "native-mpv"))]
    async fn ensure_process(&self) -> Result<(), String> {
        let mut child = self.child.lock().await;
        // Check under the same lock as shutdown, including queued device refreshes.
        if self.shutting_down.load(Ordering::Acquire) {
            return Err("Плеер завершает работу".into());
        }
        if let Some(c) = child.as_mut() {
            if c.try_wait().map_err(|e| e.to_string())?.is_none() {
                if crate::transport::present(&self.socket) {
                    return Ok(());
                }
                let _ = c.kill().await;
                let _ = c.wait().await;
            }
        }
        if crate::transport::present(&self.socket) {
            crate::transport::cleanup(&self.socket);
        }
        let instance = self.mpv_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let mut cmd = crate::runtime::command("mpv")?;
        // neisora owns the queue and SMTC session; mpv must not register a second
        // media session or consume a key before the frontend advances its queue.
        #[cfg(windows)]
        cmd.args(["--input-media-keys=no", "--media-controls=no"]);
        cmd.args([
            "--no-config",
            "--load-scripts=no",
            "--idle=yes",
            "--no-video",
            "--no-terminal",
            "--ytdl=no",
            "--access-references=no",
            "--audio-client-name=neisora",
            "--audio-fallback-to-null=yes",
            "--cache=yes",
            "--demuxer-max-bytes=16MiB",
            // mpv keeps up to 50 MiB of played audio by default. Long mixes
            // would hold all of it; older seeks go back through the relay.
            "--demuxer-max-back-bytes=8MiB",
            "--network-timeout=12",
        ])
        .arg(format!("--volume={}", self.state.lock().await.volume))
        .arg(format!("--input-ipc-server={}", self.socket.display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
        if let Ok(ao) = std::env::var("VESPER_MPV_AO") {
            cmd.arg(format!("--ao={ao}"));
        }
        if self.visualizer.load(Ordering::Relaxed) {
            cmd.arg(format!("--af={}", crate::visualizer::FILTER));
        }
        crate::process::parent_death(&mut cmd);
        *child = Some(
            cmd.spawn()
                .map_err(|e| format!("Не удалось запустить mpv: {e}"))?,
        );
        let stream = connect_mpv(child.as_mut().unwrap(), &self.socket).await?;
        drop(child);
        self.attach_monitor(instance, stream).await
    }

    #[cfg(feature = "native-mpv")]
    async fn ensure_native(&self) -> Result<(), String> {
        let mut server = self.native_server.lock().await;
        // Check under the same lock as shutdown, including queued device refreshes.
        if self.shutting_down.load(Ordering::Acquire) {
            return Err("Плеер завершает работу".into());
        }
        if server
            .as_ref()
            .is_some_and(crate::native_mpv_ipc::Server::is_running)
            && crate::transport::present(&self.socket)
        {
            return Ok(());
        }
        if let Some(previous) = server.take() {
            previous.shutdown().await;
        }
        let volume = self.state.lock().await.volume.to_string();
        let mut options = vec![
            ("idle".into(), "yes".into()),
            ("vid".into(), "no".into()),
            ("vo".into(), "null".into()),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            ("audio-fallback-to-null".into(), "yes".into()),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            ("audio-fallback-to-null".into(), "no".into()),
            ("audio-client-name".into(), "neisora".into()),
            ("access-references".into(), "no".into()),
            ("cache".into(), "yes".into()),
            ("demuxer-max-bytes".into(), "16MiB".into()),
            ("demuxer-max-back-bytes".into(), "8MiB".into()),
            ("network-timeout".into(), "12".into()),
            ("volume".into(), volume),
        ];
        if self.smooth {
            // Sink latency affects transport fades. Leave the network cache alone.
            options.push(("audio-buffer".into(), "0.05".into()));
            #[cfg(target_os = "linux")]
            options.push(("pulse-buffer".into(), "40".into()));
        }
        if let Ok(ao) = std::env::var("VESPER_MPV_AO") {
            options.push(("ao".into(), ao));
        }
        let filters = self
            .equalizer
            .lock()
            .await
            .filters(self.visualizer.load(Ordering::Acquire))?;
        if !filters.is_empty() {
            options.push(("af".into(), filters));
        }
        *server = Some(crate::native_mpv_ipc::Server::start(self.socket.clone(), options).await?);
        drop(server);
        let instance = self.mpv_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let stream = crate::transport::connect(&self.socket)
            .await
            .map_err(|error| error.to_string())?;
        self.attach_monitor(instance, stream).await
    }

    async fn attach_monitor(
        &self,
        instance: u64,
        mut stream: crate::transport::Stream,
    ) -> Result<(), String> {
        let epoch = self.mpv_epoch.clone();
        for (id, name) in [
            "time-pos",
            "duration",
            "pause",
            "volume",
            "paused-for-cache",
            "idle-active",
            "audio-device-list",
            "current-ao",
        ]
        .iter()
        .enumerate()
        {
            stream
                .write_all(
                    format!("{}\n", json!({"command":["observe_property",id,name]})).as_bytes(),
                )
                .await
                .map_err(|e| e.to_string())?;
        }
        crate::visualizer::spawn(
            self.socket.clone(),
            self.visualizer.clone(),
            self.state.clone(),
            self.visualizer_wake.clone(),
            self.events.clone(),
        );
        let state = self.state.clone();
        let playback = self.playback.clone();
        let visualizer_wake = self.visualizer_wake.clone();
        let generation = self.generation.clone();
        let sleep = self.sleep.clone();
        let diagnostics = self.diagnostics.clone();
        let listening = self.listening.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            let mut observed_entry = None;
            let mut last_observed_position: Option<f64> = None;
            while let Ok(Some(line)) = lines.next_line().await {
                if epoch.load(Ordering::SeqCst) != instance {
                    break;
                }
                let Ok(event) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if event["event"] == "start-file" {
                    observed_entry = event["playlist_entry_id"].as_i64();
                    last_observed_position = None;
                }
                if event["event"] == "property-change"
                    && matches!(
                        event["name"].as_str(),
                        Some("audio-device-list" | "current-ao")
                    )
                {
                    events.publish(crate::player_events::PlayerEvent::AudioDevicesChanged);
                }
                if event["event"] == "seek" {
                    last_observed_position = None;
                    listening.gap(generation.load(Ordering::SeqCst));
                }
                if event["event"] == "end-file" {
                    let track = {
                        let mut active = playback.lock().await;
                        let found = active
                            .as_ref()
                            .filter(|track| {
                                event["playlist_entry_id"].as_i64() == Some(track.entry)
                                    && generation.load(Ordering::SeqCst) == track.generation
                            })
                            .cloned();
                        if found.is_some() {
                            *active = None;
                        }
                        found
                    };
                    if let Some(track) = track {
                        let snapshot = state.lock().await.clone();
                        let reason = event["reason"].as_str().unwrap_or_default();
                        let end_position = last_observed_position.unwrap_or(snapshot.position);
                        let broken =
                            playback_end_is_broken(reason, snapshot.duration, end_position);
                        if !broken && matches!(reason, "eof" | "stop" | "quit") {
                            listening.finish(Some(track.generation));
                        } else {
                            listening.gap(track.generation);
                        }
                        if broken {
                            diagnostics.record(Stage::Playback, Outcome::Failed, None);
                        }
                        if broken && crate::local_music::valid_id(&track.id) {
                            events.publish(crate::player_events::PlayerEvent::Error(
                                "Не удалось дочитать локальный файл. Проверь доступность диска."
                                    .into(),
                            ));
                        } else if broken {
                            events.publish(crate::player_events::PlayerEvent::StreamError(
                                crate::player_events::StreamFailure {
                                    id: track.id.clone(),
                                    generation: track.generation,
                                    position: end_position,
                                },
                            ));
                        } else if reason == "eof" && !sleep.on_track_end().await {
                            events.publish(crate::player_events::PlayerEvent::TrackEnded {
                                generation: track.generation,
                            });
                        }
                    }
                }
                if event["event"] != "property-change" {
                    continue;
                }
                if (event["name"] == "pause"
                    || event["name"] == "paused-for-cache"
                    || event["name"] == "idle-active")
                    && event["data"] == true
                {
                    listening.gap(generation.load(Ordering::SeqCst));
                }
                let mut s = state.lock().await;
                let value = &event["data"];
                match event["name"].as_str().unwrap_or_default() {
                    "time-pos" => {
                        s.position = value.as_f64().unwrap_or(0.0);
                        if s.position > 0.0 {
                            last_observed_position = Some(s.position);
                        }
                    }
                    "duration" => s.duration = value.as_f64().unwrap_or(0.0),
                    "pause" => s.paused = value.as_bool().unwrap_or(true),
                    "volume" => s.volume = value.as_f64().unwrap_or(70.0),
                    "paused-for-cache" => s.buffering = value.as_bool().unwrap_or(false),
                    "idle-active" => s.active = !value.as_bool().unwrap_or(true),
                    _ => (),
                }
                if matches!(
                    event["name"].as_str(),
                    Some("pause" | "paused-for-cache" | "idle-active")
                ) {
                    visualizer_wake.notify_one();
                }
                // A paused seek can be the final time-pos event. Throttling it away
                // would leave the UI at its old position until playback resumes.
                if s.paused
                    || last_emit.elapsed() > Duration::from_millis(250)
                    || event["name"] != "time-pos"
                {
                    events.publish(crate::player_events::PlayerEvent::State(s.clone()));
                    last_emit = Instant::now();
                }
                let snapshot = s.clone();
                drop(s);
                if let Some(active) = playback.lock().await.as_ref().filter(|p| {
                    p.generation == generation.load(Ordering::SeqCst)
                        && Some(p.entry) == observed_entry
                }) {
                    listening.observe(&active.id, active.generation, &snapshot);
                }
            }
            if epoch.load(Ordering::SeqCst) == instance {
                *playback.lock().await = None;
                let mut s = state.lock().await;
                let unexpected = s.active;
                s.active = false;
                s.paused = true;
                s.buffering = false;
                events.publish(crate::player_events::PlayerEvent::State(s.clone()));
                visualizer_wake.notify_one();
                if unexpected {
                    diagnostics.record(Stage::Playback, Outcome::Failed, Some("плеер завершился"));
                    events.publish(crate::player_events::PlayerEvent::Error(
                        "Аудиоплеер завершился. Нажми воспроизведение, чтобы запустить его снова."
                            .into(),
                    ));
                }
            }
        });
        Ok(())
    }

    async fn send(&self, command: Value) -> Result<Value, String> {
        let mut stream = crate::transport::connect(&self.socket)
            .await
            .map_err(|_| "Плеер ещё не запущен".to_owned())?;
        stream
            .write_all(format!("{}\n", json!({"command":command,"request_id":1})).as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(stream).lines();
        tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
                let value: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
                if value["request_id"] == 1 {
                    if value["error"] != "success" {
                        return Err(format!("mpv: {}", value["error"]));
                    }
                    return Ok(value["data"].clone());
                }
            }
            Err("Соединение с плеером закрыто".to_owned())
        })
        .await
        .map_err(|_| "mpv не ответил вовремя".to_owned())?
    }

    pub async fn resolve(&self, id: &str) -> Result<String, String> {
        Ok(self.resolve_stream(id, false).await?.url)
    }
    async fn resolve_stream(&self, id: &str, retry: bool) -> Result<StreamInfo, String> {
        // A click on the prefetched song joins that extraction instead of starting
        // a second yt-dlp process and competing for network/CPU.
        let flight = {
            let mut flights = self.flights.lock().await;
            flights.retain(|_, gate| Arc::strong_count(gate) > 1);
            flights
                .entry(id.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _guard = flight.lock().await;
        self.resolve_once(id, retry).await
    }

    async fn resolve_once(&self, id: &str, retry: bool) -> Result<StreamInfo, String> {
        let epoch = self.session_epoch.load(Ordering::SeqCst);
        let account_epoch = self.api.session_generation();
        if !valid_video_id(id) {
            return Err("Некорректный ID трека".into());
        }
        {
            let mut cache = self.streams.lock().await;
            cache.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(1200));
            if retry {
                cache.remove(id);
            }
            if let Some((_, stream)) = cache.get(id) {
                return Ok(stream.clone());
            }
        }
        let _permit = self
            .extraction_limit
            .acquire()
            .await
            .map_err(|e| e.to_string())?;

        #[cfg(feature = "native-only-extractor")]
        {
            match self.extract_native(id, epoch, retry).await {
                Ok(stream) => {
                    let mut cache = self.streams.lock().await;
                    if epoch != self.session_epoch.load(Ordering::SeqCst)
                        || account_epoch != self.api.session_generation()
                    {
                        return Err("Сессия изменилась. Запусти трек снова.".into());
                    }
                    if cache.len() >= 32 {
                        if let Some(oldest) = cache
                            .iter()
                            .min_by_key(|(_, (at, _))| *at)
                            .map(|(cached_id, _)| cached_id.clone())
                        {
                            cache.remove(&oldest);
                        }
                    }
                    cache.insert(id.to_owned(), (Instant::now(), stream.clone()));
                    Ok(stream)
                }
                Err(error) => {
                    if epoch != self.session_epoch.load(Ordering::SeqCst)
                        || account_epoch != self.api.session_generation()
                    {
                        return Err("Сессия изменилась. Повтори запрос.".into());
                    }
                    Err(format!(
                        "native_extractor:{}",
                        native_extract_error_class(&error)
                    ))
                }
            }
        }

        #[cfg(not(feature = "native-only-extractor"))]
        {
            let try_native_extractor = std::env::var_os("VESPER_EXPERIMENTAL_NATIVE_EXTRACTOR")
                .as_deref()
                == Some(std::ffi::OsStr::new("1"));
            if try_native_extractor {
                match self.extract_native(id, epoch, retry).await {
                    Ok(stream) => {
                        let mut cache = self.streams.lock().await;
                        if epoch != self.session_epoch.load(Ordering::SeqCst)
                            || account_epoch != self.api.session_generation()
                        {
                            return Err("Сессия изменилась. Запусти трек снова.".into());
                        }
                        if cache.len() >= 32 {
                            if let Some(oldest) = cache
                                .iter()
                                .min_by_key(|(_, (at, _))| *at)
                                .map(|(cached_id, _)| cached_id.clone())
                            {
                                cache.remove(&oldest);
                            }
                        }
                        cache.insert(id.to_owned(), (Instant::now(), stream.clone()));
                        return Ok(stream);
                    }
                    Err(error) => {
                        if epoch != self.session_epoch.load(Ordering::SeqCst)
                            || account_epoch != self.api.session_generation()
                        {
                            return Err("Сессия изменилась. Повтори запрос.".into());
                        }
                        let _ = error;
                        // Keep the proven extractor available while native challenge
                        // transforms and response parity are being implemented.
                    }
                }
            }
            let mut output = self
                .extract(
                    id,
                    retry && self.directory.join("cookies.txt").exists(),
                    retry,
                )
                .await?;
            if epoch != self.session_epoch.load(Ordering::SeqCst)
                || account_epoch != self.api.session_generation()
            {
                return Err("Сессия изменилась. Повтори запрос.".into());
            }
            if !output.status.success() && !retry && self.directory.join("cookies.txt").exists() {
                let error = String::from_utf8_lossy(&output.stderr).to_lowercase();
                if [
                    "sign in",
                    "confirm",
                    "private",
                    "age",
                    "403",
                    "not available",
                ]
                .iter()
                .any(|word| error.contains(word))
                {
                    output = self.extract(id, true, retry).await?;
                    if epoch != self.session_epoch.load(Ordering::SeqCst)
                        || account_epoch != self.api.session_generation()
                    {
                        return Err("Сессия изменилась. Повтори запрос.".into());
                    }
                }
            }
            if !output.status.success() {
                // Keep extractor output out of logs: it can contain signed URLs and account details.
                let stderr = String::from_utf8_lossy(&output.stderr);
                let reason = if stderr.contains("Sign in") || stderr.contains("confirm") {
                    "YouTube требует вход или проверку. Обнови сессию в настройках."
                } else if stderr.contains("403") {
                    "YouTube отклонил поток (403). Попробуй обновить yt-dlp или сессию."
                } else {
                    "Не удалось получить аудио от YouTube. Проверь сеть и актуальность yt-dlp."
                };
                return Err(reason.into());
            }
            let value: Value = serde_json::from_slice(&output.stdout)
                .map_err(|_| "yt-dlp вернул некорректный ответ".to_owned())?;
            let url = value["url"]
                .as_str()
                .ok_or("YouTube не вернул адрес потока")?
                .to_owned();
            if !valid_media_url(&url) {
                return Err("Неожиданный источник аудиопотока".into());
            }
            let headers = value["http_headers"]
                .as_object()
                .map(|headers| {
                    headers
                        .iter()
                        .filter(|(key, _)| {
                            ["accept", "accept-language", "referer", "origin"]
                                .contains(&key.to_ascii_lowercase().as_str())
                        })
                        .filter_map(|(key, value)| {
                            value
                                .as_str()
                                .filter(|v| !v.contains(['\r', '\n']))
                                .map(|v| format!("{key}: {v}"))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let user_agent = value["http_headers"]["User-Agent"]
                .as_str()
                .filter(|v| !v.contains(['\r', '\n']))
                .unwrap_or(crate::api::UA)
                .to_owned();
            let stream = StreamInfo {
                alternate: None,
                url,
                headers,
                user_agent,
            };
            let mut cache = self.streams.lock().await;
            if epoch != self.session_epoch.load(Ordering::SeqCst) {
                return Err("Сессия изменилась. Запусти трек снова.".into());
            }
            if cache.len() >= 32 {
                if let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(id, _)| id.clone())
                {
                    cache.remove(&oldest);
                }
            }
            cache.insert(id.to_owned(), (Instant::now(), stream.clone()));
            Ok(stream)
        }
    }

    async fn extract_native(
        &self,
        id: &str,
        player_epoch: u64,
        _retry: bool,
    ) -> Result<StreamInfo, String> {
        let account_epoch = self.api.session_generation();
        let signature_timestamp = self.api.signature_timestamp().await?;
        #[cfg(feature = "native-extractor")]
        self.diagnostics.record(
            Stage::PlayerTimestamp,
            if signature_timestamp.is_some() {
                Outcome::Ready
            } else {
                Outcome::Failed
            },
            None,
        );
        #[cfg(feature = "native-extractor")]
        let response = self
            .api
            .playback_player(
                id,
                signature_timestamp,
                account_epoch,
                _retry,
                &self.diagnostics,
            )
            .await?;
        #[cfg(feature = "native-extractor")]
        let mut extraction_agent = response.user_agent;
        #[cfg(not(feature = "native-extractor"))]
        let response = self
            .api
            .request(
                "player",
                neisora_core::api::player_request_payload(id, signature_timestamp),
            )
            .await?;
        if player_epoch != self.session_epoch.load(Ordering::SeqCst)
            || account_epoch != self.api.session_generation()
        {
            return Err("Сессия изменилась. Повтори запрос.".into());
        }
        if response["videoDetails"]["videoId"]
            .as_str()
            .is_some_and(|response_id| response_id != id)
        {
            return Err("YouTube вернул другой трек".into());
        }
        let formats = crate::youtube_extractor::audio_formats(&response).map_err(str::to_owned)?;
        #[cfg(feature = "native-extractor")]
        let alternate;
        #[cfg(not(feature = "native-extractor"))]
        let alternate = None;
        #[cfg(feature = "native-extractor")]
        let url = {
            let mut formats = formats;
            if let Some(format) = formats
                .first()
                .filter(|format| format.ready_url().is_some())
            {
                alternate = formats
                    .iter()
                    .skip(1)
                    .filter_map(|f| f.ready_url())
                    .find(|u| Some(*u) != format.ready_url())
                    .map(ToString::to_string);
                format.ready_url().unwrap().as_str().to_owned()
            } else {
                let player_url = crate::youtube_extractor::player_script_url(
                    response["assets"]["js"]
                        .as_str()
                        .ok_or("YouTube не вернул скрипт JS-плеера")?,
                )?;
                let mut player_js = self.api.player_script(player_url.clone()).await?;
                if signature_timestamp.is_none() {
                    if let Some(timestamp) =
                        crate::youtube_extractor::player_signature_timestamp(&player_js)
                    {
                        let corrected_response = self
                            .api
                            .playback_player(
                                id,
                                Some(timestamp),
                                account_epoch,
                                _retry,
                                &self.diagnostics,
                            )
                            .await?;
                        if player_epoch != self.session_epoch.load(Ordering::SeqCst)
                            || account_epoch != self.api.session_generation()
                        {
                            return Err("Сессия изменилась. Повтори запрос.".into());
                        }
                        extraction_agent = corrected_response.user_agent;
                        if corrected_response["videoDetails"]["videoId"]
                            .as_str()
                            .is_some_and(|response_id| response_id != id)
                        {
                            return Err("YouTube вернул другой трек".into());
                        }
                        formats = crate::youtube_extractor::audio_formats(&corrected_response)
                            .map_err(str::to_owned)?;
                        if let Some(format) = formats
                            .first()
                            .filter(|format| format.ready_url().is_some())
                        {
                            return Ok(StreamInfo {
                                alternate: formats
                                    .iter()
                                    .skip(1)
                                    .filter_map(|f| f.ready_url())
                                    .find(|u| Some(*u) != format.ready_url())
                                    .map(ToString::to_string),
                                url: format.ready_url().unwrap().as_str().to_owned(),
                                headers: Vec::new(),
                                user_agent: extraction_agent.to_owned(),
                            });
                        }
                        if let Some(raw_player_url) = corrected_response["assets"]["js"].as_str() {
                            let corrected_player_url =
                                crate::youtube_extractor::player_script_url(raw_player_url)?;
                            if corrected_player_url != player_url {
                                player_js = self.api.player_script(corrected_player_url).await?;
                            }
                        }
                    }
                }
                let mut signatures = Vec::new();
                let mut throttles = Vec::new();
                for format in &formats {
                    match &format.challenge {
                        crate::youtube_extractor::Challenge::Signature { encrypted, .. }
                        | crate::youtube_extractor::Challenge::SignatureAndThrottling {
                            encrypted,
                            ..
                        } if !signatures.contains(encrypted) => {
                            signatures.push(encrypted.clone());
                        }
                        _ => {}
                    }
                    if matches!(
                        format.challenge,
                        crate::youtube_extractor::Challenge::Throttling
                            | crate::youtube_extractor::Challenge::SignatureAndThrottling { .. }
                    ) {
                        if let Some(value) = format
                            .url
                            .query_pairs()
                            .find_map(|(key, value)| (key == "n").then(|| value.into_owned()))
                        {
                            if !throttles.contains(&value) {
                                throttles.push(value);
                            }
                        }
                    }
                }
                let results = tokio::task::spawn_blocking(move || {
                    neisora_youtube_challenge::solve(&player_js, &signatures, &throttles)
                })
                .await
                .map_err(|_| "Не удалось запустить обработчик сигнатуры YouTube")?
                .map_err(|_| "Не удалось обработать сигнатуру YouTube")?;
                if player_epoch != self.session_epoch.load(Ordering::SeqCst)
                    || account_epoch != self.api.session_generation()
                {
                    return Err("Сессия изменилась. Повтори запрос.".into());
                }
                let mut urls = formats
                    .iter()
                    .filter_map(|format| format.resolved_url(&results));
                let primary = urls
                    .next()
                    .ok_or("Не удалось обработать сигнатуру потока YouTube")?;
                alternate = urls.find(|url| url != &primary).map(String::from);
                primary.to_string()
            }
        };
        #[cfg(not(feature = "native-extractor"))]
        let url = formats
            .iter()
            .find_map(|format| format.ready_url())
            .ok_or("Поток YouTube требует обработки сигнатуры")?
            .as_str()
            .to_owned();
        Ok(StreamInfo {
            alternate,
            url,
            headers: Vec::new(),
            #[cfg(feature = "native-extractor")]
            user_agent: extraction_agent.to_owned(),
            #[cfg(not(feature = "native-extractor"))]
            user_agent: crate::api::UA.to_owned(),
        })
    }

    #[cfg(not(feature = "native-only-extractor"))]
    async fn extract(
        &self,
        id: &str,
        authenticated: bool,
        retry: bool,
    ) -> Result<std::process::Output, String> {
        let mut cmd = crate::runtime::command("yt-dlp")?;
        let javascript = format!("node:{}", crate::runtime::resolve("node")?.display());
        cmd.args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-remote-components",
            "--no-playlist",
            "--skip-download",
            "--no-warnings",
            "--no-progress",
            "--socket-timeout",
            "12",
            "--retries",
            "1",
            "--no-js-runtimes",
            "--js-runtimes",
            &javascript,
            "-f",
            if retry {
                "bestaudio[ext=m4a]/bestaudio/best"
            } else {
                "bestaudio/best"
            },
            "--dump-single-json",
        ])
        .kill_on_drop(true);
        // yt-dlp saves its cookie jar on exit. Give each extraction its own short-lived
        // copy, so prefetch cannot recreate the main session after the user logs out.
        let raw = if authenticated {
            std::fs::read(self.directory.join("cookies.txt")).ok()
        } else {
            None
        };
        let _cookie_snapshot = if let Some(raw) = raw {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = self
                .directory
                .join(format!("stream-session-{}-{stamp}.txt", std::process::id()));
            crate::api::private_write(&path, &raw)?;
            cmd.arg("--cookies").arg(&path);
            Some(CookieSnapshot(path))
        } else {
            None
        };
        cmd.arg(format!("https://music.youtube.com/watch?v={id}"));
        crate::process::output(cmd, Duration::from_secs(30), 8 * 1024 * 1024).await
    }

    // A stream may open successfully and immediately break again. Charge each
    // actual reopen against the same budget, even across separate end-file events.
    fn claim_recovery(&self, generation: u64) -> Option<usize> {
        let mut budget = self.recovery_budget.lock().unwrap();
        if self.generation() != generation {
            return None;
        }
        if budget.0 != generation {
            *budget = (generation, 0)
        }
        if budget.1 >= 3 {
            return None;
        }
        budget.1 += 1;
        Some(budget.1)
    }

    async fn load_confirmed(&self, stream: &StreamInfo) -> Result<i64, String> {
        self.diagnostics
            .record(Stage::OpenAudio, Outcome::Started, None);
        let result = self.load_inner(stream).await;
        self.diagnostics.record(
            Stage::OpenAudio,
            if result.is_ok() {
                Outcome::Ready
            } else {
                Outcome::Failed
            },
            result.as_ref().err().map(String::as_str),
        );
        result
    }
    async fn load_inner(&self, stream: &StreamInfo) -> Result<i64, String> {
        #[cfg(feature = "native-mpv")]
        let load_url = if valid_media_url(&stream.url) {
            self.media_relay
                .as_ref()
                .map_err(Clone::clone)?
                .register(&stream.url, &stream.user_agent, &stream.headers)
                .await?
        } else {
            stream.url.clone()
        };
        #[cfg(not(feature = "native-mpv"))]
        let load_url = stream.url.clone();
        self.send(json!(["set_property", "user-agent", stream.user_agent]))
            .await?;
        self.send(json!([
            "set_property",
            "referrer",
            "https://music.youtube.com/"
        ]))
        .await?;
        self.send(json!([
            "set_property",
            "http-header-fields",
            stream.headers
        ]))
        .await?;
        let mut connection = crate::transport::connect(&self.socket)
            .await
            .map_err(|e| e.to_string())?;
        connection
            .write_all(
                format!(
                    "{}\n",
                    json!({"command":["loadfile",load_url,"replace"],"request_id":77})
                )
                .as_bytes(),
            )
            .await
            .map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(connection).lines();
        tokio::time::timeout(Duration::from_secs(18), async {
            let mut wanted = None;
            let mut current = None;
            let mut loaded = None;
            let mut failures = Vec::new();
            while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
                let Ok(event) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if event["request_id"] == 77 {
                    if event["error"] != "success" {
                        return Err("mpv отклонил команду загрузки".to_owned());
                    }
                    wanted = event["data"]["playlist_entry_id"].as_i64();
                }
                match event["event"].as_str() {
                    Some("start-file") => current = event["playlist_entry_id"].as_i64(),
                    Some("file-loaded") => loaded = current,
                    Some("end-file") if event["reason"] == "error" => {
                        if let Some(id) = event["playlist_entry_id"].as_i64() {
                            failures.push(id);
                        }
                    }
                    _ => (),
                }
                if let Some(id) = wanted {
                    if failures.contains(&id) {
                        #[cfg(feature = "native-mpv")]
                        if let Ok(relay) = &self.media_relay {
                            if let Some(reason) = relay.failure(&load_url).await {
                                return Err(reason.to_owned());
                            }
                        }
                        return Err("YouTube не отдал рабочий аудиопоток".into());
                    }
                    if loaded == Some(id) {
                        return Ok(id);
                    }
                }
            }
            Err("Соединение с mpv закрыто".into())
        })
        .await
        .map_err(|_| "Аудиосервер не ответил вовремя".to_owned())?
    }

    async fn start_stream(
        &self,
        id: &str,
        generation: u64,
        retry: bool,
        position: f64,
        backup: &Mutex<Option<StreamInfo>>,
    ) -> Result<(), String> {
        let changed = self.play_change.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.diagnostics.record(
            if retry {
                Stage::Recovery
            } else {
                Stage::Resolve
            },
            Outcome::Started,
            None,
        );
        let saved = backup.lock().await.take();
        let result = if let Some(stream) = saved {
            self.diagnostics
                .record(Stage::AlternateAudio, Outcome::Started, None);
            Ok(stream)
        } else {
            tokio::select! { stream=self.resolve_stream(id, retry)=>stream, _=changed=>return Ok(()) }
        };
        self.diagnostics.record(
            Stage::Resolve,
            if result.is_ok() {
                Outcome::Ready
            } else {
                Outcome::Failed
            },
            result.as_ref().err().map(String::as_str),
        );
        let stream = result?;
        let _guard = self.transition.lock().await;
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        let changed = self.play_change.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        *self.playback.lock().await = None;
        self.send(json!(["set_property", "pause", true])).await?;
        let entry =
            tokio::select! { entry=self.load_confirmed(&stream)=>entry, _=changed=>return Ok(()) };
        let entry = match entry {
            Ok(id) => id,
            Err(error) => {
                {
                    let mut cached = self.streams.lock().await;
                    if cached
                        .get(id)
                        .is_some_and(|(_, item)| item.url == stream.url)
                    {
                        cached.remove(id);
                    }
                }
                *backup.lock().await = stream.into_alternate();
                return Err(error);
            }
        };
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        *self.playback.lock().await = Some(ActivePlayback {
            id: id.to_owned(),
            generation,
            entry,
        });
        if position.is_finite() && position > 0.0 {
            self.send(json!(["seek", position, "absolute+exact"]))
                .await?;
        }
        self.resume_audio().await?;
        Ok(())
    }

    /// Interrupt resolution or confirmed-load waiting without dropping native
    /// engine initialization halfway through. The caller should await its play
    /// future when this returns true; false means no initialization is in flight.
    pub fn interrupt_pending(&self) -> bool {
        let pending = self.pending_generation.load(Ordering::SeqCst);
        if pending == 0 {
            return false;
        }
        if self
            .generation
            .compare_exchange(
                pending,
                pending.wrapping_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
        {
            self.play_change.notify_waiters();
            self.listening.gap(pending);
        }
        true
    }
    pub async fn play(&self, id: String, position: f64, automatic: bool) -> Result<(), String> {
        self.play_with_progress(id, position, automatic, |_| {})
            .await
    }

    pub async fn play_with_progress(
        &self,
        id: String,
        position: f64,
        automatic: bool,
        progress: impl Fn(usize),
    ) -> Result<(), String> {
        let account = self.api.session_generation();
        if !valid_video_id(&id) {
            return Err("Некорректный ID трека".into());
        }
        let position = resume_position(position)?;
        let Some(generation) = self.sleep.begin_play(automatic, &self.generation).await else {
            return Ok(());
        };
        self.pending_generation.store(generation, Ordering::SeqCst);
        let _pending = PendingPlayback {
            slot: &self.pending_generation,
            generation,
        };
        self.play_change.notify_waiters();
        self.listening.begin(&id, generation);
        self.current_track.send_replace(id.clone());
        self.ensure().await?;
        self.reconcile_audio().await?;
        {
            let _guard = self.transition.lock().await;
            if generation != self.generation.load(Ordering::SeqCst) {
                return Ok(());
            }
            *self.playback.lock().await = None;
            self.quiet(true).await?;
        }
        self.open_remote(&id, generation, account, position, false, progress)
            .await
    }

    async fn open_remote(
        &self,
        id: &str,
        generation: u64,
        account: u64,
        position: f64,
        recovery: bool,
        progress: impl Fn(usize),
    ) -> Result<(), String> {
        // This alternate can only be used by this track and this load operation.
        let backup = Mutex::new(None);
        self.retry_remote(generation, account, recovery, progress, |fresh| {
            self.start_stream(id, generation, fresh, position, &backup)
        })
        .await
    }

    async fn retry_remote<F: std::future::Future<Output = Result<(), String>>>(
        &self,
        generation: u64,
        account: u64,
        recovery: bool,
        progress: impl Fn(usize),
        open: impl Fn(bool) -> F,
    ) -> Result<(), String> {
        let current =
            || self.generation() == generation && self.api.session_generation() == account;
        for number in 1..=3 {
            let changed = self.play_change.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !current() {
                return Ok(());
            }
            let attempt = if recovery {
                self.claim_recovery(generation)
                    .ok_or("Поток повторно прервался после восстановления")?
            } else {
                number
            };
            if attempt > 1 {
                progress(attempt);
                let delay = if attempt == 2 { 600 } else { 1800 };
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_millis(delay))=>{},
                    _=changed=>return Ok(()),
                    _=self.api.session_changed(account)=>return Ok(()),
                }
                if !current() {
                    return Ok(());
                }
            }
            let result = open(recovery || attempt > 1).await;
            if !current() {
                return Ok(());
            }
            let Err(error) = result else { return Ok(()) };
            if attempt == 3 || !retryable_stream_error(&error) {
                return Err(error);
            }
            if attempt == 1
                && matches!(
                    error.as_str(),
                    "native_extractor:player_error"
                        | "native_extractor:player_script_unavailable"
                        | "native_extractor:challenge_unavailable"
                        | "native_extractor:youtube_config_unavailable"
                )
            {
                self.api.invalidate_playback_config(account).await;
            }
        }
        unreachable!()
    }

    pub async fn play_local(
        &self,
        id: String,
        path: PathBuf,
        position: f64,
        automatic: bool,
    ) -> Result<(), String> {
        if !crate::local_music::valid_id(&id) {
            return Err("Некорректный локальный трек".into());
        }
        let position = resume_position(position)?;
        let url = reqwest::Url::from_file_path(path)
            .map_err(|_| "Некорректный путь аудиофайла")?
            .to_string();
        let Some(generation) = self.sleep.begin_play(automatic, &self.generation).await else {
            return Ok(());
        };
        self.pending_generation.store(generation, Ordering::SeqCst);
        let _pending = PendingPlayback {
            slot: &self.pending_generation,
            generation,
        };
        self.play_change.notify_waiters();
        self.listening.begin(&id, generation);
        self.current_track.send_replace(id.clone());
        self.ensure().await?;
        self.reconcile_audio().await?;
        let _guard = self.transition.lock().await;
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        *self.playback.lock().await = None;
        self.quiet(true).await?;
        self.send(json!(["set_property", "pause", true])).await?;
        let changed = self.play_change.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        let stream = StreamInfo {
            alternate: None,
            url,
            headers: vec![],
            user_agent: String::new(),
        };
        let entry = tokio::select! {result=self.load_confirmed(&stream)=>result.map_err(|_|"mpv не смог открыть локальный аудиофайл. Проверь файл и подключение диска.".to_owned())?, _=changed=>return Ok(())};
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        *self.playback.lock().await = Some(ActivePlayback {
            id,
            generation,
            entry,
        });
        if position > 0.0 {
            self.send(json!(["seek", position, "absolute+exact"]))
                .await?;
        }
        self.resume_audio().await?;
        Ok(())
    }

    pub async fn recover(&self, id: String, generation: u64, position: f64) -> Result<(), String> {
        self.recover_with_progress(id, generation, position, |_| {})
            .await
    }
    pub async fn recover_with_progress(
        &self,
        id: String,
        generation: u64,
        position: f64,
        progress: impl Fn(usize),
    ) -> Result<(), String> {
        let account = self.api.session_generation();
        if generation != self.generation.load(Ordering::SeqCst)
            || self.current_track.borrow().as_str() != id
        {
            return Ok(());
        }
        self.streams.lock().await.remove(&id);
        self.open_remote(&id, generation, account, position, true, progress)
            .await
    }

    pub async fn snapshot(&self) -> PlayerState {
        self.state.lock().await.clone()
    }

    pub async fn audio_outputs(&self) -> Result<crate::audio_output::Snapshot, String> {
        self.ensure().await?;
        self.reconcile_audio().await
    }
    pub async fn reconcile_audio(&self) -> Result<crate::audio_output::Snapshot, String> {
        let _guard = self.output.gate.lock().await;
        self.audio_snapshot_locked().await
    }
    async fn audio_snapshot_locked(&self) -> Result<crate::audio_output::Snapshot, String> {
        let devices = crate::audio_output::devices(
            self.send(json!(["get_property", "audio-device-list"]))
                .await?,
        )?;
        let preferred = self.output.preferred().await;
        let selected = crate::audio_output::desired(&preferred, &devices).to_owned();
        let current = self.send(json!(["get_property", "audio-device"])).await?;
        if current.as_str() != Some(&selected) {
            self.send(json!(["set_property", "audio-device", selected]))
                .await?;
        }
        let silent = self
            .send(json!(["get_property", "current-ao"]))
            .await
            .ok()
            .and_then(|v| v.as_str().map(|s| s == "null"))
            .unwrap_or(false)
            && self.state.lock().await.active;
        let snapshot = crate::audio_output::Snapshot {
            fallback: preferred != selected,
            preferred,
            selected,
            silent,
            devices,
        };
        self.events
            .publish(crate::player_events::PlayerEvent::AudioOutput(
                snapshot.clone(),
            ));
        Ok(snapshot)
    }
    pub async fn set_audio_output(
        &self,
        name: String,
    ) -> Result<crate::audio_output::Snapshot, String> {
        self.ensure().await?;
        let _guard = self.output.gate.lock().await;
        let devices = crate::audio_output::devices(
            self.send(json!(["get_property", "audio-device-list"]))
                .await?,
        )?;
        if !devices.iter().any(|d| d.name == name) {
            return Err("Этот аудиовыход больше недоступен. Обнови список устройств.".into());
        }
        let previous = self.send(json!(["get_property", "audio-device"])).await?;
        self.send(json!(["set_property", "audio-device", name]))
            .await?;
        if let Err(error) = self.output.save(name).await {
            let _ = self
                .send(json!(["set_property", "audio-device", previous]))
                .await;
            return Err(error);
        }
        self.audio_snapshot_locked().await
    }
    #[cfg(feature = "native-mpv")]
    pub async fn set_equalizer(&self, next: crate::equalizer::Equalizer) -> Result<(), String> {
        next.validate()?;
        // Same lock order as startup. Do not start mpv for a settings edit.
        let server = self.native_server.lock().await;
        let mut current = self.equalizer.lock().await;
        if *current == next {
            return Ok(());
        }
        if server
            .as_ref()
            .is_some_and(crate::native_mpv_ipc::Server::is_running)
            && crate::transport::present(&self.socket)
        {
            self.send(json!([
                "neisora-eq",
                next,
                self.visualizer.load(Ordering::Acquire)
            ]))
            .await?;
        }
        *current = next;
        Ok(())
    }

    pub async fn set_visualizer(&self, enabled: bool) -> Result<(), String> {
        // Serialize configuration with mpv startup AND other filter changes.
        #[cfg(not(feature = "native-mpv"))]
        let mut child = self.child.lock().await;
        #[cfg(feature = "native-mpv")]
        let server = self.native_server.lock().await;
        if self.visualizer.load(Ordering::SeqCst) == enabled {
            return Ok(());
        }
        #[cfg(feature = "native-mpv")]
        let alive = server
            .as_ref()
            .is_some_and(crate::native_mpv_ipc::Server::is_running);
        #[cfg(not(feature = "native-mpv"))]
        let alive = child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if alive && crate::transport::present(&self.socket) {
            if enabled {
                self.send(json!(["af", "add", crate::visualizer::FILTER]))
                    .await?;
            } else {
                self.send(json!(["af", "remove", "@neisora"])).await?;
            }
        }
        self.visualizer.store(enabled, Ordering::SeqCst);
        self.visualizer_wake.notify_one();
        Ok(())
    }
    pub async fn pause_for_sleep(&self) -> Result<(), String> {
        self.listening.finish(None);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.play_change.notify_waiters();
        let _guard = self.transition.lock().await;
        if generation != self.generation.load(Ordering::SeqCst) {
            return Ok(());
        }
        if let Some(active) = self.playback.lock().await.as_mut() {
            active.generation = generation;
        }
        if crate::transport::present(&self.socket) {
            self.send(json!(["set_property", "pause", true])).await?;
        }
        Ok(())
    }
    pub async fn control(&self, action: String, value: Option<f64>) -> Result<(), String> {
        if action == "toggle" {
            self.sleep.allow_play(false).await;
        }
        if self.smooth && matches!(action.as_str(), "toggle" | "pause" | "stop") {
            let generation = self.generation();
            let _guard = self.transition.lock().await;
            if generation != self.generation() {
                return Ok(());
            }
            if action == "stop" {
                self.listening.finish(None);
                self.generation.fetch_add(1, Ordering::SeqCst);
                self.play_change.notify_waiters();
                self.current_track.send_replace(String::new());
                return self.quiet(true).await;
            }
            if action == "toggle" && self.send(json!(["get_property", "pause"])).await? == true {
                return self.resume_audio().await;
            }
            return self.quiet(false).await;
        }
        if action == "seek" {
            let sequence = self.seek_serial.fetch_add(1, Ordering::SeqCst) + 1;
            let generation = self.generation.load(Ordering::SeqCst);
            let _guard = self.seek_lock.lock().await;
            let _transition = self.transition.lock().await;
            if sequence != self.seek_serial.load(Ordering::SeqCst)
                || generation != self.generation.load(Ordering::SeqCst)
            {
                return Ok(());
            }
            self.listening.gap(generation);
            let target = value.filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0);
            self.send(json!(["seek", target, "absolute+exact"])).await?;
            return Ok(());
        }
        if action == "volume" || action == "volume_commit" {
            let volume = value
                .filter(|v| v.is_finite())
                .unwrap_or(70.0)
                .clamp(0.0, 100.0);
            self.state.lock().await.volume = volume;
            if action == "volume_commit" {
                crate::api::private_write(
                    &self.directory.join("volume.json"),
                    volume.to_string().as_bytes(),
                )?;
            }
            if !crate::transport::present(&self.socket) {
                return Ok(());
            }
        }
        let command = match action.as_str() {
            "toggle" => json!(["cycle", "pause"]),
            "pause" => json!(["set_property", "pause", true]),
            "seek" => json!(["seek", value.unwrap_or(0.0).max(0.0), "absolute+exact"]),
            "volume" | "volume_commit" => json!([
                "set_property",
                "volume",
                value.unwrap_or(70.0).clamp(0.0, 100.0)
            ]),
            "stop" => {
                self.listening.finish(None);
                self.generation.fetch_add(1, Ordering::SeqCst);
                self.play_change.notify_waiters();
                self.current_track.send_replace(String::new());
                json!(["stop"])
            }
            _ => return Err("Неизвестная команда плеера".into()),
        };
        self.send(command).await?;
        Ok(())
    }

    pub async fn clear(&self) {
        self.listening.reset_account();
        self.current_track.send_replace(String::new());
        self.play_change.notify_waiters();
        self.session_epoch.fetch_add(1, Ordering::SeqCst);
        self.streams.lock().await.clear();
        #[cfg(feature = "native-mpv")]
        if let Ok(relay) = &self.media_relay {
            relay.clear().await;
        }
    }

    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::Release);
        self.listening.finish(None);
        self.mpv_epoch.fetch_add(1, Ordering::SeqCst);
        crate::process::terminate_all();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.play_change.notify_waiters();
        self.current_track.send_replace(String::new());
        #[cfg(feature = "native-mpv")]
        if let Some(server) = self.native_server.lock().await.take() {
            server.shutdown().await;
        }
        #[cfg(feature = "native-mpv")]
        if let Ok(relay) = &self.media_relay {
            relay.shutdown().await;
        }
        #[cfg(not(feature = "native-mpv"))]
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        crate::transport::cleanup(&self.socket);
        self.listening.flush().await;
    }

    pub async fn prefetch(&self, id: &str) -> Result<(), String> {
        self.prefetch_inner(id, false).await
    }

    #[cfg(feature = "native-mpv")]
    pub async fn prefetch_audio(&self, id: &str) -> Result<(), String> {
        self.prefetch_inner(id, true).await
    }

    async fn prefetch_inner(&self, id: &str, _buffer_audio: bool) -> Result<(), String> {
        let mut track = self.current_track.subscribe();
        let resolved = self.resolve_stream(id, false);
        #[cfg(feature = "native-mpv")]
        let epochs = (
            self.session_epoch.load(Ordering::Acquire),
            self.api.session_generation(),
        );
        tokio::pin!(resolved);
        loop {
            tokio::select! {
                result=&mut resolved=>{
                    let _stream=result?;
                    #[cfg(feature = "native-mpv")]
                    if _buffer_audio {
                        if let Ok(relay)=&self.media_relay {
                            relay.warm(&_stream.url,&_stream.user_agent,&_stream.headers,||
                                epochs==(self.session_epoch.load(Ordering::Acquire),self.api.session_generation())).await;
                        }
                    }
                    return Ok(())
                },
                _=track.changed()=>{if track.borrow().as_str()!=id{return Ok(());}}
            }
        }
    }
}

#[cfg(not(feature = "native-only-extractor"))]
struct CookieSnapshot(PathBuf);
#[cfg(not(feature = "native-only-extractor"))]
impl Drop for CookieSnapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        crate::transport::cleanup(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fade_never_amplifies_or_changes_endpoints() {
        assert_eq!(super::fade_db(0.), -60.);
        assert_eq!(super::fade_db(1.), 0.);
        for n in 1..=12 {
            assert!(super::fade_db(n as f64 / 12.) > super::fade_db((n - 1) as f64 / 12.));
        }
    }
    use super::*;
    #[test]
    fn resume_position_rejects_invalid_values() {
        for value in [-1.0, f64::NAN, f64::INFINITY, 604801.0] {
            assert!(resume_position(value).is_err());
        }
        assert_eq!(resume_position(72.5).unwrap(), 72.5);
        assert_eq!(resume_position(0.0).unwrap(), 0.0);
    }
    #[test]
    fn end_file_classification_uses_last_position_before_eof_reset() {
        assert!(!playback_end_is_broken("eof", 3.0, 2.9));
        assert!(playback_end_is_broken("eof", 3.0, 0.0));
        assert!(playback_end_is_broken("eof", 3.0, 0.5));
        assert!(playback_end_is_broken("error", 3.0, 2.9));
        assert!(!playback_end_is_broken("stop", 3.0, 0.0));
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn stream_failure_keeps_position_when_mpv_resets_time_before_end_file() {
        let directory = std::env::temp_dir().join(format!(
            "neisora-monitor-order-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let player = Player::new(
            directory.clone(),
            Arc::new(crate::sleep_timer::SleepTimer::default()),
            crate::api::Api::new(directory.clone()).unwrap(),
        );
        player.mpv_epoch.store(1, Ordering::SeqCst);
        player.generation.store(7, Ordering::SeqCst);
        *player.playback.lock().await = Some(ActivePlayback {
            id: "hLQl3WQQoQ0".into(),
            generation: 7,
            entry: 42,
        });
        let mut events = player.events.take_receiver().unwrap();
        #[cfg(not(feature = "native-mpv"))]
        let (mut native, monitor) = tokio::net::UnixStream::pair().unwrap();
        #[cfg(feature = "native-mpv")]
        let (mut native, monitor) = tokio::io::duplex(4096);
        player.attach_monitor(1, monitor).await.unwrap();
        for event in [
            json!({"event":"start-file","playlist_entry_id":42}),
            json!({"event":"property-change","name":"duration","data":120.0}),
            json!({"event":"property-change","name":"time-pos","data":36.5}),
            json!({"event":"property-change","name":"time-pos","data":null}),
            json!({"event":"end-file","playlist_entry_id":41,"reason":"error"}),
            json!({"event":"end-file","playlist_entry_id":42,"reason":"error"}),
        ] {
            native
                .write_all(format!("{event}\n").as_bytes())
                .await
                .unwrap();
        }
        let failure = tokio::time::timeout(Duration::from_secs(1), async {
            while let Some(event) = events.recv().await {
                if let crate::player_events::PlayerEvent::StreamError(error) = event {
                    return error;
                }
            }
            panic!("monitor closed without the current stream failure");
        })
        .await;
        drop(native);
        drop(player);
        let _ = std::fs::remove_dir_all(directory);
        let failure = failure.expect("monitor must report the failed stream");
        assert_eq!(failure.id, "hLQl3WQQoQ0");
        assert_eq!(failure.generation, 7);
        assert_eq!(failure.position, 36.5);
    }
    #[cfg(all(unix, not(feature = "native-mpv")))]
    use tokio::process::Command;
    #[test]
    fn rejects_command_payloads_and_non_google_media() {
        assert!(valid_video_id("cK3NMZAUKGw"));
        for id in [
            "--exec=sh",
            "../secret",
            "https://x/y",
            "abc;touch x",
            "cK3NMZAUKG\n",
        ] {
            assert!(!valid_video_id(id));
        }
        assert!(valid_media_url(
            "https://rr1.googlevideo.com/videoplayback?sig=test"
        ));
        for url in [
            "file:///etc/passwd",
            "http://rr1.googlevideo.com/x",
            "https://googlevideo.com.evil.org/x",
            "https://localhost/x",
            "https://user:pass@rr1.googlevideo.com/x",
            "https://rr1.googlevideo.com:123/x",
        ] {
            assert!(!valid_media_url(url));
        }
    }
    #[test]
    fn recovery_is_bounded_per_listen_and_ignores_superseded_tracks() {
        let player = Player::new(
            std::env::temp_dir(),
            Arc::new(crate::sleep_timer::SleepTimer::default()),
            crate::api::Api::new(
                std::env::temp_dir().join(format!("neisora-recovery-api-{}", std::process::id())),
            )
            .unwrap(),
        );
        player.generation.store(1, Ordering::SeqCst);
        for n in 1..=3 {
            assert_eq!(player.claim_recovery(1), Some(n));
        }
        assert_eq!(player.claim_recovery(1), None);
        player.generation.store(2, Ordering::SeqCst);
        assert_eq!(player.claim_recovery(1), None);
        assert_eq!(player.claim_recovery(2), Some(1));
    }

    #[cfg(feature = "native-only-extractor")]
    #[tokio::test]
    #[ignore = "requires tools/listening_https_check.py"]
    async fn https_player_fallback_after_unplayable_without_page_sts() {
        let root = PathBuf::from(std::env::var("NEISORA_LISTENING_TLS_FIXTURE").unwrap());
        assert_eq!(root.parent(), Some(std::path::Path::new("/tmp")));
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("neisora-listening-https-"));
        let port = std::env::var("NEISORA_LISTENING_TLS_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::none())
            .resolve("www.youtube.com", ([127, 0, 0, 1], port).into())
            .resolve("music.youtube.com", ([127, 0, 0, 1], port).into())
            .add_root_certificate(
                reqwest::Certificate::from_pem(&std::fs::read(root.join("cert.pem")).unwrap())
                    .unwrap(),
            )
            .build()
            .unwrap();
        let dir = root.join("player-fixture");
        let mut api = crate::api::Api::new(dir.clone()).unwrap();
        api.client = client.clone();
        api.extraction_client = client.clone();
        api.player_script_client = client;
        api.save_cookies_if_current(
            ".youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tsynthetic-fixture-only\n",
            0,
        )
        .await
        .unwrap();
        let player = Player::new(
            dir,
            Arc::new(crate::sleep_timer::SleepTimer::default()),
            api,
        );
        let id = "abcdefghijk";
        assert_eq!(
            player.resolve_stream(id, false).await.err().as_deref(),
            Some("native_extractor:unplayable")
        );
        let stream = player.resolve_stream(id, true).await.unwrap();
        assert_eq!(
            stream.url,
            "https://fixture.googlevideo.com/videoplayback?fixture=private"
        );
        let report = serde_json::to_string(&player.diagnostics.snapshot()).unwrap();
        for code in ["music_web", "music_mobile", "public_player", "unplayable"] {
            assert!(report.contains(code));
        }
        for sensitive in ["private", "fixture", "googlevideo", id] {
            assert!(!report.contains(sensitive));
        }
    }

    #[test]
    fn alternate_is_single_use_and_keeps_stream_headers() {
        let stream = StreamInfo {
            url: "first".into(),
            alternate: Some("second".into()),
            user_agent: "test".into(),
            headers: vec!["Accept: audio/*".into()],
        };
        let next = stream.into_alternate().unwrap();
        assert_eq!(next.url, "second");
        assert_eq!(next.user_agent, "test");
        assert_eq!(next.headers.len(), 1);
        assert!(next.into_alternate().is_none());
    }

    #[tokio::test]
    async fn transient_player_replies_retry_fresh_but_login_and_cancellation_stop() {
        use std::cell::RefCell;
        let dir = std::env::temp_dir().join(format!("neisora-retry-test-{}", std::process::id()));
        let api = crate::api::Api::new(dir.clone()).unwrap();
        let account = api.session_generation();
        let player = Player::new(
            dir,
            Arc::new(crate::sleep_timer::SleepTimer::default()),
            api,
        );
        player.generation.store(1, Ordering::SeqCst);
        let calls = RefCell::new(Vec::new());
        let progress = RefCell::new(Vec::new());
        player
            .retry_remote(
                1,
                account,
                false,
                |n| progress.borrow_mut().push(n),
                |fresh| {
                    calls.borrow_mut().push(fresh);
                    std::future::ready(match calls.borrow().len() {
                        1 => Err("native_extractor:unplayable".into()),
                        2 => Err("native_extractor:player_error".into()),
                        _ => Ok(()),
                    })
                },
            )
            .await
            .unwrap();
        assert_eq!(*calls.borrow(), [false, true, true]);
        assert_eq!(*progress.borrow(), [2, 3]);
        assert!(player
            .retry_remote(
                1,
                account,
                false,
                |_| panic!("login must not retry"),
                |_| std::future::ready(Err("native_extractor:login_required".into()))
            )
            .await
            .is_err());
        player
            .retry_remote(
                1,
                account,
                true,
                |n| {
                    assert_eq!(n, 2);
                    player.generation.store(2, Ordering::SeqCst);
                    player.play_change.notify_waiters();
                },
                |fresh| {
                    assert!(fresh);
                    assert_eq!(player.generation(), 1);
                    std::future::ready(Err("native_extractor:network_or_http".into()))
                },
            )
            .await
            .unwrap();
    }

    #[cfg(all(unix, not(feature = "native-mpv")))]
    #[tokio::test]
    async fn load_waits_for_real_audio_and_reports_failed_open() {
        let dir = std::env::temp_dir().join(format!("vesper-mpv-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let player = Player::new(
            dir.clone(),
            Arc::new(crate::sleep_timer::SleepTimer::default()),
            crate::api::Api::new(dir.clone()).unwrap(),
        );
        let mut child = Command::new("mpv")
            .args([
                "--no-config",
                "--idle=yes",
                "--ao=null",
                "--no-video",
                "--really-quiet",
            ])
            .arg(format!("--input-ipc-server={}", player.socket.display()))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        drop(connect_mpv(&mut child, &player.socket).await.unwrap());
        let invalid = StreamInfo {
            alternate: None,
            url: dir.join("missing.wav").to_string_lossy().into_owned(),
            user_agent: crate::api::UA.into(),
            headers: vec!["Accept: */*".into()],
        };
        assert!(player.load_confirmed(&invalid).await.is_err());
        // Two seconds of silent PCM, generated without a network or audio device.
        let size = 8000u32 * 2 * 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((size + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        wav.resize(44 + size as usize, 0);
        let file = dir.join("silent.wav");
        std::fs::write(&file, wav).unwrap();
        let valid = StreamInfo {
            url: file.to_string_lossy().into_owned(),
            ..invalid
        };
        assert!(player.load_confirmed(&valid).await.unwrap() > 0);
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        drop(player);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
