#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod account;
mod actions;
mod bans;
mod commands;
mod covers;
mod diagnostic_log;
mod discord;
mod equalizer;
mod feed;
mod local;
mod lyrics;
#[cfg(target_os = "linux")]
mod media;
mod multi;
mod playback;
mod playlist_contents;
mod playlists;
mod prefetch;
mod queue;
mod settings;
mod statistics;
mod storage;
mod updates;
// Qt owns presentation. The existing Rust crates own networking and playback.
use neisora_core::{
    api::Api,
    artwork::Artwork,
    model::{Feed, Item, Queue},
};
use neisora_player::{
    player_events::PlayerEvent,
    queue_owner::{AdvanceReason, QueueAction, QueueOwner, RepeatMode},
    Player,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, CString},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
};
extern "C" {
    fn neisora_qt_memory_defaults();
    fn neisora_qt_run(
        callback: extern "C" fn(*const c_char, usize),
        capture: *const c_char,
        qml: *const c_char,
        check_package: bool,
    ) -> i32;
    fn neisora_qt_level(rms: f64, peak: f64);
    fn neisora_qt_playback(
        generation: u64,
        position: f64,
        duration: f64,
        volume: f64,
        paused: bool,
        buffering: bool,
        active: bool,
    );
    fn neisora_qt_publish(data: *const c_char, size: usize);
}
static BACKEND: OnceLock<Arc<Backend>> = OnceLock::new();
fn publish(event: Value) {
    if let Ok(bytes) = serde_json::to_vec(&event) {
        // Qt copies the payload synchronously and never retains the Rust pointer.
        unsafe { neisora_qt_publish(bytes.as_ptr().cast(), bytes.len()) };
    }
}
fn state(value: Value) {
    publish(json!({"type":"state", "state":value}));
}
fn failure() {
    state(
        json!({"notice":"Не удалось выполнить действие. Проверь подключение и попробуй ещё раз."}),
    );
}
fn image_key(item: &Item) -> std::borrow::Cow<'_, str> {
    if item.source.as_deref() == Some("local") {
        format!(
            "local-art:{}:{}",
            item.id,
            item.local_revision.unwrap_or_default()
        )
        .into()
    } else {
        item.image.as_str().into()
    }
}

fn present(item: &Item, key: &str) -> Value {
    let image = image_key(item);
    let playlist = if item.kind == "song" {
        None
    } else {
        item.play
            .as_ref()
            .and_then(neisora_core::model::watch_payload)
            .or_else(|| neisora_core::model::watch_payload(&item.endpoint))
            .and_then(|v| v["playlistId"].as_str().map(str::to_owned))
            .or_else(|| item.id.strip_prefix("VL").map(str::to_owned))
    };
    json!({"artistLinks":item.artist_links,"albumLink":item.album_link,"artists":if item.artist_links.is_empty(){bans::artists(&item.subtitle)}else{item.artist_links.iter().map(|c|c.name.clone()).collect()},"playlist":playlist,"key":key,"id":item.id,"title":item.title,"subtitle":item.subtitle,"image":image,"kind":item.kind,"duration":item.duration,"source":item.source,"liked":item.liked,"manual":item.manual,"available":item.available,"setVideoId":item.set_video_id,"opensPlayback":item.source.as_deref()==Some("local") || neisora_core::model::watch_payload(&item.endpoint).is_some(),"playable":item.kind == "song" || item.play.is_some()})
}
#[derive(Default)]
struct Catalog {
    items: HashMap<String, Item>,
    images: HashMap<String, String>,
}
impl Catalog {
    fn insert(&mut self, key: String, item: Item) {
        let image = image_key(&item);
        if !image.is_empty() {
            self.images.insert(image.into_owned(), key.clone());
        }
        self.items.insert(key, item);
    }
    fn clear(&mut self) {
        *self = Self::default();
    }
    fn get(&self, key: &str) -> Option<&Item> {
        self.items.get(key)
    }
    fn by_image(&self, raw: &str) -> Option<&Item> {
        self.get(self.images.get(raw)?)
            .filter(|item| image_key(item) == raw)
    }
}
struct Backend {
    multi: multi::Multi,
    logs: diagnostic_log::Logs,
    #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
    multi_fixture: Option<PathBuf>,
    #[cfg(feature = "ui-fixtures")]
    multi_loopback: bool,
    updates: Arc<updates::Updates>,
    api: Api,
    player: Arc<Player>,
    owner: Arc<QueueOwner>,
    artwork: Arc<Artwork>,
    catalog: Mutex<Catalog>,
    discord: discord::Discord,
    stats: statistics::Stats,
    local_music: Arc<neisora_core::local_music::LocalMusic>,
    local_view: Mutex<local::LocalView>,
    local_render: Mutex<Option<(u64, u64, usize)>>,
    local_active: AtomicBool,
    settings_active: AtomicBool,
    smoke_video: String,
    session: neisora_core::session::Session,
    appearance: neisora_core::appearance::Appearance,
    sleep: Arc<neisora_player::sleep_timer::SleepTimer>,
    settings_gate: tokio::sync::Mutex<()>,
    language_revision: AtomicU64,
    settings_revision: AtomicU64,
    wallpaper_theme: Mutex<Option<neisora_core::appearance::Theme>>,
    audio_busy: AtomicBool,
    bans: Mutex<bans::List>,
    ban_search: Mutex<bans::Search>,
    ban_request: AtomicU64,
    listening_busy: AtomicBool,
    history_check: AtomicU64,
    history_head: Mutex<Option<(u64, String)>>,
    visualizer_revision: AtomicU64,
    visualizer_gate: tokio::sync::Mutex<()>,
    system_output: Mutex<String>,
    eq_revision: AtomicU64,
    eq_profiles: tokio::sync::Mutex<equalizer::Bank>,
    volume_revision: AtomicU64,
    volume_gate: tokio::sync::Mutex<()>,
    account_gate: tokio::sync::Mutex<()>,
    account_reset: AtomicBool,
    login_cancel: tokio::sync::watch::Sender<bool>,
    history: neisora_core::history::History,
    restored: Mutex<Option<storage::ResumePoint>>,
    checkpoint_gate: tokio::sync::Mutex<()>,
    checkpoint_clock: Mutex<(std::time::Instant, bool)>,
    history_progress: Mutex<storage::HistoryProgress>,
    cover_generation: AtomicU64,
    share_target: Mutex<Option<String>>,
    likes: Mutex<HashMap<String, bool>>,
    like_revision: AtomicU64,
    contents_request: AtomicU64,
    contents_context: AtomicU64,
    contents: Mutex<Option<playlist_contents::Context>>,
    #[cfg(target_os = "linux")]
    media_state: Arc<std::sync::RwLock<neisora_player::media::Snapshot>>,
    #[cfg(target_os = "linux")]
    media_generation: AtomicU64,
    lyrics_request: AtomicU64,
    lyric_versions_request: AtomicU64,
    lyric_words_request: AtomicU64,
    karaoke: neisora_core::karaoke::Cache,
    lyrics: neisora_core::lyrics::LyricsCache,
    lyric_choices: neisora_core::lyric_choices::Store,
    lyric_choice_gate: tokio::sync::Mutex<()>,
    playlist_gate: tokio::sync::Mutex<()>,
    recordings: neisora_core::catalog::Cache,
    queue_undo: Mutex<Option<queue::Undo>>,
    queue_delivery: Mutex<Option<(u64, usize, bool)>>,
    queue_pages: tokio::sync::Mutex<()>,
    prefetch: Mutex<prefetch::Slot>,
    navigation: Mutex<feed::Navigation>,
    feed_state: Mutex<Option<feed::FeedState>>,
    images: Mutex<HashSet<String>>,
    page: AtomicU64,
    playback: AtomicU64,
    seek_requests: Mutex<u64>,
    playback_changed: tokio::sync::Notify,
    manual: AtomicU64,
    repeat: AtomicUsize,
    lyrics_visible: AtomicBool,
    repeat_gate: tokio::sync::Mutex<()>,
    transitions: tokio::sync::Mutex<()>,
    radio: Arc<tokio::sync::Mutex<()>>,
    runtime: tokio::runtime::Handle,
    directory: PathBuf,
    smoke: bool,
    migration_warning: bool,
}
impl Backend {
    fn selection_index(&self, args: &Value) -> Option<usize> {
        let snapshot = self.owner.shared_snapshot();
        let generation = args["generation"].as_str()?.parse::<u64>().ok()?;
        let index = usize::try_from(args["index"].as_u64()?).ok()?;
        (generation == snapshot.queue_generation && index < snapshot.queue.as_ref()?.items.len())
            .then_some(index)
    }
    fn play_state(&self, generation: u64, value: Value) {
        publish(json!({"type":"state","playbackGeneration":generation.to_string(),"state":value}));
    }
    fn repeat_mode(&self) -> RepeatMode {
        match self.repeat.load(Ordering::Acquire) {
            1 => RepeatMode::All,
            2 => RepeatMode::One,
            _ => RepeatMode::Off,
        }
    }
    fn queue(self: &Arc<Self>) {
        let mut delivery = self.queue_delivery.lock().unwrap();
        #[cfg(target_os = "linux")]
        let snapshot = self.media_queue();
        #[cfg(not(target_os = "linux"))]
        let snapshot = self.owner.shared_snapshot();
        self.multi.queue(&snapshot);
        let generation = snapshot.queue_generation.to_string();
        let can_undo = self
            .queue_undo
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|u| u.valid(&snapshot));
        if let Some(queue) = &snapshot.queue {
            // Hidden queue rows must not read embedded pictures from whole
            // music files. The visible delegates request their own thumbnails.
            for (index, item) in queue
                .items
                .iter()
                .enumerate()
                .skip(snapshot.index.saturating_sub(2))
                .take(18)
            {
                if item.source.as_deref() != Some("local")
                    || index == snapshot.index
                    || index == snapshot.index + 1
                {
                    self.image(item);
                }
            }
        }
        // A finite queue may acquire a continuation without changing its
        // generation. Include length and exhausted state in the cache key.
        let layout = snapshot.queue.as_ref().filter(|q| !q.dynamic).map(|q| {
            (
                snapshot.queue_generation,
                q.items.len(),
                q.continuation.is_some(),
            )
        });
        if layout.is_some() && *delivery == layout {
            publish(
                json!({"type":"queue-selection","playbackGeneration":snapshot.playback_generation.to_string(),
                "state":{"queueIndex":snapshot.index,"queueMoreLoading":false,"shuffleBusy":false,"canUndoQueue":can_undo}}),
            );
            self.warm_next(&snapshot);
            return;
        }
        publish(
            json!({"type":"queue-start","playbackGeneration":snapshot.playback_generation.to_string(),"state":queue::presentation(&snapshot,can_undo)}),
        );
        if let Some(queue) = &snapshot.queue {
            for (chunk, items) in queue.items.chunks(100).enumerate() {
                let rows = items
                    .iter()
                    .enumerate()
                    .map(|(offset, item)| {
                        let index = chunk * 100 + offset;
                        let mut shown = present(item, &format!("queued:{generation}:{index}"));
                        shown["index"] = json!(index);
                        shown["generation"] = json!(generation);
                        shown["selected"] = json!(index == snapshot.index);
                        shown["occurrence"] = json!(queue::occurrence(item, index));
                        shown
                    })
                    .collect();
                let mut event = json!({"type":"queue-chunk"});
                event["items"] = Value::Array(rows);
                publish(event);
            }
        }
        publish(
            json!({"type":"queue-end","playbackGeneration":snapshot.playback_generation.to_string()}),
        );
        // Qt can discard a batch overtaken by a newer playback event.
        *delivery = layout.filter(|_| self.owner.matches_snapshot(&snapshot));
        self.warm_next(&snapshot);
    }
    fn now(self: &Arc<Self>, item: &Item, generation: u64) {
        if self.owner.playback_generation() == generation {
            self.discord.clear();
        }
        self.lyrics_request.fetch_add(1, Ordering::AcqRel);
        self.lyric_versions_request.fetch_add(1, Ordering::AcqRel);
        self.play_state(generation,
            json!({"lyrics":null,"lyricsLoading":false,"lyricsStatus":"","lyricsOffset":0,"lyricVersions":[],"lyricPreview":null,"lyricPreviewing":null,"lyricVersionsLoading":false,"lyricVersionsStatus":"","lyricVersionsError":"","lyricChoiceBusy":false,"lyricSelected":null}),
        );
        self.image(item);
        self.play_state(generation,
            json!({"historyCheck":"","historyChecking":false,"current":self.current_presentation(item),"playbackGeneration":generation.to_string(),"likeBusy":false,"position":0,"duration":0,"playerStatus":"Подключаем трек…","buffering":true,"resolving":true,"active":false}),
        );
        self.load_like(item);
    }
    async fn command(
        self: Arc<Self>,
        action: String,
        args: Value,
        intent: u64,
    ) -> Result<(), String> {
        match action.as_str() {
            #[cfg(feature = "ui-fixtures")]
            "multi-fixture-hold" if self.multi_fixture.is_some() => {
                let _guard = self.transitions.lock().await;
                let changed = self.playback_changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                state(json!({"fixtureTransitionHeld":true}));
                let _ = tokio::time::timeout(std::time::Duration::from_secs(20), changed).await;
                state(json!({"fixtureTransitionHeld":false}));
                return Ok(());
            }
            #[cfg(feature = "ui-fixtures")]
            "multi-fixture-disconnect" if self.multi_fixture.is_some() => {
                if let Some(host) = self.multi.host() {
                    host.disconnect_fixture();
                }
                return Ok(());
            }
            #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
            "multi-fixture-play" if self.multi_fixture.is_some() => {
                let number = args["number"]
                    .as_u64()
                    .filter(|n| (1..=3).contains(n))
                    .ok_or("Некорректный тестовый трек")?;
                let item:Item=serde_json::from_value(json!({"id":format!("aaaaaaaaaa{number}"),"title":format!("Synthetic {number}"),"subtitle":"Synthetic fixture","duration":"0:30","image":"","kind":"song","endpoint":{"watchEndpoint":{"videoId":format!("aaaaaaaaaa{number}")}},"play":null,"selected":true})).map_err(|_|"Некорректный тестовый трек")?;
                if let Some(request) = self.owner.replace(self.single_queue(item, false)) {
                    self.execute(QueueAction::Play(Box::new(request)), intent)
                        .await?;
                }
                return Ok(());
            }
            "multi-host" | "multi-join" | "multi-leave" | "multi-copy" | "multi-remove"
            | "multi-resync" => {
                return self.multi_command(&action, &args).await;
            }
            "update-check" | "update-preferences" | "update-dismiss" | "update-cancel"
            | "update-install" => {
                return self.update_command(&action, &args).await;
            }
            "ban-search" => return self.search_bans(&args, intent).await,
            "ban-track" | "ban-artist" | "unban-track" | "enable-bans" => {
                return self.change_bans(&action, &args, intent).await
            }
            "like" | "share" | "copy-share" | "open-share" | "diagnostics" | "copy-diagnostics"
            | "export-diagnostics" | "export-logs" | "clear-diagnostics" | "dismiss-notice" => {
                return self.actions_command(&action, &args).await;
            }
            "lyrics" | "lyric-versions" | "lyric-preview" | "lyric-select" | "lyric-reset"
            | "lyric-offset" => {
                return self.lyrics_command(&action, &args, intent).await;
            }
            "visualizer-active" => {
                let _guard = self.visualizer_gate.lock().await;
                if self.visualizer_revision.load(Ordering::Acquire) == intent {
                    self.player
                        .set_visualizer(args["enabled"].as_bool().unwrap_or(false))
                        .await?;
                }
                return Ok(());
            }
            "playlist-pick"
            | "playlist-tracks"
            | "playlist-list"
            | "playlist-search"
            | "playlist-choose"
            | "playlist-close"
            | "playlist-reset-search" => {
                return self.contents_command(&action, &args, intent).await;
            }
            "playlist-create" | "playlist-change" | "playlist-item" | "save-collection" => {
                return self.playlist_command(&action, &args).await;
            }
            "more-feed" => {
                return self.more_feed().await;
            }
            "remove-queued" | "move-queued" | "clear-following" | "undo-queue" | "shuffle"
            | "more-queue" => {
                let generation = self.owner.playback_generation();
                if action == "shuffle" {
                    self.play_state(generation, json!({"shuffleBusy":true}));
                }
                let result = self.queue_command(&action, &args, intent).await;
                if action == "shuffle" {
                    self.play_state(generation, json!({"shuffleBusy":false}));
                }
                result?;
            }
            "clear-history" => {
                let page = self.page.load(Ordering::Acquire);
                self.history.clear().await?;
                if self.page.load(Ordering::Acquire) == page
                    && self.navigation.lock().unwrap().showing_history()
                {
                    return self.clone().load_feed("history", json!({}), page).await;
                }
            }
            "language" => {
                let _guard = self.settings_gate.lock().await;
                if self.language_revision.load(Ordering::Acquire) != intent {
                    return Ok(());
                }
                let code = args["code"].as_str().ok_or("Не удалось сохранить язык")?;
                neisora_core::api::private_write(
                    &self.directory.join("language"),
                    code.as_bytes(),
                )?;
                self.api.set_english(code == "en");
                self.navigation.lock().unwrap().invalidate_tabs();
                state(json!({"language":code}));
            }
            "discord" => {
                let cfg = discord::Config {
                    id: args["id"].as_str().unwrap_or_default().into(),
                    enabled: args["enabled"] == true,
                    local: args["local"] == true,
                };
                if self.discord.save(cfg).is_err() {
                    state(json!({"discordError":true}));
                }
                return Ok(());
            }
            "initialize" => {
                self.multi.publish();
                self.discord.publish();
                state(json!({"language":if self.api.english(){"en"}else{"ru"}}));
                self.settings_state().await?;
                if let Some(index) = std::env::args().position(|a| a == "--updated") {
                    if let Some(id) = std::env::args().nth(index + 1) {
                        if neisora_core::updates::install::acknowledge(
                            &self.directory,
                            &id,
                            env!("CARGO_PKG_VERSION"),
                        )
                        .is_ok()
                        {
                            state(json!({"notice":"Обновление установлено."}));
                        }
                    }
                }
                self.initialize_session().await?;
                if self.migration_warning {
                    state(
                        json!({"notice":"Часть настроек прежнего интерфейса не удалось перенести. Старый профиль сохранён."}),
                    );
                }
                return Ok(());
            }
            "visualizer-preferences"
            | "lyrics-visibility"
            | "settings"
            | "theme"
            | "theme-save"
            | "theme-delete"
            | "follow-wallpaper"
            | "audio-output"
            | "audio-refresh"
            | "check-listening"
            | "listening-sync"
            | "sleep" => {
                return self.settings_command(&action, &args, intent).await;
            }
            "login" | "cancel-login" | "logout" => {
                return self.account_command(&action, &args).await;
            }
            "add-folder" | "remove-folder" | "scan-local" | "more-local" => {
                let request = self.page.load(Ordering::Acquire);
                return self.local_command(&action, &args, request).await;
            }
            "smoke-remote" if self.smoke => {
                let queue = self.api.next(json!({"videoId":self.smoke_video})).await?;
                if self.playback.load(Ordering::Acquire) == intent {
                    if let Some(request) = self.owner.replace(queue) {
                        self.execute(QueueAction::Play(Box::new(request)), intent)
                            .await?;
                    }
                }
            }
            "play" | "enqueue" => {
                let key = args["key"].as_str().unwrap_or_default();
                let item = if action == "enqueue" {
                    self.item_for_key(key)
                } else {
                    self.catalog.lock().unwrap().get(key).cloned()
                }
                .ok_or("Карточка уже обновилась")?;
                if action == "enqueue" && self.owner.has_queue() && item.kind == "song" {
                    self.owner.insert(
                        item,
                        args["next"].as_bool().unwrap_or(false),
                        format!("qt-manual-{}", self.manual.fetch_add(1, Ordering::AcqRel)),
                    );
                    self.queue();
                    return Ok(());
                }
                let queue = if action == "enqueue" {
                    self.single_queue(item.clone(), true)
                } else if item.source.as_deref() == Some("local")
                    && !self.local_active.load(Ordering::Acquire)
                {
                    self.single_queue(item.clone(), false)
                } else if item.source.as_deref() == Some("local") {
                    let mut queue = self.local_queue(0);
                    if !queue.items.iter().any(|i| i.id == item.id) {
                        queue.items = vec![item.clone()];
                        queue.continuation = None;
                    }
                    queue.selected = queue
                        .items
                        .iter()
                        .position(|i| i.id == item.id)
                        .ok_or("Локальный список изменился")?;
                    queue
                } else {
                    let Some(queue) = self.queue_for_item(&item, intent).await? else {
                        return Ok(());
                    };
                    queue
                };
                if self.playback.load(Ordering::Acquire) != intent {
                    return Ok(());
                }
                if let Some(request) = self.owner.replace(queue) {
                    self.execute(QueueAction::Play(Box::new(request)), intent)
                        .await?;
                }
            }
            "select" => {
                if let Some(index) = self.selection_index(&args) {
                    let saved = self.owner.shared_snapshot();
                    if storage::restored_radio(&saved) {
                        if index == saved.index {
                            return self.resume(intent).await;
                        }
                        // A saved radio only contains its anchor and manual tail.
                        // Hydration preserves those occurrences before recommendations.
                        if !self.reconnect_radio(saved.into_owned(), intent).await? {
                            return Ok(());
                        }
                    } else {
                        drop(saved);
                    }
                    if let Some(request) = self.owner.select(index) {
                        self.execute(QueueAction::Play(Box::new(request)), intent)
                            .await?;
                    }
                }
            }
            "next" => {
                let saved = self.owner.shared_snapshot();
                if storage::restored_radio(&saved) {
                    if !self.reconnect_radio(saved.into_owned(), intent).await? {
                        return Ok(());
                    }
                } else {
                    drop(saved);
                }
                let action = self
                    .owner
                    .advance(AdvanceReason::ExplicitSkip, self.repeat_mode());
                self.execute(action, intent).await?;
            }
            "previous" => {
                let request = {
                    let _transition = self.transitions.lock().await;
                    if self.playback.load(Ordering::Acquire) != intent {
                        return Ok(());
                    }
                    let snapshot = self.owner.playback_view();
                    let open = snapshot.player_generation == Some(self.player.generation());
                    let restored = self
                        .restored
                        .lock()
                        .unwrap()
                        .as_ref()
                        .filter(|point| point.generation == snapshot.playback_generation)
                        .map(|point| (point.position, point.duration));
                    let position = if open {
                        self.player.snapshot().await.position
                    } else {
                        restored.map_or(0.0, |point| point.0)
                    };
                    if self.playback.load(Ordering::Acquire) != intent {
                        return Ok(());
                    }
                    if position > 3.0 {
                        if open {
                            self.player.control("seek".into(), Some(0.0)).await?;
                        } else if let Some((_, _duration)) = restored {
                            if let Some(point) =
                                self.restored.lock().unwrap().as_mut().filter(|point| {
                                    point.generation == snapshot.playback_generation
                                })
                            {
                                point.position = 0.0;
                            }
                            self.play_state(snapshot.playback_generation, json!({"position":0.0}));
                            #[cfg(target_os = "linux")]
                            self.media_resume_point(snapshot.playback_generation, 0.0, _duration);
                        }
                        self.save_checkpoint().await?;
                        return Ok(());
                    }
                    self.owner.previous_if_current(snapshot.playback_generation)
                };
                if let Some(request) = request {
                    self.execute(QueueAction::Play(Box::new(request)), intent)
                        .await?;
                }
            }
            "toggle" => {
                if self.player.snapshot().await.active
                    && !self
                        .item_for_key("current")
                        .is_some_and(|i| self.blocked(&i))
                {
                    self.player.control("toggle".into(), None).await?;
                } else {
                    self.resume(intent).await?;
                }
            }
            "stop" => {
                let _guard = self.transitions.lock().await;
                if self.playback.load(Ordering::Acquire) != intent {
                    return Ok(());
                }
                let snapshot = self.owner.shared_snapshot();
                let player = self.player.snapshot().await;
                *self.restored.lock().unwrap() = Some(storage::ResumePoint {
                    generation: snapshot.playback_generation,
                    position: player.position,
                    duration: player.duration,
                });
                self.player.control("stop".into(), None).await?;
                self.discord.clear();
                self.play_state(snapshot.playback_generation,json!({"active":false,"paused":true,"buffering":false,"resolving":false,"playerStatus":""}));
                #[cfg(target_os = "linux")]
                self.media_resume_point(
                    snapshot.playback_generation,
                    player.position,
                    player.duration,
                );
                self.save_checkpoint().await?;
            }
            "seek" => {
                let _transition = self.transitions.lock().await;
                let snapshot = self.owner.shared_snapshot();
                if *self.seek_requests.lock().unwrap() != intent
                    || args["_playback"]
                        .as_str()
                        .and_then(|value| value.parse::<u64>().ok())
                        != Some(self.playback.load(Ordering::Acquire))
                    || args["generation"]
                        .as_str()
                        .and_then(|value| value.parse::<u64>().ok())
                        != Some(snapshot.playback_generation)
                    || args["_account"]
                        .as_str()
                        .and_then(|value| value.parse::<u64>().ok())
                        != Some(self.api.session_generation())
                {
                    return Ok(());
                }
                let target = args["value"]
                    .as_f64()
                    .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 604800.0)
                    .ok_or("Некорректная позиция")?;
                if snapshot.player_generation == Some(self.player.generation()) {
                    self.player.control("seek".into(), Some(target)).await?;
                } else {
                    // A paused checkpoint has no open mpv entry yet. Match the
                    // original UI: edit its resume position without starting audio.
                    let (position, _duration) = {
                        let mut restored = self.restored.lock().unwrap();
                        let Some(point) = restored
                            .as_mut()
                            .filter(|point| point.generation == snapshot.playback_generation)
                        else {
                            return Ok(());
                        };
                        point.position = if point.duration > 0.0 {
                            target.min(point.duration)
                        } else {
                            target
                        };
                        (point.position, point.duration)
                    };
                    self.play_state(snapshot.playback_generation, json!({"position":position}));
                    #[cfg(target_os = "linux")]
                    self.media_resume_point(snapshot.playback_generation, position, _duration);
                }
            }
            "equalizer" => self.edit_eq(&args, intent).await?,
            "volume" | "volume-live" => {
                let _guard = self.volume_gate.lock().await;
                if self.volume_revision.load(Ordering::Acquire) != intent {
                    return Ok(());
                }
                let volume = args["value"]
                    .as_f64()
                    .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
                    .ok_or("Некорректная громкость")?;
                self.player
                    .control(
                        if action == "volume" {
                            "volume_commit".into()
                        } else {
                            "volume".into()
                        },
                        Some(volume),
                    )
                    .await?;
                #[cfg(target_os = "linux")]
                self.media_volume(volume);
                state(json!({"volume":volume}));
            }
            "repeat" | "repeat-mode" => {
                let _guard = self.repeat_gate.lock().await;
                let repeat = if action == "repeat" {
                    (self.repeat.load(Ordering::Acquire) + 1) % 3
                } else {
                    match args["mode"].as_str() {
                        Some("all") => 1,
                        Some("one") => 2,
                        _ => 0,
                    }
                };
                neisora_core::api::private_write(
                    &self.directory.join("repeat.txt"),
                    ["off", "all", "one"][repeat].as_bytes(),
                )?;
                self.repeat.store(repeat, Ordering::Release);
                #[cfg(target_os = "linux")]
                self.media_queue();
                state(json!({"repeat":(["off","all","one"][repeat])}));
            }
            "artwork" => {
                let raw = args["image"].as_str().unwrap_or_default();
                let cached = self.catalog.lock().unwrap().by_image(raw).cloned();
                let item = cached
                    .or_else(|| {
                        self.ban_search
                            .lock()
                            .unwrap()
                            .catalog
                            .by_image(raw)
                            .cloned()
                    })
                    .or_else(|| self.owner.find_item(|item| image_key(item) == raw));
                if let Some(item) = item {
                    self.image_sized(&item, args["large"].as_bool() == Some(true));
                    self.preview_cover(&item);
                }
            }
            "smoke-play" if self.smoke => {
                let folder = self.directory.join("synthetic-music");
                std::fs::create_dir_all(&folder).map_err(|_| "Нет тестовой папки")?;
                make_tone(&folder.join("smoke.wav"))?;
                neisora_core::api::private_write(
                    &folder.join("smoke.lrc"),
                    b"[00:00.00]Synthetic local lyric fixture
[00:10.00]Exact line seek
[00:20.00]Real timestamps only
",
                )?;
                if self.local_music.status().folders.is_empty() {
                    self.local_music.add_folder(folder)?;
                }
                for _ in 0..100 {
                    if self.local_music.status().total > 0 {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                let indexed = self
                    .local_music
                    .page(String::new(), String::new(), String::new(), 0)
                    .items
                    .into_iter()
                    .next()
                    .ok_or("Тестовый WAV не проиндексирован")?;
                let item: Item = serde_json::from_value(json!({"id":"local:0000000000000000000000000000000000000000","title":"Проверка встроенного звука","subtitle":"Синтетический WAV · 30 секунд","source":"local","image":"","kind":"song","duration":"0:30","endpoint":{},"play":null,"selected":true})).map_err(|e|e.to_string())?;
                let queue = Queue {
                    title: "Проверка Qt + libmpv".into(),
                    items: (1..=3)
                        .map(|i| {
                            let mut copy = item.clone();
                            copy.title = format!("Проверка встроенного звука {i}");
                            copy.id = indexed.id.clone();
                            copy.source = Some("local".into());
                            copy
                        })
                        .collect(),
                    selected: 0,
                    dynamic: false,
                    context: json!({}),
                    continuation: None,
                    update_section: None,
                    shuffled: false,
                    excluded: vec![],
                };
                if let Some(request) = self.owner.replace(queue) {
                    self.execute(QueueAction::Play(Box::new(request)), intent)
                        .await?;
                }
            }
            _ => return Err("Неизвестная команда".into()),
        }
        if matches!(
            action.as_str(),
            "enqueue"
                | "toggle"
                | "seek"
                | "remove-queued"
                | "move-queued"
                | "clear-following"
                | "undo-queue"
                | "shuffle"
                | "more-queue"
        ) {
            self.save_checkpoint().await?;
        }
        Ok(())
    }
}
extern "C" fn dispatch(data: *const c_char, length: usize) {
    if data.is_null() || length > 64 * 1024 {
        return;
    }
    // The synchronous callback receives a Qt-owned byte slice valid until return.
    let raw = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) };
    let Some((action, mut args, account)) = commands::parse(raw) else {
        if let (Some(this), Ok(value)) = (BACKEND.get(), serde_json::from_slice::<Value>(raw)) {
            if value["action"]
                .as_str()
                .is_some_and(|s| s.starts_with("multi-"))
            {
                this.multi.trace.fail(
                    neisora_multilistening::trace::Stage::CommandRejected,
                    neisora_multilistening::trace::Fault::InvalidCommand,
                );
                this.multi.patch(json!({"busy":false,"error":"Некорректная команда MultiListening. Проверь имя и приглашение."}));
            }
        }
        return;
    };
    let Some(this) = BACKEND.get().cloned() else {
        return;
    };
    if action == "system-output" {
        *this.system_output.lock().unwrap() = args["key"].as_str().unwrap_or_default().into();
        let backend = this.clone();
        this.runtime.spawn(async move {
            backend.eq_output(None).await;
        });
        return;
    }
    let account = account.unwrap_or_else(|| this.api.session_generation());
    if this.api.session_generation() != account {
        return;
    }
    args["_account"] = json!(account.to_string());
    if this.multi.is_guest() && multi::changes_playback(&action) {
        state(
            json!({"notice":"Воспроизведением управляет ведущий. Выйди из комнаты, чтобы включить свою музыку."}),
        );
        return;
    }
    if matches!(action.as_str(), "multi-host" | "multi-join" | "multi-leave") {
        let request = this.multi.revision.fetch_add(1, Ordering::AcqRel) + 1;
        args["_multi"] = json!(request);
        this.multi.changed.notify_waiters();
    }

    if this.account_reset.load(Ordering::Acquire) && action != "cancel-login" && action != "logout"
    {
        return;
    }
    if action == "statistics" {
        this.stats.control(
            args["operation"].as_str().unwrap_or_default(),
            args["days"].as_u64().unwrap_or(7) as u32,
        );
        return;
    }
    // Resolve the service synchronously so subsequent copy/open uses the chosen host.
    if action == "share-service" {
        let mut target = this.share_target.lock().unwrap();
        if let Some(url) = target.as_mut() {
            if let Some(next) = actions::service_link(url, args["youtube"] == true) {
                *url = next;
                publish(
                    json!({"type":"state","accountGeneration":args["_account"],"state":{"shareUrl":url,"shareCopied":false,"shareError":""}}),
                );
            }
        }
        return;
    }
    // A row from an obsolete/shortened view must not cancel an already accepted
    // play request by advancing the intent counter or notifying its load task.
    if action == "select" && this.selection_index(&args).is_none() {
        return;
    }
    if action == "cancel-login" || action == "logout" {
        this.login_cancel.send_replace(true);
    }
    let is_account = matches!(action.as_str(), "login" | "logout" | "cancel-login");
    let is_feed = matches!(
        action.as_str(),
        "home"
            | "details"
            | "search"
            | "browse"
            | "overview"
            | "local"
            | "mixes"
            | "liked"
            | "library"
            | "history"
            | "back"
            | "forward"
            | "refresh"
            | "settings"
    );
    let is_play = matches!(
        action.as_str(),
        "play" | "select" | "next" | "stop" | "smoke-play" | "smoke-remote" | "multi-fixture-play"
    ) || (action == "previous" && this.owner.can_previous())
        || (action == "enqueue" && !this.owner.has_queue());
    if is_feed {
        this.local_active.store(false, Ordering::Release);
    }
    let is_lyric = matches!(
        action.as_str(),
        "lyrics"
            | "lyric-versions"
            | "lyric-preview"
            | "lyric-select"
            | "lyric-reset"
            | "lyric-offset"
    );
    let is_contents = matches!(
        action.as_str(),
        "playlist-pick"
            | "playlist-tracks"
            | "playlist-list"
            | "playlist-search"
            | "playlist-reset-search"
            | "playlist-close"
    );
    // A previous popup's late close must not advance the active picker's request.
    if action == "playlist-close" && !this.contents_matches(&args) {
        return;
    }
    if is_contents && action != "playlist-close" && this.contents_busy() {
        return;
    }
    let is_settings = matches!(
        action.as_str(),
        "theme"
            | "lyrics-visibility"
            | "theme-save"
            | "theme-delete"
            | "follow-wallpaper"
            | "visualizer-preferences"
    );
    let request = if action == "ban-search" {
        this.ban_request.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "visualizer-active" {
        this.visualizer_revision.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "seek" {
        // Register while checking the owner under the same short lock: an old
        // track's late seek must not cancel a newer track's accepted request.
        let mut sequence = this.seek_requests.lock().unwrap();
        if args["generation"]
            .as_str()
            .and_then(|value| value.parse::<u64>().ok())
            != Some(this.owner.playback_generation())
        {
            return;
        }
        args["_playback"] = json!(this.playback.load(Ordering::Acquire).to_string());
        *sequence = sequence.wrapping_add(1);
        *sequence
    } else if action == "language" {
        this.language_revision.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "equalizer" {
        this.eq_revision.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "volume" || action == "volume-live" {
        this.volume_revision.fetch_add(1, Ordering::AcqRel) + 1
    } else if is_settings {
        this.settings_revision.fetch_add(1, Ordering::AcqRel) + 1
    } else if is_contents {
        this.contents_request.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "lyric-versions" || action == "lyric-preview" {
        this.lyric_versions_request.fetch_add(1, Ordering::AcqRel) + 1
    } else if action == "lyric-offset" {
        this.lyrics_request.load(Ordering::Acquire)
    } else if is_lyric {
        this.lyrics_request.fetch_add(1, Ordering::AcqRel) + 1
    } else if is_feed {
        this.page.fetch_add(1, Ordering::AcqRel) + 1
    } else if is_play {
        this.playback.fetch_add(1, Ordering::AcqRel) + 1
    } else {
        this.playback.load(Ordering::Acquire)
    };
    if action == "playlist-pick" || action == "playlist-tracks" {
        this.contents_context.store(request, Ordering::Release);
    }
    if action == "ban-search" {
        this.ban_state(request,account,json!({"banResults":[],"banSearchLoading":!args["query"].as_str().unwrap_or_default().trim().is_empty(),"banSearchError":"","banSearchDone":false}));
    }
    if is_contents {
        publish(json!({"type":"state","choicesGeneration":request.to_string(),"state":{}}));
    }
    if is_play {
        this.playback_changed.notify_waiters();
        publish(
            json!({"type":"state","playIntent":request.to_string(),"state":{"queueLoading":true,"pendingKey":args["key"].as_str().unwrap_or_default()}}),
        );
    }
    this.runtime.clone().spawn(async move {
        if this.api.session_generation()!=account {return;}
        let result = if is_feed {
            this.clone().feed(&action, args, request).await
        } else {
            this.clone().command(action, args, request).await
        };
        // Login/logout intentionally change the epoch themselves. Other old
        // requests must not publish even a generic error into the next account.
        if !is_account && this.api.session_generation()!=account {return;}
        if let Err(error)=&result {
            if !is_play || this.playback.load(Ordering::Acquire)==request {
                this.player.diagnostics.record(neisora_core::diagnostics::Stage::Control,neisora_core::diagnostics::Outcome::Failed,Some(error));
            }
        }
        if is_play {publish(json!({"type":"state","playIntent":request.to_string(),"state":{"queueLoading":false,"pendingKey":""}}));}
        if this.smoke && result.is_err(){eprintln!("Qt smoke command rejected or failed");}
        if result.is_err()
            && (!is_feed || this.page.load(Ordering::Acquire) == request)
            && (!is_play || this.playback.load(Ordering::Acquire) == request)
        {
            if is_feed {this.view_state(request,json!({"feedError":true,"loading":false,"status":"Музыка пока не загрузилась. Проверь подключение и попробуй обновить страницу."}));return;}
            if !result.as_ref().err().is_some_and(|e|e.starts_with("qt_player:")){failure();}
        }
    });
}
fn make_tone(path: &std::path::Path) -> Result<(), String> {
    let rate = 48000u32;
    let samples = rate * 30;
    let size = samples * 2;
    let mut wav = Vec::with_capacity(size as usize + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(size + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    for i in 0..samples {
        let sample =
            ((i as f64 * 440.0 * std::f64::consts::TAU / rate as f64).sin() * 800.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    neisora_core::api::private_write(path, &wav)
}
// Disk QML has access to the native command bridge. It is a development
// input, never a customization mechanism for the primary account.
fn qml_entry(
    args: &[String],
    production: bool,
    development: bool,
) -> Result<Option<PathBuf>, &'static str> {
    let custom = args.iter().position(|a| a == "--qml-dir");
    if production || !development {
        return if custom.is_some() {
            Err("Внешний QML разрешён только в тестовом профиле сборки разработки")
        } else {
            Ok(None)
        };
    }
    if let Some(i) = custom {
        let dir = args
            .get(i + 1)
            .filter(|s| !s.is_empty())
            .ok_or("Не указан каталог QML")?;
        let entry = PathBuf::from(dir).join("Main.qml");
        return entry
            .is_file()
            .then_some(Some(entry))
            .ok_or("Не найден Main.qml");
    }
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("qml/Main.qml");
    Ok(entry.is_file().then_some(entry))
}

#[test]
fn external_qml_is_development_only_and_never_uses_primary_profile() {
    let args = vec![
        "--qml-dir".into(),
        format!("{}/qml", env!("CARGO_MANIFEST_DIR")),
    ];
    for (production, development) in [(true, true), (false, false), (true, false)] {
        assert!(qml_entry(&args, production, development).is_err());
        assert!(qml_entry(&[], production, development).unwrap().is_none());
    }
    assert!(qml_entry(&args, false, true).unwrap().is_some());
    assert!(qml_entry(&args[..1], false, true).is_err());
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("neisora-qt {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Set process-local defaults before any worker threads or Qt plugins start.
    unsafe { neisora_qt_memory_defaults() };
    let capture = args
        .iter()
        .position(|a| a == "--capture-dir")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
    let production_profile = args.iter().any(|arg| arg == "--production-profile");
    let check_package = args.iter().any(|arg| arg == "--check-package");
    if args.iter().any(|arg| arg == "--multi-fixture-loopback") && !cfg!(feature = "ui-fixtures") {
        return Err(
            "Loopback MultiListening fixtures require the ui-fixtures build feature".into(),
        );
    }
    if check_package && (production_profile || !capture.is_empty()) {
        return Err("Use --check-package only with a disposable preview profile".into());
    }
    if production_profile && !capture.is_empty() {
        return Err("Проверки --capture-dir требуют отдельного preview-профиля".into());
    }
    // Package checks and captures always use the disposable preview profile.
    let production_profile =
        production_profile || (cfg!(feature = "stable") && !check_package && capture.is_empty());
    let qml = qml_entry(
        &args,
        production_profile,
        cfg!(any(debug_assertions, feature = "ui-fixtures")),
    )?;
    let qml = CString::new(
        qml.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )?;
    let capture = CString::new(capture)?;
    let directory =
        dirs::config_dir()
            .ok_or("Нет каталога настроек")?
            .join(if production_profile {
                "local.kumite.vesper"
            } else {
                "neisora-qt-preview"
            });
    std::fs::create_dir_all(&directory)?;
    neisora_core::platform::private_directory(&directory)?;
    let updated = args
        .iter()
        .position(|a| a == "--updated")
        .and_then(|i| args.get(i + 1));
    if !neisora_core::updates::install::may_start(
        &directory,
        updated.map(String::as_str),
        env!("CARGO_PKG_VERSION"),
    )? {
        return Ok(());
    }
    #[cfg(unix)]
    let Some(mut instance) = neisora_core::platform::ProfileInstance::acquire(&directory)?
    else {
        return Ok(());
    };
    #[cfg(target_os = "linux")]
    let migration_warning = production_profile
        && dirs::data_local_dir().is_some_and(|root| {
            neisora_core::ui_migration::import_webkit_ui(
                &root.join("local.kumite.vesper"),
                &directory,
            )
            .is_err()
        });
    #[cfg(not(target_os = "linux"))]
    let migration_warning = false;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    // Retain the profile lock until shutdown. Only the fixed activation byte
    // may raise the existing window, never a command or URL.
    #[cfg(windows)]
    let Some(mut instance) =
        runtime.block_on(neisora_core::platform::ProfileInstance::acquire(&directory))?
    else {
        return Ok(());
    };
    #[cfg(windows)]
    runtime.spawn(instance.listener(|| publish(json!({"type":"window","action":"raise"}))));
    #[cfg(unix)]
    if let Some(socket) = instance.take_socket() {
        let _guard = runtime.enter();
        let socket = tokio::net::UnixDatagram::from_std(socket)?;
        runtime.spawn(async move {
            let mut message = [0; 2];
            while let Ok(size) = socket.recv(&mut message).await {
                if message[..size] == [1] {
                    publish(json!({"type":"window","action":"raise"}));
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        });
    }
    let api = Api::new(directory.clone())?;
    if std::fs::metadata(directory.join("language")).is_ok_and(|m| m.len() == 2) {
        api.set_english(std::fs::read(directory.join("language")).is_ok_and(|v| v == b"en"));
    }
    let sleep = Arc::new(neisora_player::sleep_timer::SleepTimer::default());
    let player = Arc::new(
        Player::new(directory.clone(), sleep.clone(), api.clone()).with_smooth_transitions(),
    );
    let profiles = equalizer::Bank::read(&directory);
    runtime.block_on(player.set_equalizer(profiles.active()))?;
    let local_music = Arc::new(neisora_core::local_music::LocalMusic::new(
        directory.clone(),
    ));
    let mut local_updates = local_music.subscribe_updates();
    {
        let _guard = runtime.enter();
        local_music.start();
    }
    let smoke_video = args
        .iter()
        .position(|arg| arg == "--smoke-video")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "dQw4w9WgXcQ".into());
    if smoke_video.len() != 11
        || !smoke_video
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err("Некорректный публичный ID".into());
    }
    let this = Arc::new(Backend {
        multi: multi::Multi::new(&directory),
        logs: diagnostic_log::Logs::new(&directory, production_profile),
        #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
        multi_fixture: if !production_profile {
            args.iter()
                .position(|a| a == "--multi-fixture-audio")
                .and_then(|i| args.get(i + 1))
                .map(PathBuf::from)
        } else {
            None
        },
        #[cfg(feature = "ui-fixtures")]
        multi_loopback: !production_profile && args.iter().any(|a| a == "--multi-fixture-loopback"),
        updates: updates::Updates::new(directory.clone()),
        bans: Mutex::new(bans::List::load(&directory)?),
        api,
        player: player.clone(),
        owner: Arc::new(QueueOwner::default()),
        artwork: Arc::new(Artwork::new(directory.clone())?),
        catalog: Mutex::new(Catalog::default()),
        ban_search: Mutex::new(bans::Search::default()),
        ban_request: AtomicU64::new(0),
        discord: discord::Discord::new(&directory, &runtime),
        stats: statistics::Stats::new(
            directory.clone(),
            local_music.clone(),
            runtime.handle().clone(),
        ),
        local_music,
        local_view: Mutex::new(local::LocalView::default()),
        local_render: Mutex::new(None),
        local_active: AtomicBool::new(false),
        settings_active: AtomicBool::new(false),
        smoke_video,
        session: neisora_core::session::Session::new(directory.clone()),
        appearance: neisora_core::appearance::Appearance::new(directory.clone()),
        sleep,
        settings_gate: tokio::sync::Mutex::new(()),
        language_revision: AtomicU64::new(0),
        settings_revision: AtomicU64::new(0),
        wallpaper_theme: Mutex::new(None),
        audio_busy: AtomicBool::new(false),
        listening_busy: AtomicBool::new(false),
        history_check: AtomicU64::new(0),
        history_head: Mutex::new(None),
        visualizer_revision: AtomicU64::new(0),
        visualizer_gate: tokio::sync::Mutex::new(()),
        system_output: Mutex::default(),
        eq_revision: AtomicU64::new(0),
        eq_profiles: tokio::sync::Mutex::new(profiles),
        volume_revision: AtomicU64::new(0),
        volume_gate: tokio::sync::Mutex::new(()),
        account_gate: tokio::sync::Mutex::new(()),
        account_reset: AtomicBool::new(false),
        login_cancel: tokio::sync::watch::channel(false).0,
        history: neisora_core::history::History::new(directory.clone()),
        restored: Mutex::new(None),
        checkpoint_gate: tokio::sync::Mutex::new(()),
        checkpoint_clock: Mutex::new((std::time::Instant::now(), true)),
        history_progress: Mutex::new(storage::HistoryProgress::default()),
        cover_generation: AtomicU64::new(0),
        share_target: Mutex::new(None),
        likes: Mutex::new(HashMap::new()),
        like_revision: AtomicU64::new(0),
        contents_request: AtomicU64::new(0),
        contents_context: AtomicU64::new(0),
        contents: Mutex::new(None),
        #[cfg(target_os = "linux")]
        media_state: Arc::new(std::sync::RwLock::new(Default::default())),
        #[cfg(target_os = "linux")]
        media_generation: AtomicU64::new(0),
        lyrics_request: AtomicU64::new(0),
        lyric_versions_request: AtomicU64::new(0),
        lyric_words_request: AtomicU64::new(0),
        karaoke: Default::default(),
        lyrics: Default::default(),
        lyric_choice_gate: tokio::sync::Mutex::new(()),
        playlist_gate: tokio::sync::Mutex::new(()),
        lyric_choices: neisora_core::lyric_choices::Store::new(directory.clone()),
        recordings: Default::default(),
        queue_undo: Mutex::new(None),
        queue_delivery: Mutex::new(None),
        queue_pages: tokio::sync::Mutex::new(()),
        prefetch: Mutex::new(prefetch::Slot::default()),
        navigation: Mutex::new(feed::Navigation::default()),
        feed_state: Mutex::new(None),
        images: Mutex::new(HashSet::new()),
        page: AtomicU64::new(0),
        playback: AtomicU64::new(0),
        seek_requests: Mutex::new(0),
        playback_changed: tokio::sync::Notify::new(),
        manual: AtomicU64::new(1),
        repeat: AtomicUsize::new(storage::read_repeat(&directory)),
        lyrics_visible: AtomicBool::new(storage::read_lyrics_visible(&directory)),
        repeat_gate: tokio::sync::Mutex::new(()),
        transitions: tokio::sync::Mutex::new(()),
        radio: Arc::new(tokio::sync::Mutex::new(())),
        runtime: runtime.handle().clone(),
        directory,
        smoke: !capture.as_bytes().is_empty(),
        migration_warning,
    });
    let _ = BACKEND.set(this.clone());
    let diagnostic_worker = this.start_diagnostic_log();
    this.updates
        .worker(runtime.handle(), production_profile && !check_package);
    let wallpaper_backend = this.clone();
    runtime.spawn(async move {
        wallpaper_backend.refresh_wallpaper().await;
        if let Ok(mut changes) = neisora_core::wallpaper::watch_changes() {
            while changes.changed().await.is_some() {
                wallpaper_backend.refresh_wallpaper().await;
            }
        }
    });
    #[cfg(target_os = "linux")]
    {
        this.start_media()?;
        this.media_queue();
    }
    let local_backend = this.clone();
    runtime.spawn(async move {
        while local_updates.recv().await.is_ok() {
            local_backend.render_local(local_backend.page.load(Ordering::Acquire));
            if local_backend.settings_active.load(Ordering::Acquire) {
                local_backend.local_status();
            }
        }
    });
    // A hotplug burst needs one running refresh and at most one follow-up.
    // Only the ordered AudioOutput event publishes device state to QML.
    let (refresh_audio, mut changes) = tokio::sync::watch::channel(());
    let audio_player = player.clone();
    let audio_worker = runtime.spawn(async move {
        while changes.changed().await.is_ok() {
            let _ = audio_player.reconcile_audio().await;
        }
    });
    let mut receiver = player.events.take_receiver().ok_or("Нет канала событий")?;
    let event_backend = this.clone();
    runtime.spawn(async move {
        let mut smoke_reported = false;
        while let Some(event) = receiver.recv().await {
            match event {
                PlayerEvent::State(value) => {
                    let view = event_backend.owner.shared_snapshot();
                    if view.player_generation != Some(event_backend.player.generation()) {
                        continue;
                    }
                    if event_backend.smoke
                        && !smoke_reported
                        && value.active
                        && value.duration > 20.0
                        && value.position > 1.0
                    {
                        eprintln!("Qt smoke: embedded player active with advancing position");
                        smoke_reported = true;
                    }
                    event_backend.multi.sample(&view, &value);
                    let item = view
                        .queue
                        .as_ref()
                        .and_then(|queue| queue.items.get(view.index));
                    if let Some(item) = item {
                        event_backend
                            .stats
                            .sample(view.playback_generation, item, &value);
                    }
                    event_backend
                        .discord
                        .sample(view.playback_generation, item, &value, || {
                            event_backend.owner.matches_snapshot(&view)
                                && view.player_generation == Some(event_backend.player.generation())
                        });
                    event_backend.observe_playback(&value, view.playback_generation, item);
                    #[cfg(target_os = "linux")]
                    event_backend.media_playback(view.playback_generation, &value);
                    // Only scalar copies cross the ABI. Qt queues them on the GUI thread.
                    unsafe {
                        neisora_qt_playback(
                            view.playback_generation,
                            value.position,
                            value.duration,
                            value.volume,
                            value.paused,
                            value.buffering,
                            value.active,
                        )
                    };
                }
                PlayerEvent::TrackEnded { generation } => {
                    if event_backend.multi.is_guest() {
                        continue;
                    }
                    let intent = event_backend.playback.load(Ordering::Acquire);
                    let backend = event_backend.clone();
                    tokio::spawn(async move {
                        let guard = backend.transitions.lock().await;
                        if backend.playback.load(Ordering::Acquire) != intent
                            || backend.owner.shared_snapshot().player_generation != Some(generation)
                            || backend.player.generation() != generation
                        {
                            return;
                        }
                        backend.discord.clear();
                        let action = backend
                            .owner
                            .advance_from_player(generation, backend.repeat_mode());
                        drop(guard);
                        if let Err(error) = backend.execute(action, intent).await {
                            if !error.starts_with("qt_player:") {
                                failure();
                            }
                        }
                    });
                }
                PlayerEvent::StreamError(error) => {
                    if event_backend.owner.shared_snapshot().player_generation
                        == Some(error.generation)
                    {
                        event_backend.discord.clear();
                    }
                    let backend = event_backend.clone();
                    tokio::spawn(async move {
                        backend.recover_stream(error).await;
                    });
                }
                PlayerEvent::AudioLevel(level) => unsafe {
                    neisora_qt_level(level.rms.into(), level.peak.into())
                },
                PlayerEvent::AudioOutput(output) => {
                    event_backend.eq_output(Some(&output.selected)).await;
                    state(json!({"audio":output}));
                }
                PlayerEvent::AudioDevicesChanged => {
                    refresh_audio.send_replace(());
                }
                PlayerEvent::SleepTimerState(timer) => state(json!({"sleep":timer})),
                PlayerEvent::SleepTimerFired => {
                    if event_backend.multi.is_guest() {
                        event_backend.multi.suspended.store(true, Ordering::Release);
                        event_backend.multi.patch(json!({"suspended":true}));
                    }
                    // Expiration can cancel extraction before an audio entry is
                    // bound to the owner. Its notice belongs to the timer event,
                    // while playback changes still require the bound generation.
                    state(json!({"notice":"Таймер сна остановил воспроизведение"}));
                    let snapshot = event_backend.owner.playback_view();
                    let generation = event_backend.player.generation();
                    if snapshot
                        .player_generation
                        .is_some_and(|g| g.wrapping_add(1) == generation)
                    {
                        event_backend.discord.clear();
                        event_backend
                            .owner
                            .bind_player_generation(snapshot.playback_generation, generation);
                        event_backend.play_state(
                            snapshot.playback_generation,
                            json!({"paused":true,"buffering":false,"resolving":false}),
                        );
                        let backend = event_backend.clone();
                        tokio::spawn(async move {
                            let _ = backend.save_checkpoint().await;
                        });
                    }
                }
                PlayerEvent::ListeningSync(status) => state(json!({"listening":status})),
                PlayerEvent::Error(_) => failure(),
            }
        }
    });
    {
        let _guard = runtime.enter();
        player.start();
    }
    let result = unsafe { neisora_qt_run(dispatch, capture.as_ptr(), qml.as_ptr(), check_package) };
    this.login_cancel.send_replace(true);
    runtime.block_on(this.clone().leave_multi());
    audio_worker.abort();
    diagnostic_worker.abort();
    this.logs.flush(
        this.player.diagnostics.snapshot(),
        this.multi.trace.snapshot(),
    );
    *this.prefetch.lock().unwrap() = prefetch::Slot::default();
    let _ = runtime.block_on(this.save_checkpoint());
    let _ = runtime.block_on(this.session.commit_selection());
    this.stats.stop();
    runtime.block_on(this.discord.shutdown());
    runtime.block_on(player.shutdown());
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    if let Some(pending) = this.updates.take_pending() {
        if let Err(error) = pending.launch() {
            let _ = neisora_core::api::private_write(
                &this.directory.join("update-result.json"),
                br#"{"state":"failed"}"#,
            );
            drop(instance);
            if let Ok(executable) = std::env::current_exe() {
                let _ = std::process::Command::new(executable).spawn();
            }
            return Err(error.into());
        }
    }
    if result != 0 {
        return Err("Не удалось запустить Qt Quick".into());
    }
    Ok(())
}
