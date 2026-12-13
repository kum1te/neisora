use neisora_core::{
    api::Api,
    appearance::{Appearance, Preferences, Theme},
    local_music::LocalMusic,
    model::{self, Feed, Item, Queue},
    playlists::Change as PlaylistChange,
    session::{self, Session},
};
use serde::Deserialize;
use serde_json::json;
use slint::{Color, Model, ModelRc, SharedString, VecModel};
use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    Arc, Mutex, RwLock,
};
use std::{f32::consts::TAU, io::Write, path::PathBuf};

slint::include_modules!();
#[cfg(target_os = "linux")]
mod login;

#[cfg(target_os = "linux")]
mod media;

fn repeat_mode_from_code(value: usize) -> neisora_player::queue_owner::RepeatMode {
    match value % 3 {
        1 => neisora_player::queue_owner::RepeatMode::All,
        2 => neisora_player::queue_owner::RepeatMode::One,
        _ => neisora_player::queue_owner::RepeatMode::Off,
    }
}

fn repeat_mode_name(value: usize) -> &'static str {
    match value % 3 {
        1 => "all",
        2 => "one",
        _ => "off",
    }
}

fn item_has_browse_endpoint(item: &Item) -> bool {
    matches!(item.kind.as_str(), "artist" | "album" | "playlist" | "card")
        && item
            .endpoint
            .get("browseEndpoint")
            .unwrap_or(&item.endpoint)
            .get("browseId")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|id| !id.is_empty())
}

fn native_track(item: &Item, row_key: String) -> Track {
    let playable_endpoint = item.play.as_ref().unwrap_or(&item.endpoint);
    let local_playable = item.source.as_deref() == Some("local") && item.available != Some(false);
    Track {
        id: SharedString::from(row_key),
        media_id: item.id.clone().into(),
        title: SharedString::from(item.title.clone()),
        artist: SharedString::from(item.subtitle.clone()),
        album: SharedString::from(item.album.clone().unwrap_or_default()),
        duration: SharedString::from(item.duration.clone()),
        set_video_id: SharedString::from(item.set_video_id.clone().unwrap_or_default()),
        playable: local_playable
            || (item.kind == "song" && model::watch_payload(playable_endpoint).is_some()),
        collection: item_has_browse_endpoint(item),
        selected: false,
        marked: false,
        queue_index: -1,
        kind: item.kind.clone().into(),
        section_title: "".into(),
        section_subtitle: "".into(),
        section_index: -1,
        section_card: false,
        section_size: 0,
        section_last: false,
        page_header: false,
        source_badge: false,
        row_number: 0,
        featured: false,
    }
}

fn playlist_search_rows(
    items: impl IntoIterator<Item = Item>,
    request: u64,
) -> Vec<(String, Item)> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| {
            item.kind == "song"
                && item.source.as_deref() != Some("local")
                && item.id.len() == 11
                && item
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
                && seen.insert(item.id.clone())
        })
        .take(30)
        .enumerate()
        .map(|(index, item)| (format!("playlist-add-{request}:{index}"), item))
        .collect()
}

type Catalog = Arc<RwLock<HashMap<String, Item>>>;
type LyricsView = Arc<RwLock<Option<(u64, neisora_core::lyrics::Lyrics)>>>;

fn theme_color(value: &str) -> Color {
    let value = value.strip_prefix('#').unwrap_or(value);
    if value.len() != 6 {
        return Color::from_rgb_u8(12, 13, 16);
    }
    let Ok(red) = u8::from_str_radix(&value[..2], 16) else {
        return Color::from_rgb_u8(12, 13, 16);
    };
    let Ok(green) = u8::from_str_radix(&value[2..4], 16) else {
        return Color::from_rgb_u8(12, 13, 16);
    };
    let Ok(blue) = u8::from_str_radix(&value[4..6], 16) else {
        return Color::from_rgb_u8(12, 13, 16);
    };
    Color::from_rgb_u8(red, green, blue)
}

fn visualizer_level_step(previous: f64, target: f64, elapsed: f64, speed: f64) -> f64 {
    let previous = if previous.is_finite() {
        previous.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let target = if target.is_finite() {
        target.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let elapsed = if elapsed.is_finite() {
        elapsed.clamp(0.0, 0.25)
    } else {
        0.0
    };
    let speed = if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let fraction = 1.0 - (-elapsed * speed * 14.0).exp();
    previous + (target - previous) * fraction
}

fn available_themes(preferences: &Preferences) -> Vec<Theme> {
    let mut themes = neisora_core::appearance::presets();
    themes.extend(preferences.custom.clone());
    themes
}

fn apply_appearance(window: &MainWindow, preferences: &Preferences, wallpaper: Option<&Theme>) {
    window.set_interface_style(preferences.interface_style.clone().into());
    window.set_follow_wallpaper(preferences.follow_wallpaper);
    window.set_wallpaper_status(if preferences.follow_wallpaper {
        if wallpaper.is_some() {
            "Следит за настройками рабочего стола".into()
        } else {
            "Не удалось определить локальные обои".into()
        }
    } else {
        "".into()
    });
    window.set_visualizer_mode(preferences.visualizer.mode.clone().into());
    window.set_visualizer_intensity(preferences.visualizer.intensity as f32);
    window.set_visualizer_speed(preferences.visualizer.speed as f32);
    let themes = available_themes(preferences);
    let selected = if preferences.follow_wallpaper {
        wallpaper.cloned().or_else(|| {
            themes
                .iter()
                .find(|theme| theme.id == preferences.selected)
                .or_else(|| themes.iter().find(|theme| theme.id == "violet"))
                .cloned()
        })
    } else {
        themes
            .iter()
            .find(|theme| theme.id == preferences.selected)
            .or_else(|| themes.iter().find(|theme| theme.id == "violet"))
            .cloned()
    };
    let choices = themes
        .into_iter()
        .map(|theme| ThemeChoice {
            custom: preferences
                .custom
                .iter()
                .any(|custom| custom.id == theme.id),
            id: theme.id.into(),
            name: theme.name.into(),
            accent: theme_color(&theme.accent),
            background: theme_color(&theme.background),
            surface: theme_color(&theme.surface),
            text: theme_color(&theme.text),
        })
        .collect::<Vec<_>>();
    window.set_themes(ModelRc::new(VecModel::from(choices)));
    if let Some(theme) = selected {
        window.set_theme_accent_input(theme.accent.clone().into());
        window.set_theme_background_input(theme.background.clone().into());
        window.set_theme_surface_input(theme.surface.clone().into());
        window.set_theme_text_input(theme.text.clone().into());
        window.set_selected_theme_id(theme.id.clone().into());
        window.set_theme_background(theme_color(&theme.background));
        window.set_theme_surface(theme_color(&theme.surface));
        window.set_theme_accent(theme_color(&theme.accent));
        window.set_theme_text(theme_color(&theme.text));
    }
}

fn apply_shared_appearance(
    window: &MainWindow,
    preferences: &Preferences,
    wallpaper: &Arc<RwLock<Option<Theme>>>,
) {
    let wallpaper = wallpaper
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    apply_appearance(
        window,
        preferences,
        preferences
            .follow_wallpaper
            .then_some(wallpaper.as_ref())
            .flatten(),
    );
}

fn audio_output_label(device: &neisora_player::audio_output::Device) -> String {
    if device.name == "auto" {
        return "По умолчанию системы".into();
    }
    let backend = device.name.split('/').next().unwrap_or("audio");
    let backend = match backend {
        "pipewire" => "PipeWire",
        "pulse" => "PulseAudio",
        "alsa" => "ALSA",
        "jack" => "JACK",
        "coreaudio" => "CoreAudio",
        "wasapi" => "WASAPI",
        "audiounit" => "AudioUnit",
        _ => backend,
    };
    format!("{backend} · {}", device.description)
}

fn apply_audio_outputs(window: &MainWindow, snapshot: &neisora_player::audio_output::Snapshot) {
    let options = snapshot
        .devices
        .iter()
        .map(|device| audio_output_label(device).into())
        .collect::<Vec<slint::SharedString>>();
    let selected_index = snapshot
        .devices
        .iter()
        .position(|device| device.name == snapshot.selected)
        .unwrap_or(0);
    let selected_label = options
        .get(selected_index)
        .cloned()
        .unwrap_or_else(|| "По умолчанию системы".into());
    let devices = snapshot
        .devices
        .iter()
        .map(|device| AudioDevice {
            name: device.name.clone().into(),
            description: device.description.clone().into(),
        })
        .collect::<Vec<_>>();
    let selected_description = snapshot
        .devices
        .iter()
        .find(|device| device.name == snapshot.selected)
        .map(|device| device.description.as_str())
        .unwrap_or(snapshot.selected.as_str());
    let status = if snapshot.fallback {
        format!("Сохранённый выход недоступен. Временно используется: {selected_description}")
    } else if snapshot.silent {
        "Активен тихий аудиовыход; звук не выводится на устройство.".into()
    } else {
        format!("Текущий выход: {selected_description}")
    };
    window.set_audio_devices(ModelRc::new(VecModel::from(devices)));
    window.set_audio_output_options(ModelRc::new(VecModel::from(options)));
    window.set_audio_output_index(selected_index as i32);
    window.set_audio_output_label(selected_label);
    window.set_audio_output_status(status.into());
}

fn apply_sleep_timer(window: &MainWindow, snapshot: &neisora_player::sleep_timer::Snapshot) {
    let status = match snapshot.mode.as_str() {
        "track" => "Музыка остановится после ближайшего естественного окончания трека.".to_owned(),
        "minutes" => match snapshot.deadline_ms {
            Some(deadline) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let minutes = deadline.saturating_sub(now).div_ceil(60_000).max(1);
                format!("Музыка остановится примерно через {minutes} мин.")
            }
            None => "Таймер выключен".to_owned(),
        },
        _ => "Таймер выключен".to_owned(),
    };
    window.set_sleep_timer_mode(snapshot.mode.clone().into());
    window.set_sleep_timer_status(status.into());
}

fn listening_sync_message(
    status: &neisora_player::listening::Status,
    authenticated: bool,
) -> &'static str {
    if !status.enabled {
        return "Отправка прослушиваний отключена.";
    }
    if !authenticated {
        return "Для синхронизации войди в аккаунт.";
    }
    match status.state {
        "sent" => "Данные прослушивания отправлены в YouTube.",
        "failed" => "YouTube пока не принял данные. Проверь подключение и вход в аккаунт.",
        _ => "Ожидаем воспроизведения трека YouTube Music.",
    }
}

fn apply_listening_sync(window: &MainWindow, status: &neisora_player::listening::Status) {
    window.set_listening_sync_enabled(status.enabled);
    window.set_listening_sync_message(
        listening_sync_message(status, window.get_account_session_authenticated()).into(),
    );
}

fn queue_track(item: &Item, key: String, selected: bool) -> Track {
    Track {
        queue_index: queue_row_key(&key)
            .and_then(|(_, index)| i32::try_from(index).ok())
            .unwrap_or(-1),
        id: key.into(),
        media_id: item.id.clone().into(),
        title: item.title.clone().into(),
        artist: item.subtitle.clone().into(),
        album: item.album.clone().unwrap_or_default().into(),
        duration: item.duration.clone().into(),
        set_video_id: item.set_video_id.clone().unwrap_or_default().into(),
        playable: true,
        collection: false,
        selected,
        marked: false,
        kind: "song".into(),
        section_title: "".into(),
        section_subtitle: "".into(),
        section_index: -1,
        section_card: false,
        section_size: 0,
        section_last: false,
        page_header: false,
        source_badge: false,
        row_number: 0,
        featured: false,
    }
}

fn filter_queue_view(window: &MainWindow) {
    let query = window.get_queue_filter().trim().to_lowercase();
    let model = window.get_queue_tracks();
    let rows = (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .filter(|row| {
            query.is_empty()
                || format!("{} {} {}", row.title, row.artist, row.album)
                    .to_lowercase()
                    .contains(&query)
        })
        .collect::<Vec<_>>();
    let scroll = window.get_tracks_scroll_y();
    window.set_queue_visible_tracks(ModelRc::new(VecModel::from(rows)));
    window.set_tracks_scroll_y(scroll);
}

fn refresh_queue_view(
    weak: slint::Weak<MainWindow>,
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
) {
    let snapshot = owner.snapshot();
    let generation = snapshot.queue_generation;
    let queue_dynamic = snapshot.queue.as_ref().is_some_and(|queue| queue.dynamic);
    let queue_shuffled = snapshot.queue.as_ref().is_some_and(|queue| queue.shuffled);
    let queue_title = snapshot.queue.as_ref().map(|queue| queue.title.clone()).unwrap_or_default();
    let queue_has_following = snapshot.queue.as_ref().is_some_and(|queue| {
        snapshot.index + 1 < queue.items.len() || queue.continuation.is_some()
    });
    let has_current_track = snapshot
        .queue
        .as_ref()
        .is_some_and(|queue| queue.items.get(snapshot.index).is_some());
    let tracks: Vec<_> = snapshot
        .queue
        .as_ref()
        .into_iter()
        .flat_map(|queue| queue.items.iter().enumerate())
        .map(|(index, item)| {
            queue_track(
                item,
                format!("{generation}:{index}"),
                index == snapshot.index,
            )
        })
        .collect();
    let _ = slint::invoke_from_event_loop(move || {
        if owner.snapshot().queue_generation != generation {
            return;
        }
        if let Some(window) = weak.upgrade() {
            window.set_sleep_timer_has_track(has_current_track);
            window.set_queue_dynamic(queue_dynamic);
            window.set_queue_title(queue_title.into());
            window.set_queue_current_index(snapshot.index as i32);
            window.set_queue_shuffled(queue_shuffled);
            window.set_queue_has_following(queue_has_following);
            window.set_queue_generation(generation.to_string().into());
            window.set_queue_playback_generation(snapshot.playback_generation.to_string().into());
            window.set_queue_tracks(ModelRc::new(VecModel::from(tracks)));
            filter_queue_view(&window);
            window.set_queue_selection_mode(false);
            window.set_queue_marked_count(0);
            window.invoke_local_artwork_visible_range_requested();
        }
    });
}

fn queue_row_key(raw: &str) -> Option<(u64, usize)> {
    let (generation, index) = raw.split_once(':')?;
    Some((generation.parse().ok()?, index.parse().ok()?))
}

fn synthetic_queue(id: &str) -> Queue {
    let track = Item {
        source: Some("local".into()),
        album: Some("Preview".into()),
        available: Some(true),
        local_revision: None,
        liked: None,
        set_video_id: None,
        is_music_video: false,
        manual: false,
        queue_key: None,
        shuffle_order: None,
        queue_position: None,
        id: id.to_owned(),
        title: "Тестовый тон".into(),
        subtitle: "libmpv · 440 Hz".into(),
        image: String::new(),
        kind: "song".into(),
        endpoint: json!({"localId":id}),
        play: None,
        duration: "0:03".into(),
        selected: true,
    };
    Queue {
        update_section: None,
        title: "Проверка встроенного звука".into(),
        items: vec![track],
        continuation: None,
        context: json!({"localLibrary":true}),
        selected: 0,
        dynamic: false,
        shuffled: false,
        excluded: Vec::new(),
    }
}

fn manual_queue(mut item: Item, queue_key: String) -> Queue {
    item.manual = true;
    item.queue_key = Some(queue_key);
    Queue {
        update_section: None,
        title: "Твоя очередь".into(),
        items: vec![item],
        continuation: None,
        context: json!({"manual":true}),
        selected: 0,
        dynamic: false,
        shuffled: false,
        excluded: Vec::new(),
    }
}

fn local_library_queue(mut items: Vec<Item>, selected: usize, request: u64) -> Queue {
    for (index, item) in items.iter_mut().enumerate() {
        item.manual = true;
        item.queue_key = Some(format!("native-local-{request}-{index}"));
        item.selected = index == selected;
    }
    Queue {
        update_section: None,
        title: "На устройстве".into(),
        items,
        continuation: None,
        context: json!({"localLibrary":true}),
        selected,
        dynamic: false,
        shuffled: false,
        excluded: Vec::new(),
    }
}

#[derive(Clone, PartialEq)]
enum NavigationTarget {
    Page(String),
    Search(String),
    Library(String),
}

impl NavigationTarget {
    fn open(self, window: &MainWindow) {
        match self {
            Self::Page(page) => {
                window.set_active_page(page.clone().into());
                window.invoke_navigate(page.into());
            }
            Self::Search(query) => {
                window.set_search_query(query.clone().into());
                window.invoke_search_requested(query.into());
            }
            Self::Library(category) => window.invoke_library_category_requested(category.into()),
        }
    }
}

struct NavigationHistory {
    entries: Vec<NavigationTarget>,
    cursor: usize,
}

impl NavigationHistory {
    fn new() -> Self {
        Self { entries: vec![NavigationTarget::Page("Главная".into())], cursor: 0 }
    }

    fn record(&mut self, target: NavigationTarget, window: &MainWindow) {
        if self.entries[self.cursor] != target {
            self.entries.truncate(self.cursor + 1);
            self.entries.push(target);
            if self.entries.len() > 100 {
                self.entries.remove(0);
            }
            self.cursor = self.entries.len() - 1;
        }
        self.update_buttons(window);
    }

    fn step(&mut self, direction: isize) -> Option<NavigationTarget> {
        let next = self.cursor.checked_add_signed(direction)?;
        let entry = self.entries.get(next)?.clone();
        self.cursor = next;
        Some(entry)
    }

    fn update_buttons(&self, window: &MainWindow) {
        window.set_can_go_back(self.cursor > 0 || window.get_active_page() == "Подборка");
        window.set_can_go_forward(self.cursor + 1 < self.entries.len());
    }
}

#[derive(Clone, Default)]
struct CatalogFeedState {
    request: u64,
    page: String,
    continuation: Option<serde_json::Value>,
    loaded: usize,
    seen: HashSet<String>,
}

fn show_feed(
    weak: slint::Weak<MainWindow>,
    request: u64,
    latest_request: Arc<AtomicU64>,
    catalog: Catalog,
    state: Arc<RwLock<CatalogFeedState>>,
    append: bool,
    result: Result<Feed, String>,
) {
    if latest_request.load(Ordering::Acquire) != request {
        return;
    }
    let _ = slint::invoke_from_event_loop(move || {
        if latest_request.load(Ordering::Acquire) != request {
            return;
        }
        let Some(window) = weak.upgrade() else {
            return;
        };
        window.set_catalog_loading(false);
        window.set_catalog_error(result.is_err() && !append);
        match result {
            Ok(feed) => {
                let mut state = state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if append
                    && (state.request != request || state.page != window.get_active_page().as_str())
                {
                    return;
                }
                if !append {
                    *state = CatalogFeedState {
                        request,
                        page: window.get_active_page().to_string(),
                        ..Default::default()
                    };
                    catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clear();
                }
                let offset = state.loaded;
                let page = window.get_active_page().to_string();
                let page_header_item = if !append {
                    feed.sections.iter().flat_map(|section| section.items.iter()).next().cloned()
                } else {
                    None
                };
                let feed_title = feed.title.clone();
                let feed_authenticated = feed.authenticated;
                let featured = if !append && matches!(page.as_str(), "Главная" | "Миксы") {
                    let items = feed
                        .sections
                        .iter()
                        .flat_map(|section| section.items.iter());
                    items
                        .clone()
                        .find(|item| {
                            let title = item.title.to_lowercase();
                            title.contains("supermix")
                                || title.contains("супермикс")
                                || title.contains("микс дня")
                        })
                        .or_else(|| {
                            items.clone().find(|item| {
                                matches!(item.kind.as_str(), "playlist" | "album" | "card")
                            })
                        })
                        .or_else(|| items.clone().next())
                        .cloned()
                } else {
                    None
                };
                let limit = 300.min(3000usize.saturating_sub(offset));
                let mut rows = Vec::new();
                for (section_number, section) in feed.sections.into_iter().enumerate() {
                    if rows.len() >= limit {
                        break;
                    }
                    let items = section
                        .items
                        .into_iter()
                        .take(limit - rows.len())
                        .collect::<Vec<_>>();
                    let section_len = items.len();
                    let card_section =
                        !items.is_empty() && !items.iter().all(|item| item.kind == "song");
                    for (section_index, item) in items.into_iter().enumerate() {
                        let index = rows.len();
                        let mut track =
                            native_track(&item, format!("{request}:{}", offset + index));
                        if section_index == 0 {
                            track.section_title = section.title.clone().into();
                            track.section_subtitle = section.subtitle.clone().into();
                        }
                        track.row_number = i32::try_from(section_index + 1).unwrap_or(i32::MAX);
                        track.section_index = i32::try_from(offset.saturating_add(section_number))
                            .unwrap_or(i32::MAX);
                        track.section_card = card_section;
                        if card_section && section_index == 0 {
                            track.section_size = section_len as i32;
                        }
                        track.section_last = section_index + 1 == section_len;
                        rows.push((track.id.to_string(), item, track));
                    }
                }
                let count = rows.len();
                let mut tracks = if append {
                    (0..window.get_tracks().row_count())
                        .filter_map(|index| window.get_tracks().row_data(index))
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                if let Some(item) = page_header_item.filter(|_| count > 0 && !append) {
                    let mut header = native_track(&item, format!("{request}:page-header"));
                    header.page_header = true;
                    header.source_badge = feed_authenticated;
                    header.kind = "page-header".into();
                    header.section_subtitle = if page == "Поиск" { "НАЙДИ СВОЁ ЗВУЧАНИЕ" } else { "МУЗЫКА, КОТОРАЯ РЯДОМ" }.into();
                    header.title = if !feed_title.trim().is_empty() {
                        feed_title.into()
                    } else {
                        match page.as_str() {
                            "Главная" => "Для тебя".into(),
                            "Поиск" if !window.get_search_query().trim().is_empty() => format!("Поиск: {}", window.get_search_query()).into(),
                            "Поиск" => "Результаты поиска".into(),
                            "Обзор" => "Открывай новое".into(),
                            "Миксы" => "Твои миксы".into(),
                            "Мне нравится" => "Мне нравится".into(),
                            _ => page.clone().into(),
                        }
                    };
                    header.section_index = -2;
                    tracks.push(header);
                }
                if let Some(item) = featured {
                    let mut hero = native_track(&item, format!("{request}:featured"));
                    hero.featured = true;
                    hero.source_badge = feed_authenticated;
                    hero.section_title = "ДЛЯ ТЕБЯ".into();
                    tracks.push(hero);
                    catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(format!("{request}:featured"), item);
                }
                tracks.extend(rows.iter().map(|(_, _, track)| track.clone()));
                catalog
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend(rows.into_iter().map(|(key, item, _)| (key, item)));
                state.loaded += count;
                let next = feed.continuation.filter(|token| {
                    count > 0 && state.loaded < 3000 && !state.seen.contains(&token.to_string())
                });
                state.continuation = next;
                window.set_catalog_has_more(state.continuation.is_some());
                if !append {
                    window.set_tracks_scroll_y(0.0);
                    window.set_featured_play_busy(false);
                }
                window.set_tracks(ModelRc::new(VecModel::from(tracks)));
                window.set_feed_status(if state.loaded == 0 {
                    "Подборки не содержат треков".into()
                } else {
                    format!("Показано {}", state.loaded).into()
                });
                drop(state);
                window.invoke_local_artwork_visible_range_requested();
            }
            Err(_) => window.set_feed_status(
                "Не удалось загрузить. Проверь подключение и попробуй ещё раз.".into(),
            ),
        }
    });
}

#[derive(Clone, Default)]
struct LibraryFeedState {
    category: String,
    page: String,
    continuation: Option<serde_json::Value>,
    loaded: usize,
    collection: Option<neisora_core::library::Collection>,
}

struct QueueUndo {
    previous: neisora_player::queue_owner::QueueSnapshot,
    expected_queue_generation: u64,
    expected_playback_generation: u64,
}

struct BrowseSnapshot {
    account: u64,
    page: String,
    rows: Vec<(Track, Option<Item>)>,
    library: LibraryFeedState,
    feed: CatalogFeedState,
    title: String,
    status: String,
    query: String,
    scroll: f32,
}

#[derive(Clone)]
struct LibraryFeedContext {
    api: Api,
    weak: slint::Weak<MainWindow>,
    latest_request: Arc<AtomicU64>,
    catalog: Catalog,
    state: Arc<RwLock<LibraryFeedState>>,
    loading: Arc<AtomicBool>,
    runtime: tokio::runtime::Handle,
}

fn load_library_category(context: LibraryFeedContext, category: String, request: u64) {
    {
        let mut current = context
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        current.category = category.clone();
        current.page = "Медиатека".into();
        current.continuation = None;
        current.loaded = 0;
        current.collection = None;
    }
    let api = context.api.clone();
    let runtime = context.runtime.clone();
    runtime.spawn(async move {
        let result = api.library(category.clone()).await;
        show_library_feed(
            context,
            request,
            category,
            "Медиатека".into(),
            false,
            result,
        );
    });
}

fn show_library_feed(
    context: LibraryFeedContext,
    request: u64,
    category: String,
    page: String,
    append: bool,
    result: Result<Feed, String>,
) {
    let LibraryFeedContext {
        weak,
        latest_request,
        catalog,
        state,
        loading,
        ..
    } = context;
    if latest_request.load(Ordering::Acquire) != request {
        return;
    }
    let _ = slint::invoke_from_event_loop(move || {
        if latest_request.load(Ordering::Acquire) != request {
            return;
        }
        {
            let state = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.category != category || state.page != page {
                return;
            }
        }
        let Some(window) = weak.upgrade() else {
            return;
        };
        if window.get_active_page() != page {
            return;
        }
        match result {
            Ok(feed) => {
                loading.store(false, Ordering::Release);
                let collection = if page == "Подборка" {
                    if append {
                        state
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .collection
                            .clone()
                    } else {
                        feed.collection.clone()
                    }
                } else {
                    None
                };
                state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .collection = collection.clone();
                window.set_collection_editable(
                    collection.as_ref().is_some_and(|value| value.editable),
                );
                window.set_collection_save_available(collection.is_some());
                window.set_collection_saved(
                    collection
                        .as_ref()
                        .is_some_and(|value| value.saved == Some(true)),
                );
                window.set_collection_save_busy(false);
                window.set_collection_save_status("".into());
                if let Some(collection) = collection.as_ref() {
                    window.set_collection_description_input(collection.description.clone().into());
                    window.set_collection_privacy_input(
                        match collection.privacy.as_str() {
                            "UNLISTED" => "Доступ по ссылке",
                            "PUBLIC" => "Публичный",
                            _ => "Приватный",
                        }
                        .into(),
                    );
                }
                let continuation = feed.continuation.clone();
                let (offset, previous_continuation) = {
                    let state = state
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (
                        if append { state.loaded } else { 0 },
                        state.continuation.clone(),
                    )
                };
                let rows = feed
                    .sections
                    .into_iter()
                    .flat_map(|section| section.items)
                    .take(300)
                    .enumerate()
                    .map(|(index, item)| (format!("library-{request}:{}", offset + index), item))
                    .collect::<Vec<_>>();
                let tracks = rows
                    .iter()
                    .enumerate()
                    .map(|(index, (key, item))| {
                        let mut track = native_track(item, key.clone());
                        track.row_number = (offset + index + 1) as i32;
                        track
                    })
                    .collect::<Vec<_>>();
                let count = tracks.len();
                let loaded = offset + count;
                if append {
                    let mut merged = (0..window.get_tracks().row_count())
                        .filter_map(|index| window.get_tracks().row_data(index))
                        .collect::<Vec<_>>();
                    merged.extend(tracks);
                    window.set_tracks(ModelRc::new(VecModel::from(merged)));
                    catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .extend(rows);
                } else {
                    *catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        rows.into_iter().collect();
                    window.set_tracks(ModelRc::new(VecModel::from(tracks)));
                    window.invoke_local_artwork_visible_range_requested();
                }
                window.invoke_local_artwork_visible_range_requested();
                let repeated_continuation = append && continuation == previous_continuation;
                let has_more =
                    continuation.is_some() && count > 0 && !repeated_continuation && loaded < 3000;
                let mut state = state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.loaded = loaded;
                state.continuation = has_more.then_some(continuation).flatten();
                drop(state);
                window.set_library_has_more(has_more);
                window.set_library_loading(false);
                window.set_feed_status(if loaded == 0 {
                    match category.as_str() {
                        "playlists" => "В медиатеке пока нет плейлистов".into(),
                        "albums" => "В медиатеке пока нет альбомов".into(),
                        "songs" => "В медиатеке пока нет треков".into(),
                        _ => "Подборка пуста".into(),
                    }
                } else if category == "playlists" {
                    format!("Плейлисты · показано {loaded}").into()
                } else if category == "albums" {
                    format!("Альбомы · показано {loaded}").into()
                } else {
                    format!("Треки · показано {loaded}").into()
                });
            }
            Err(error) => {
                loading.store(false, Ordering::Release);
                eprintln!("native UI library request failed: {error}");
                window.set_library_loading(false);
                window.set_library_has_more(
                    state
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .continuation
                        .is_some(),
                );
                window.set_feed_status(
                    "Не удалось загрузить медиатеку. Проверь подключение и вход в аккаунт.".into(),
                );
            }
        }
    });
}

#[derive(Clone, Default)]
struct LocalFilters {
    query: String,
    artist: String,
    album: String,
}

type LocalFilterState = Arc<RwLock<LocalFilters>>;

#[derive(Default)]
struct LocalArtworkState {
    filter: String,
    generation: (bool, u64),
    done: HashSet<String>,
    pending: HashSet<String>,
}

type LocalArtworkRequests = Arc<std::sync::Mutex<HashMap<bool, LocalArtworkState>>>;

#[cfg(test)]
const LOCAL_TRACK_ROW_HEIGHT: f32 = 56.0;
const LOCAL_ARTWORK_BUFFER_ROWS: usize = 3;

#[cfg(test)]
fn local_artwork_range(
    scroll_y: f32,
    viewport_height: f32,
    row_count: usize,
) -> std::ops::Range<usize> {
    let requested_first_visible = (scroll_y.max(0.0) / LOCAL_TRACK_ROW_HEIGHT).floor() as usize;
    let visible_rows = (viewport_height.max(0.0) / LOCAL_TRACK_ROW_HEIGHT)
        .ceil()
        .max(1.0) as usize;
    let first_visible = requested_first_visible.min(row_count.saturating_sub(visible_rows));
    let start = first_visible.saturating_sub(LOCAL_ARTWORK_BUFFER_ROWS);
    let end = first_visible
        .saturating_add(visible_rows)
        .saturating_add(LOCAL_ARTWORK_BUFFER_ROWS)
        .min(row_count);
    start.min(row_count)..end
}

fn native_track_artwork_range(
    scroll_y: f32,
    viewport_height: f32,
    tracks: &[Track],
    height_for_row: impl Fn(Track) -> f32,
) -> std::ops::Range<usize> {
    let scroll_start = scroll_y.max(0.0);
    let visible_end = scroll_start + viewport_height.max(0.0);
    let mut document_y = 0.0_f32;
    let mut first = tracks.len();
    let mut last = 0;

    for (index, track) in tracks.iter().enumerate() {
        let height = height_for_row(track.clone());
        let row_end = document_y + height;
        if height > 0.0 && row_end >= scroll_start - 220.0 && document_y <= visible_end + 220.0 {
            first = first.min(index);
            last = last.max(index);
            last = last.max(index + (track.section_size as usize).min(9).saturating_sub(1));
            if let Some(next) = tracks.get(index + 1) {
                if track.row_number > 0 && next.row_number == track.row_number + 1 {
                    last = last.max(index + 1);
                }
            }
        }
        document_y = row_end;
    }

    if first == tracks.len() {
        return 0..0;
    }
    first.saturating_sub(LOCAL_ARTWORK_BUFFER_ROWS)
        ..(last + LOCAL_ARTWORK_BUFFER_ROWS + 1).min(tracks.len())
}

fn request_visible_local_artwork(
    weak: slint::Weak<MainWindow>,
    latest_request: Arc<AtomicU64>,
    catalog: Catalog,
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    local_music: Arc<LocalMusic>,
    remote_artwork: Arc<neisora_core::artwork::Artwork>,
    requests: LocalArtworkRequests,
    runtime: tokio::runtime::Handle,
    is_queue: bool,
) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let page = window.get_active_page().to_string();
    if !is_queue && matches!(page.as_str(), "Настройки" | "Текст") {
        return;
    }
    let queue_overlay = is_queue && window.get_queue_panel_open() && page != "Очередь";
    if is_queue && page != "Очередь" && !queue_overlay {
        return;
    }
    let filter = if is_queue {
        window.get_queue_filter().to_string()
    } else if page == "История" {
        window.get_history_query().to_string()
    } else {
        String::new()
    };
    let snapshot = owner.snapshot();
    let request = if is_queue {
        snapshot.queue_generation
    } else {
        latest_request.load(Ordering::Acquire)
    };
    let catalog = if is_queue {
        Arc::new(RwLock::new(
            snapshot
                .queue
                .as_ref()
                .into_iter()
                .flat_map(|queue| queue.items.iter().enumerate())
                .map(|(index, item)| (format!("{request}:{index}"), item.clone()))
                .collect(),
        ))
    } else {
        catalog
    };
    let rows = if is_queue {
        window.get_queue_visible_tracks()
    } else {
        window.get_tracks()
    };
    let row_count = rows.row_count();
    let row_tracks = (0..row_count)
        .filter_map(|index| rows.row_data(index))
        .collect::<Vec<_>>();
    {
        let mut states = requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = states.entry(is_queue).or_default();
        if state.generation != (is_queue, request) || state.filter != filter {
            state.generation = (is_queue, request);
            state.filter = filter.clone();
            state.done.clear();
            state.pending.clear();
            let empty = ModelRc::new(VecModel::from(Vec::<LocalCover>::new()));
            if is_queue { window.set_queue_covers(empty); }
            else { window.set_local_covers(empty); }
        }
    }
    if row_count == 0 {
        return;
    }
    let scroll_y = if queue_overlay { -window.get_queue_scroll_y() } else { -window.get_tracks_scroll_y() };
    let viewport_height = if queue_overlay { window.get_queue_visible_height() } else { window.get_tracks_visible_height() };
    let visible_range = native_track_artwork_range(scroll_y, viewport_height, &row_tracks, |track| {
        if is_queue { 58.0 } else { window.invoke_track_row_height(track) }
    });
    let shelf_start = window.get_artwork_shelf_start();
    let shelf_offset = window.get_artwork_shelf_offset().max(0) as usize;
    let shelf_range = (!is_queue && shelf_start >= 0 && visible_range.contains(&(shelf_start as usize)))
        .then(|| {
            let start = shelf_start as usize;
            let count = row_tracks[start].section_size as usize;
            start + shelf_offset.min(count)..start + (shelf_offset + 9).min(count)
        })
        .unwrap_or_default();
    let mut evicted = HashSet::new();
    let current_covers = if is_queue { window.get_queue_covers() } else { window.get_local_covers() };
    let mut covers = (0..current_covers.row_count())
        .filter_map(|index| current_covers.row_data(index))
        .collect::<Vec<_>>();
    covers.resize_with(row_count, || LocalCover {
        image: slint::Image::default(),
        has_cover: false,
    });
    covers.truncate(row_count);
    let mut covers_changed = false;
    for index in 0..covers.len().min(row_count) {
        if visible_range.contains(&index) || !covers[index].has_cover {
            continue;
        }
        covers[index] = LocalCover {
            image: slint::Image::default(),
            has_cover: false,
        };
        covers_changed = true;
        if let Some(item) = rows.row_data(index).and_then(|track| {
            catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(track.id.as_str())
                .cloned()
        }) {
            evicted.insert(if item.source.as_deref() == Some("local") {
                format!("{}:{}", item.id, item.local_revision.unwrap_or_default())
            } else {
                item.image
            });
        }
    }
    if covers_changed {
        let saved_scroll_y = if queue_overlay { window.get_queue_scroll_y() } else { window.get_tracks_scroll_y() };
        let model = ModelRc::new(VecModel::from(covers.clone()));
        if is_queue { window.set_queue_covers(model); } else { window.set_local_covers(model); }
        if queue_overlay { window.set_queue_scroll_y(saved_scroll_y); } else { window.set_tracks_scroll_y(saved_scroll_y); }
    }
    let mut jobs = Vec::new();
    {
        let mut states = requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = states.entry(is_queue).or_default();
        if state.generation != (is_queue, request) || state.filter != filter {
            state.generation = (is_queue, request);
            state.filter = filter.clone();
            state.done.clear();
        }
        state.done.retain(|key| !evicted.contains(key));
        for index in shelf_range.clone().chain(visible_range.clone()) {
            let Some(track) = rows.row_data(index) else {
                continue;
            };
            if current_covers
                .row_data(index)
                .is_some_and(|cover| cover.has_cover)
            {
                continue;
            }
            let Some(item) = catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(track.id.as_str())
                .cloned()
                .filter(|item| item.source.as_deref() == Some("local") || !item.image.is_empty())
            else {
                continue;
            };
            let cache_key = if item.source.as_deref() == Some("local") {
                format!("{}:{}", item.id, item.local_revision.unwrap_or_default())
            } else {
                item.image.clone()
            };
            if state.done.contains(&cache_key) || state.pending.contains(&cache_key) {
                continue;
            }
            if state.pending.len() >= 32 {
                break;
            }
            state.pending.insert(cache_key.clone());
            jobs.push((cache_key, item, track.id.to_string()));
        }
    }
    // Publish the resized model before asynchronous image replies arrive.
    let saved_scroll_y = if queue_overlay { window.get_queue_scroll_y() } else { window.get_tracks_scroll_y() };
    let model = ModelRc::new(VecModel::from(covers));
    if is_queue { window.set_queue_covers(model); } else { window.set_local_covers(model); }
    if queue_overlay { window.set_queue_scroll_y(saved_scroll_y); } else { window.set_tracks_scroll_y(saved_scroll_y); }
    for (cache_key, item, row_key) in jobs {
        let filter = filter.clone();
        let weak = weak.clone();
        let latest_request = latest_request.clone();
        let owner = owner.clone();
        let local_music = local_music.clone();
        let remote_artwork = remote_artwork.clone();
        let requests = requests.clone();
        let runtime = runtime.clone();
        runtime.spawn(async move {
            let item_id = item.id;
            let path = if item.source.as_deref() != Some("local") {
                remote_artwork.load(&item.image).await.ok()
            } else {
                local_music
                    .artwork(item_id.clone(), false)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|_| {
                        local_music
                            .cover_url(&item_id)
                            .and_then(|url| url::Url::parse(&url).ok()?.to_file_path().ok())
                    })
            };
            let _ = slint::invoke_from_event_loop(move || {
                let current_request = if is_queue {
                    owner.snapshot().queue_generation
                } else {
                    latest_request.load(Ordering::Acquire)
                };
                {
                    let mut states = requests
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let state = states.entry(is_queue).or_default();
                    if state.generation == (is_queue, request) && state.filter == filter {
                        state.pending.remove(&cache_key);
                    }
                }
                let mut loaded = false;
                if current_request == request {
                    if let (Some(path), Some(window)) = (path, weak.upgrade()) {
                        let active_page = window.get_active_page().to_string();
                        let queue_is_visible = active_page == "Очередь" || window.get_queue_panel_open();
                        let feed_is_visible = active_page != "Очередь"
                            && !matches!(active_page.as_str(), "Настройки" | "Текст");
                        if (is_queue && !queue_is_visible)
                            || (!is_queue && !feed_is_visible)
                            || (is_queue && window.get_queue_filter().as_str() != filter)
                            || (!is_queue && active_page == "История" && window.get_history_query().as_str() != filter)
                        {
                            return;
                        }
                        let rows = if is_queue {
                            window.get_queue_visible_tracks()
                        } else {
                            window.get_tracks()
                        };
                        if let Some(index) = (0..rows.row_count()).find(|&index| {
                            rows.row_data(index)
                                .is_some_and(|track| track.id == row_key)
                        }) {
                            if let Ok(image) = slint::Image::load_from_path(&path) {
                                let current_covers = if is_queue { window.get_queue_covers() } else { window.get_local_covers() };
                                let mut covers = (0..current_covers.row_count())
                                    .filter_map(|index| current_covers.row_data(index))
                                    .collect::<Vec<_>>();
                                if index < covers.len() {
                                    covers[index] = LocalCover {
                                        image,
                                        has_cover: true,
                                    };
                                    let saved_scroll_y = if queue_overlay { window.get_queue_scroll_y() } else { window.get_tracks_scroll_y() };
                                    let model = ModelRc::new(VecModel::from(covers));
                                    if is_queue { window.set_queue_covers(model); } else { window.set_local_covers(model); }
                                    if queue_overlay { window.set_queue_scroll_y(saved_scroll_y); } else { window.set_tracks_scroll_y(saved_scroll_y); }
                                    loaded = true;
                                }
                            }
                        }
                    }
                    if !loaded {
                        let mut states = requests
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let state = states.entry(is_queue).or_default();
                        if state.generation == (is_queue, request) && state.filter == filter {
                            state.done.insert(cache_key);
                        }
                    }
                }
                if let Some(window) = weak.upgrade() {
                    window.invoke_local_artwork_visible_range_requested();
                }
            });
        });
    }
}

struct LocalPageRequest {
    weak: slint::Weak<MainWindow>,
    request: u64,
    latest_request: Arc<AtomicU64>,
    catalog: Catalog,
    local_music: Arc<LocalMusic>,
    filters: LocalFilterState,
    offset: usize,
    append: bool,
    loaded: Arc<AtomicUsize>,
    loading: Arc<AtomicBool>,
    runtime: tokio::runtime::Handle,
}

fn show_local_page(page_request: LocalPageRequest) {
    let LocalPageRequest {
        weak,
        request,
        latest_request,
        catalog,
        local_music,
        filters,
        offset,
        append,
        loaded,
        loading,
        runtime,
    } = page_request;
    if latest_request.load(Ordering::Acquire) != request {
        return;
    }
    let filters = filters
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    runtime.spawn_blocking(move || {
        let page = local_music.page(filters.query, filters.artist, filters.album, offset);
        let scanning = page.status.scanning;
        let warning = page.status.warning;
        let total = page.total;
        let folders = page
            .status
            .folders
            .into_iter()
            .map(|folder| LibraryFolder {
                id: folder.id.into(),
                path: folder.path.to_string_lossy().into_owned().into(),
                available: folder.available,
            })
            .collect::<Vec<_>>();
        let has_folders = !folders.is_empty();
        let artists = std::iter::once("Все исполнители".to_owned())
            .chain(page.artists)
            .map(SharedString::from)
            .collect::<Vec<_>>();
        let albums = std::iter::once("Все альбомы".to_owned())
            .chain(page.albums)
            .map(SharedString::from)
            .collect::<Vec<_>>();
        let page_items: Vec<_> = page
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| (format!("local-{request}:{}", offset + index), item))
            .collect();
        let page_tracks: Vec<_> = page_items
            .iter()
            .enumerate()
            .map(|(index, (key, item))| {
                let mut track = native_track(item, key.clone());
                track.row_number = (offset + index + 1) as i32;
                track
            })
            .collect();
        let page_count = page_tracks.len();
        let status = if scanning {
            format!("Сканируем папки… · {total} треков")
        } else if !warning.is_empty() {
            warning
        } else if !has_folders {
            "Добавь путь к папке с музыкой выше".into()
        } else {
            format!("{total} треков на устройстве")
        };
        let _ = slint::invoke_from_event_loop(move || {
            if latest_request.load(Ordering::Acquire) != request {
                return;
            }
            let Some(window) = weak.upgrade() else {
                return;
            };
            if window.get_active_page() != "Медиатека" {
                return;
            }
            let mut visible_tracks = if append {
                (0..window.get_tracks().row_count())
                    .filter_map(|index| window.get_tracks().row_data(index))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            visible_tracks.extend(page_tracks);
            let mut visible_covers = if append {
                (0..window.get_local_covers().row_count())
                    .filter_map(|index| window.get_local_covers().row_data(index))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            visible_covers.extend((0..page_count).map(|_| LocalCover {
                image: slint::Image::default(),
                has_cover: false,
            }));
            let mut catalog = catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if append {
                catalog.extend(page_items);
            } else {
                *catalog = page_items.into_iter().collect();
            }
            drop(catalog);
            loaded.store(offset + page_count, Ordering::Release);
            loading.store(false, Ordering::Release);
            window.set_library_loading(false);
            window.set_library_has_more(offset + page_count < total);
            window.set_library_folders(ModelRc::new(VecModel::from(folders)));
            window.set_library_artists(ModelRc::new(VecModel::from(artists)));
            window.set_library_albums(ModelRc::new(VecModel::from(albums)));
            if !append {
                window.set_tracks_scroll_y(0.0);
            }
            window.set_local_covers(ModelRc::new(VecModel::from(visible_covers)));
            window.set_tracks(ModelRc::new(VecModel::from(visible_tracks)));
            window.set_feed_status(status.into());
            window.invoke_local_artwork_visible_range_requested();
        });
    });
}

fn refresh_collection_feed(
    context: LibraryFeedContext,
    window: &MainWindow,
    collection: neisora_core::library::Collection,
    status: &str,
) -> bool {
    let category = {
        let mut state = context
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.page != "Подборка"
            || !state.collection.as_ref().is_some_and(|current| {
                current.editable && current.playlist_id == collection.playlist_id
            })
        {
            return false;
        }
        state.continuation = None;
        state.loaded = 0;
        state.category.clone()
    };
    let request = context.latest_request.fetch_add(1, Ordering::AcqRel) + 1;
    *context
        .catalog
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
    window.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
    window.set_library_has_more(false);
    window.set_library_loading(true);
    window.set_feed_status(status.into());
    context.loading.store(true, Ordering::Release);
    window.set_playlist_add_open(false);
    window.set_playlist_add_busy(false);
    window.set_playlist_add_results(ModelRc::new(VecModel::from(Vec::<Track>::new())));
    let api = context.api.clone();
    let runtime = context.runtime.clone();
    runtime.spawn(async move {
        let result = api.browse(json!({"browseId":collection.browse_id})).await;
        show_library_feed(context, request, category, "Подборка".into(), false, result);
    });
    true
}

struct HistoryPageRequest {
    weak: slint::Weak<MainWindow>,
    request: u64,
    latest_request: Arc<AtomicU64>,
    latest_render: Arc<AtomicU64>,
    render: u64,
    catalog: Catalog,
    history: Arc<neisora_core::history::History>,
    runtime: tokio::runtime::Handle,
}

fn show_history_page(page_request: HistoryPageRequest) {
    let HistoryPageRequest {
        weak,
        request,
        latest_request,
        latest_render,
        render,
        catalog,
        history,
        runtime,
    } = page_request;
    runtime.spawn(async move {
        let entries = history.list().await;
        let rows = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| (format!("history-{request}:{index}"), entry.item))
            .collect::<Vec<_>>();
        let tracks = rows
            .iter()
            .enumerate()
            .map(|(index, (key, item))| {
                let mut track = native_track(item, key.clone());
                track.row_number = (index + 1) as i32;
                track
            })
            .collect::<Vec<_>>();
        let has_entries = !tracks.is_empty();
        let count = tracks.len();
        let _ = slint::invoke_from_event_loop(move || {
            if latest_request.load(Ordering::Acquire) != request
                || latest_render.load(Ordering::Acquire) != render
            {
                return;
            }
            let Some(window) = weak.upgrade() else {
                return;
            };
            if window.get_active_page() != "История" {
                return;
            }
            *catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = rows.into_iter().collect();
            window.set_history_has_entries(has_entries);
            window.set_history_confirm_clear(false);
            window.set_history_tracks(ModelRc::new(VecModel::from(tracks)));
            window.invoke_filter_history_requested(window.get_history_query());
            window.set_feed_status(if count == 0 {
                "Здесь появятся треки после пяти секунд воспроизведения.".into()
            } else {
                format!("Последние {count} прослушиваний на этом устройстве.").into()
            });
        });
    });
}

fn apply_lyrics(window: &MainWindow, lyrics: &neisora_core::lyrics::Lyrics, position: f64) {
    let lines = lyrics
        .lines
        .iter()
        .map(|line| LyricLine {
            time: line.time as f32,
            text: line.text.clone().into(),
        })
        .collect::<Vec<_>>();
    let index = lines.partition_point(|line| line.time as f64 <= position);
    let current = i32::try_from(index).unwrap_or(i32::MAX).saturating_sub(1);
    window.set_lyric_lines(ModelRc::new(VecModel::from(lines)));
    window.set_lyric_current_index(current);
    window.set_lyric_plain(lyrics.plain.clone().into());
    window.set_lyric_source(lyrics.source.clone().into());
    window.set_lyric_synced(lyrics.synced && !lyrics.lines.is_empty());
    window.set_lyric_loading(false);
    window.set_lyric_status(
        if lyrics.lines.is_empty() && lyrics.plain.trim().is_empty() {
            "Для этого трека текст не найден".into()
        } else {
            "".into()
        },
    );
}

fn lyric_index(lyrics: &neisora_core::lyrics::Lyrics, position: f64) -> i32 {
    let index = lyrics.lines.partition_point(|line| line.time <= position);
    i32::try_from(index).unwrap_or(i32::MAX).saturating_sub(1)
}

fn duration_seconds(value: &str) -> f64 {
    value
        .split(':')
        .try_fold(0.0, |total, part| {
            part.parse::<u32>()
                .ok()
                .map(|number| total * 60.0 + f64::from(number))
        })
        .filter(|seconds| seconds.is_finite() && (0.0..=604_800.0).contains(seconds))
        .unwrap_or_default()
}

#[derive(Clone)]
struct LyricsRequest {
    weak: slint::Weak<MainWindow>,
    latest: Arc<AtomicU64>,
    requested_generation: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    player: Arc<neisora_player::Player>,
    api: Api,
    local_music: Arc<LocalMusic>,
    recordings: Arc<neisora_core::catalog::Cache>,
    lyrics: Arc<neisora_core::lyrics::LyricsCache>,
    choices: Arc<neisora_core::lyric_choices::Store>,
    view: LyricsView,
    runtime: tokio::runtime::Handle,
}

#[derive(Clone)]
struct LyricsVersionActions {
    weak: slint::Weak<MainWindow>,
    search_request: Arc<AtomicU64>,
    preview_request: Arc<AtomicU64>,
    selection_request: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    player: Arc<neisora_player::Player>,
    api: Api,
    lyrics: Arc<neisora_core::lyrics::LyricsCache>,
    choices: Arc<neisora_core::lyric_choices::Store>,
    view: LyricsView,
    latest_lyrics_request: Arc<AtomicU64>,
    requested_generation: Arc<AtomicU64>,
    local_music: Arc<LocalMusic>,
    recordings: Arc<neisora_core::catalog::Cache>,
    runtime: tokio::runtime::Handle,
}

impl LyricsVersionActions {
    fn current_track(&self) -> Option<(u64, Item)> {
        let snapshot = self.owner.snapshot();
        let generation = snapshot
            .player_generation
            .filter(|generation| *generation == self.player.generation())?;
        let item = snapshot.queue?.items.get(snapshot.index)?.clone();
        Some((generation, item))
    }

    fn still_current(&self, generation: u64, track_id: &str) -> bool {
        let snapshot = self.owner.snapshot();
        self.active.load(Ordering::Acquire)
            && self.player.generation() == generation
            && snapshot.player_generation == Some(generation)
            && snapshot
                .queue
                .as_ref()
                .and_then(|queue| queue.items.get(snapshot.index))
                .is_some_and(|item| item.id == track_id)
    }

    fn search(&self, query: String) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let request = self.search_request.fetch_add(1, Ordering::AcqRel) + 1;
        let Some((generation, item)) = self.current_track() else {
            self.set_version_status("Сначала включи трек, чтобы искать версии.", false);
            return;
        };
        if item.source.as_deref() == Some("local")
            || !neisora_core::lyric_choices::valid_id(&item.id)
        {
            self.set_version_status(
                "Для локальных файлов выбор сетевых версий недоступен.",
                false,
            );
            return;
        }
        let weak = self.weak.clone();
        let latest = self.search_request.clone();
        let active = self.active.clone();
        let player = self.player.clone();
        let owner = self.owner.clone();
        let track_id = item.id.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if latest.load(Ordering::Acquire) != request
                || !active.load(Ordering::Acquire)
                || player.generation() != generation
            {
                return;
            }
            let snapshot = owner.snapshot();
            if snapshot.player_generation != Some(generation)
                || snapshot
                    .queue
                    .as_ref()
                    .and_then(|queue| queue.items.get(snapshot.index))
                    .is_none_or(|item| item.id != track_id)
            {
                return;
            }
            if let Some(window) = weak.upgrade() {
                if window.get_lyrics_view_open() {
                    window.set_lyric_version_loading(true);
                    window.set_lyric_version_status("Ищем версии текста…".into());
                    window.set_lyric_versions(ModelRc::new(VecModel::from(
                        Vec::<LyricVersion>::new(),
                    )));
                    window.set_lyric_version_preview_id("".into());
                    window.set_lyric_version_preview("".into());
                }
            }
        });
        let this = self.clone();
        self.runtime.spawn(async move {
            let result = this
                .lyrics
                .versions(&this.api, item.title.clone(), item.subtitle.clone(), query)
                .await;
            let selected = this
                .choices
                .get(&item.id)
                .await
                .ok()
                .flatten()
                .map(|selection| selection.record.id);
            if this.search_request.load(Ordering::Acquire) != request
                || !this.still_current(generation, &item.id)
            {
                return;
            }
            let versions = result.map(|records| {
                records
                    .into_iter()
                    .map(|record| LyricVersion {
                        id: record.id.to_string().into(),
                        title: record.title.into(),
                        artist: record.artist.into(),
                        album: record.album.into(),
                        duration: format!(
                            "{}:{:02}",
                            record.duration.max(0.0).floor() as u64 / 60,
                            record.duration.max(0.0).floor() as u64 % 60
                        )
                        .into(),
                        sync: if record.word_timed {
                            "по словам".into()
                        } else if record.synced {
                            "по строкам".into()
                        } else {
                            "без синхронизации".into()
                        },
                    })
                    .collect::<Vec<_>>()
            });
            let weak = this.weak.clone();
            let latest = this.search_request.clone();
            let active = this.active.clone();
            let player = this.player.clone();
            let owner = this.owner.clone();
            let track_id = item.id.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if latest.load(Ordering::Acquire) != request
                    || !active.load(Ordering::Acquire)
                    || player.generation() != generation
                {
                    return;
                }
                let snapshot = owner.snapshot();
                if snapshot.player_generation != Some(generation)
                    || snapshot
                        .queue
                        .as_ref()
                        .and_then(|queue| queue.items.get(snapshot.index))
                        .is_none_or(|item| item.id != track_id)
                {
                    return;
                }
                let Some(window) = weak.upgrade() else {
                    return;
                };
                window.set_lyric_version_loading(false);
                match versions {
                    Ok(versions) => {
                        let count = versions.len();
                        window.set_lyric_versions(ModelRc::new(VecModel::from(versions)));
                        window.set_lyric_version_selected_id(
                            selected
                                .map_or_else(String::new, |id| id.to_string())
                                .into(),
                        );
                        window.set_lyric_version_status(if count == 0 {
                            "Версии не найдены. Попробуй другое название или исполнителя.".into()
                        } else {
                            format!("Найдено версий: {count}").into()
                        });
                    }
                    Err(_) => window.set_lyric_version_status(
                        "Не удалось найти версии. Проверь подключение и попробуй ещё раз.".into(),
                    ),
                }
            });
        });
    }

    fn preview(&self, raw_id: String) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let request = self.preview_request.fetch_add(1, Ordering::AcqRel) + 1;
        let Some((generation, item)) = self.current_track() else {
            self.set_version_status("Сначала включи трек, чтобы открыть предпросмотр.", false);
            return;
        };
        let Ok(record_id) = raw_id.parse::<u64>() else {
            self.set_version_status("Некорректный номер версии текста.", false);
            return;
        };
        let weak = self.weak.clone();
        let latest = self.preview_request.clone();
        let active = self.active.clone();
        let player = self.player.clone();
        let owner = self.owner.clone();
        let track_id = item.id.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if latest.load(Ordering::Acquire) != request
                || !active.load(Ordering::Acquire)
                || player.generation() != generation
            {
                return;
            }
            let snapshot = owner.snapshot();
            if snapshot.player_generation != Some(generation)
                || snapshot
                    .queue
                    .as_ref()
                    .and_then(|queue| queue.items.get(snapshot.index))
                    .is_none_or(|item| item.id != track_id)
            {
                return;
            }
            if let Some(window) = weak.upgrade() {
                if window.get_lyrics_view_open() {
                    window.set_lyric_version_busy(true);
                    window.set_lyric_version_status("Загружаем предпросмотр…".into());
                    window.set_lyric_version_preview_id("".into());
                }
            }
        });
        let this = self.clone();
        self.runtime.spawn(async move {
            let result = this.lyrics.version(&this.api, record_id).await;
            if this.preview_request.load(Ordering::Acquire) != request
                || !this.still_current(generation, &item.id)
            {
                return;
            }
            let weak = this.weak.clone();
            let latest = this.preview_request.clone();
            let active = this.active.clone();
            let player = this.player.clone();
            let owner = this.owner.clone();
            let track_id = item.id.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if latest.load(Ordering::Acquire) != request
                    || !active.load(Ordering::Acquire)
                    || player.generation() != generation
                {
                    return;
                }
                let snapshot = owner.snapshot();
                if snapshot.player_generation != Some(generation)
                    || snapshot
                        .queue
                        .as_ref()
                        .and_then(|queue| queue.items.get(snapshot.index))
                        .is_none_or(|item| item.id != track_id)
                {
                    return;
                }
                let Some(window) = weak.upgrade() else {
                    return;
                };
                window.set_lyric_version_busy(false);
                match result {
                    Ok(selection) => {
                        let preview = selection
                            .lyrics
                            .as_ref()
                            .map(|lyrics| {
                                if lyrics.plain.trim().is_empty() {
                                    lyrics
                                        .lines
                                        .iter()
                                        .map(|line| line.text.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                } else {
                                    lyrics.plain.clone()
                                }
                            })
                            .unwrap_or_default()
                            .chars()
                            .take(4000)
                            .collect::<String>();
                        window.set_lyric_version_preview_id(record_id.to_string().into());
                        window.set_lyric_version_preview(preview.into());
                        window.set_lyric_version_status(if selection.record.word_timed {
                            "Предпросмотр с таймкодами слов".into()
                        } else if selection.record.synced {
                            "Предпросмотр с таймкодами строк".into()
                        } else {
                            "Текст без таймкодов".into()
                        });
                    }
                    Err(_) => window.set_lyric_version_status(
                        "Не удалось загрузить предпросмотр этой версии.".into(),
                    ),
                }
            });
        });
    }

    fn select(&self, raw_id: String) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let request = self.selection_request.fetch_add(1, Ordering::AcqRel) + 1;
        let Some((generation, item)) = self.current_track() else {
            self.set_version_status("Сначала включи трек, чтобы сохранить версию.", false);
            return;
        };
        if !neisora_core::lyric_choices::valid_id(&item.id) {
            self.set_version_status("Выбор версии доступен только для сетевого трека.", false);
            return;
        }
        let record_id = if raw_id.is_empty() {
            None
        } else {
            match raw_id.parse::<u64>() {
                Ok(id) if (1..=9_007_199_254_740_991).contains(&id) => Some(id),
                _ => {
                    self.set_version_status("Некорректный номер версии текста.", false);
                    return;
                }
            }
        };
        let weak = self.weak.clone();
        let latest = self.selection_request.clone();
        let active = self.active.clone();
        let player = self.player.clone();
        let owner = self.owner.clone();
        let track_id = item.id.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if latest.load(Ordering::Acquire) != request
                || !active.load(Ordering::Acquire)
                || player.generation() != generation
            {
                return;
            }
            let snapshot = owner.snapshot();
            if snapshot.player_generation != Some(generation)
                || snapshot
                    .queue
                    .as_ref()
                    .and_then(|queue| queue.items.get(snapshot.index))
                    .is_none_or(|item| item.id != track_id)
            {
                return;
            }
            if let Some(window) = weak.upgrade() {
                if window.get_lyrics_view_open() {
                    window.set_lyric_version_busy(true);
                    window.set_lyric_version_status("Сохраняем выбор…".into());
                }
            }
        });
        let this = self.clone();
        self.runtime.spawn(async move {
            let selection = if let Some(record_id) = record_id {
                match this.lyrics.version(&this.api, record_id).await {
                    Ok(selection) => Some(selection),
                    Err(_) => {
                        this.finish_selection_error(request, generation, &item.id);
                        return;
                    }
                }
            } else {
                None
            };
            if this.selection_request.load(Ordering::Acquire) != request
                || !this.still_current(generation, &item.id)
            {
                return;
            }
            if this
                .choices
                .set(item.id.clone(), selection.clone())
                .await
                .is_err()
            {
                this.finish_selection_error(request, generation, &item.id);
                return;
            }
            if selection.is_none() {
                this.lyrics.invalidate(&item.id).await;
            }
            if !this.still_current(generation, &item.id)
                || this.selection_request.load(Ordering::Acquire) != request
            {
                return;
            }
            this.requested_generation.store(u64::MAX, Ordering::Release);
            this.latest_lyrics_request.fetch_add(1, Ordering::AcqRel);
            request_current_lyrics(
                LyricsRequest {
                    weak: this.weak.clone(),
                    latest: this.latest_lyrics_request.clone(),
                    requested_generation: this.requested_generation.clone(),
                    active: this.active.clone(),
                    owner: this.owner.clone(),
                    player: this.player.clone(),
                    api: this.api.clone(),
                    local_music: this.local_music.clone(),
                    recordings: this.recordings.clone(),
                    lyrics: this.lyrics.clone(),
                    choices: this.choices.clone(),
                    view: this.view.clone(),
                    runtime: this.runtime.clone(),
                },
                true,
            );
            let weak = this.weak.clone();
            let latest = this.selection_request.clone();
            let active = this.active.clone();
            let player = this.player.clone();
            let owner = this.owner.clone();
            let track_id = item.id.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if latest.load(Ordering::Acquire) != request
                    || !active.load(Ordering::Acquire)
                    || player.generation() != generation
                {
                    return;
                }
                let snapshot = owner.snapshot();
                if snapshot.player_generation != Some(generation)
                    || snapshot
                        .queue
                        .as_ref()
                        .and_then(|queue| queue.items.get(snapshot.index))
                        .is_none_or(|item| item.id != track_id)
                {
                    return;
                }
                let Some(window) = weak.upgrade() else {
                    return;
                };
                window.set_lyric_version_selected_id(
                    record_id
                        .map_or_else(String::new, |id| id.to_string())
                        .into(),
                );
                window.set_lyric_version_busy(false);
                window.set_lyric_version_status("Выбор сохранён для этого трека.".into());
                window.set_lyric_versions_open(false);
            });
        });
    }

    fn finish_selection_error(&self, request: u64, generation: u64, track_id: &str) {
        let weak = self.weak.clone();
        let latest = self.selection_request.clone();
        let active = self.active.clone();
        let player = self.player.clone();
        let owner = self.owner.clone();
        let track_id = track_id.to_owned();
        let _ = slint::invoke_from_event_loop(move || {
            if latest.load(Ordering::Acquire) != request
                || !active.load(Ordering::Acquire)
                || player.generation() != generation
            {
                return;
            }
            let snapshot = owner.snapshot();
            if snapshot.player_generation != Some(generation)
                || snapshot
                    .queue
                    .as_ref()
                    .and_then(|queue| queue.items.get(snapshot.index))
                    .is_none_or(|item| item.id != track_id)
            {
                return;
            }
            if let Some(window) = weak.upgrade() {
                window.set_lyric_version_busy(false);
                window.set_lyric_version_status("Не удалось сохранить выбор версии.".into());
            }
        });
    }

    fn set_version_status(&self, status: &'static str, busy: bool) {
        let weak = self.weak.clone();
        let active = self.active.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if active.load(Ordering::Acquire) {
                if let Some(window) = weak.upgrade() {
                    window.set_lyric_version_busy(busy);
                    window.set_lyric_version_status(status.into());
                }
            }
        });
    }
}

fn request_current_lyrics(request: LyricsRequest, force: bool) {
    if !request.active.load(Ordering::Acquire) {
        return;
    }
    let snapshot = request.owner.snapshot();
    let player_generation = request.player.generation();
    let Some(generation) = snapshot
        .player_generation
        .filter(|generation| *generation == player_generation)
    else {
        let latest = request.latest.fetch_add(1, Ordering::AcqRel) + 1;
        request
            .requested_generation
            .store(u64::MAX, Ordering::Release);
        let weak = request.weak;
        let latest_request = request.latest.clone();
        let active = request.active.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if latest_request.load(Ordering::Acquire) == latest && active.load(Ordering::Acquire) {
                if let Some(window) = weak.upgrade() {
                    if window.get_lyrics_view_open() {
                        window
                            .set_lyric_lines(ModelRc::new(VecModel::from(Vec::<LyricLine>::new())));
                        window.set_lyric_plain("".into());
                        window.set_lyric_source("".into());
                        window.set_lyric_synced(false);
                        window.set_lyric_loading(false);
                        window.set_lyric_status(
                            "Сначала включи трек, чтобы загрузить его текст.".into(),
                        );
                        window.set_lyric_version_available(false);
                        window.set_lyric_versions_open(false);
                        window.set_lyric_versions(ModelRc::new(VecModel::from(
                            Vec::<LyricVersion>::new(),
                        )));
                        window.set_lyric_version_selected_id("".into());
                    }
                }
            }
        });
        return;
    };
    if !force && request.requested_generation.load(Ordering::Acquire) == generation {
        return;
    }
    request
        .requested_generation
        .store(generation, Ordering::Release);
    let request_id = request.latest.fetch_add(1, Ordering::AcqRel) + 1;
    let Some(item) = snapshot
        .queue
        .as_ref()
        .and_then(|queue| queue.items.get(snapshot.index))
        .cloned()
    else {
        return;
    };
    let versions_available =
        item.source.as_deref() != Some("local") && neisora_core::lyric_choices::valid_id(&item.id);
    *request
        .view
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    let weak = request.weak.clone();
    let latest_request = request.latest.clone();
    let active = request.active.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if latest_request.load(Ordering::Acquire) == request_id && active.load(Ordering::Acquire) {
            if let Some(window) = weak.upgrade() {
                if window.get_lyrics_view_open() {
                    window.set_lyric_lines(ModelRc::new(VecModel::from(Vec::<LyricLine>::new())));
                    window.set_lyric_plain("".into());
                    window.set_lyric_source("".into());
                    window.set_lyric_synced(false);
                    window.set_lyric_loading(true);
                    window.set_lyric_status("Загружаем текст…".into());
                    window.set_lyric_version_available(versions_available);
                    window.set_lyric_version_busy(false);
                    window.set_lyric_versions_open(false);
                    window.set_lyric_versions(ModelRc::new(VecModel::from(
                        Vec::<LyricVersion>::new(),
                    )));
                    window.set_lyric_version_selected_id("".into());
                    window.set_lyric_version_preview_id("".into());
                    window.set_lyric_version_preview("".into());
                    window.set_lyric_version_status("".into());
                }
            }
        }
    });

    request.runtime.spawn(async move {
        let result: Result<neisora_core::lyrics::Lyrics, String> = async {
            if item.source.as_deref() == Some("local") {
                let local_music = request.local_music.clone();
                let id = item.id.clone();
                Ok(tokio::task::spawn_blocking(move || local_music.lyrics(&id))
                    .await
                    .map_err(|_| "Не удалось прочитать локальный текст".to_owned())??)
            } else {
                let player_state = request.player.snapshot().await;
                let duration = if player_state.duration > 0.0 {
                    player_state.duration
                } else {
                    duration_seconds(&item.duration)
                };
                let recording = request
                    .recordings
                    .get(
                        &request.api,
                        &item.title,
                        &item.subtitle,
                        duration,
                        item.is_music_video,
                    )
                    .await;
                if let Some(selection) = request.choices.get(&item.id).await? {
                    if let Some(lyrics) = selection.lyrics {
                        Ok(lyrics)
                    } else {
                        let loaded = request
                            .lyrics
                            .version(&request.api, selection.record.id)
                            .await?;
                        let _ = request
                            .choices
                            .cache_if_current(&item.id, loaded.clone())
                            .await;
                        loaded
                            .lyrics
                            .ok_or_else(|| "Не удалось загрузить выбранный текст".to_owned())
                    }
                } else {
                    request
                        .lyrics
                        .get_with_recording(
                            &request.api,
                            item.id.clone(),
                            item.title.clone(),
                            item.subtitle.clone(),
                            duration,
                            recording,
                        )
                        .await
                }
            }
        }
        .await;
        let Ok(lyrics) = result else {
            if request.latest.load(Ordering::Acquire) == request_id
                && request.active.load(Ordering::Acquire)
                && request.player.generation() == generation
            {
                let weak = request.weak.clone();
                let latest_request = request.latest.clone();
                let active = request.active.clone();
                let player = request.player.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if latest_request.load(Ordering::Acquire) == request_id
                        && active.load(Ordering::Acquire)
                        && player.generation() == generation
                    {
                        if let Some(window) = weak.upgrade() {
                            if window.get_lyrics_view_open() {
                                window.set_lyric_loading(false);
                                window.set_lyric_status(
                                    "Не удалось загрузить текст. Попробуй обновить.".into(),
                                );
                            }
                        }
                    }
                });
            }
            return;
        };
        if request.latest.load(Ordering::Acquire) != request_id
            || !request.active.load(Ordering::Acquire)
            || request.player.generation() != generation
        {
            return;
        }
        *request
            .view
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((generation, lyrics.clone()));
        let position = request.player.snapshot().await.position;
        let offset = request.choices.offset(&item.id).await.unwrap_or(0.0);
        let selected_version = request
            .choices
            .get(&item.id)
            .await
            .ok()
            .flatten()
            .map(|selection| selection.record.id.to_string())
            .unwrap_or_default();
        let weak = request.weak;
        let latest_request = request.latest;
        let active = request.active;
        let player = request.player;
        let _ = slint::invoke_from_event_loop(move || {
            if latest_request.load(Ordering::Acquire) == request_id
                && active.load(Ordering::Acquire)
                && player.generation() == generation
            {
                if let Some(window) = weak.upgrade() {
                    if window.get_lyrics_view_open() {
                        window.set_lyric_offset(offset as f32);
                        window.set_lyric_version_selected_id(selected_version.into());
                        apply_lyrics(&window, &lyrics, position - offset);
                    }
                }
            }
        });
    });
}

#[derive(Default)]
struct HistoryProgress {
    generation: Option<u64>,
    heard: std::time::Duration,
    last_tick: Option<std::time::Instant>,
    recorded: bool,
}

impl HistoryProgress {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn observe_at(
        &mut self,
        generation: u64,
        state: &neisora_player::player::PlayerState,
        item: &Item,
        now: std::time::Instant,
    ) -> Option<(Item, String)> {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.heard = std::time::Duration::ZERO;
            self.last_tick = None;
            self.recorded = false;
        }
        if !state.active || state.paused || state.buffering {
            self.last_tick = None;
            return None;
        }
        if let Some(previous) = self.last_tick.replace(now) {
            self.heard += now
                .duration_since(previous)
                .min(std::time::Duration::from_secs(1));
        }
        if self.heard < std::time::Duration::from_secs(5) || self.recorded {
            return None;
        }
        self.recorded = true;
        Some((
            item.clone(),
            format!("native:{}:{generation}", std::process::id()),
        ))
    }
}

#[cfg(test)]
mod history_progress_tests {
    use super::*;

    fn item() -> Item {
        serde_json::from_value(json!({
            "id":"abcdefghijk",
            "title":"Синтетический трек",
            "subtitle":"Тестовый исполнитель",
            "image":"",
            "kind":"song",
            "duration":"1:00",
            "endpoint":{"watchEndpoint":{"videoId":"abcdefghijk"}},
            "play":null,
            "selected":false
        }))
        .unwrap()
    }

    fn state(active: bool, paused: bool, buffering: bool) -> neisora_player::player::PlayerState {
        neisora_player::player::PlayerState {
            active,
            paused,
            buffering,
            ..Default::default()
        }
    }

    #[test]
    fn records_once_after_five_seconds_of_unpaused_unbuffered_playback() {
        let start = std::time::Instant::now();
        let mut progress = HistoryProgress::default();
        let state = state(true, false, false);
        let track = item();
        assert!(progress.observe_at(1, &state, &track, start).is_none());
        for second in 1..5 {
            assert!(progress
                .observe_at(
                    1,
                    &state,
                    &track,
                    start + std::time::Duration::from_secs(second)
                )
                .is_none());
        }
        let (recorded, playback) = progress
            .observe_at(1, &state, &track, start + std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(recorded.id, track.id);
        assert!(playback.ends_with(":1"));
        assert!(progress
            .observe_at(1, &state, &track, start + std::time::Duration::from_secs(6))
            .is_none());
    }

    #[test]
    fn pause_buffering_and_generation_changes_do_not_count_old_time() {
        let start = std::time::Instant::now();
        let mut progress = HistoryProgress::default();
        let track = item();
        let playing = state(true, false, false);
        let paused = state(true, true, false);
        let buffering = state(true, false, true);
        progress.observe_at(1, &playing, &track, start);
        progress.observe_at(
            1,
            &playing,
            &track,
            start + std::time::Duration::from_secs(2),
        );
        progress.observe_at(
            1,
            &paused,
            &track,
            start + std::time::Duration::from_secs(3),
        );
        progress.observe_at(
            1,
            &playing,
            &track,
            start + std::time::Duration::from_secs(30),
        );
        progress.observe_at(
            1,
            &buffering,
            &track,
            start + std::time::Duration::from_secs(31),
        );
        for second in 32..36 {
            assert!(progress
                .observe_at(
                    1,
                    &playing,
                    &track,
                    start + std::time::Duration::from_secs(second)
                )
                .is_none());
        }
        assert!(progress
            .observe_at(
                2,
                &playing,
                &track,
                start + std::time::Duration::from_secs(36)
            )
            .is_none());
        for second in 37..42 {
            let result = progress.observe_at(
                2,
                &playing,
                &track,
                start + std::time::Duration::from_secs(second),
            );
            assert_eq!(result.is_some(), second == 41);
        }
    }
}

#[cfg(test)]
mod lyric_index_tests {
    use super::*;

    fn lyrics() -> neisora_core::lyrics::Lyrics {
        neisora_core::lyrics::Lyrics {
            lines: vec![
                neisora_core::lyrics::Line {
                    time: 2.5,
                    text: "первая".into(),
                    words: Vec::new(),
                },
                neisora_core::lyrics::Line {
                    time: 5.0,
                    text: "вторая".into(),
                    words: Vec::new(),
                },
            ],
            plain: "первая\nвторая".into(),
            source: "synthetic fixture".into(),
            synced: true,
        }
    }

    #[test]
    fn highlights_only_the_line_whose_real_timestamp_has_started() {
        let lyrics = lyrics();
        assert_eq!(lyric_index(&lyrics, 0.0), -1);
        assert_eq!(lyric_index(&lyrics, 2.49), -1);
        assert_eq!(lyric_index(&lyrics, 2.5), 0);
        assert_eq!(lyric_index(&lyrics, 4.99), 0);
        assert_eq!(lyric_index(&lyrics, 5.0), 1);
    }

    #[test]
    fn plain_lyrics_have_no_synthetic_line_timing() {
        let lyrics = neisora_core::lyrics::Lyrics {
            lines: Vec::new(),
            plain: "без таймингов".into(),
            source: "synthetic fixture".into(),
            synced: false,
        };
        assert_eq!(lyric_index(&lyrics, 30.0), -1);
        assert!(!lyrics.synced);
    }
}

#[cfg(test)]
mod native_track_kind_tests {
    use super::*;

    fn fixture(kind: &str, endpoint: serde_json::Value) -> Item {
        serde_json::from_value(json!({
            "id":"abcdefghijk",
            "title":"Синтетическая запись",
            "subtitle":"Тестовый исполнитель",
            "image":"",
            "kind":kind,
            "duration":"1:00",
            "endpoint":endpoint,
            "play":null,
            "selected":false
        }))
        .unwrap()
    }

    #[test]
    fn browsable_provider_rows_open_details_but_songs_do_not() {
        let playlist = fixture(
            "playlist",
            json!({"browseEndpoint":{"browseId":"VLplaylist123"}}),
        );
        let row = native_track(&playlist, "playlist-row".into());
        assert!(row.collection);
        assert!(!row.playable);

        let album = fixture(
            "album",
            json!({"browseEndpoint":{"browseId":"MPREalbum123"}}),
        );
        let row = native_track(&album, "album-row".into());
        assert!(row.collection);
        assert!(!row.playable);

        let artist = fixture(
            "artist",
            json!({"browseEndpoint":{"browseId":"UCartist123"}}),
        );
        let row = native_track(&artist, "artist-row".into());
        assert!(row.collection);
        assert!(!row.playable);

        let unavailable_song = fixture(
            "song",
            json!({"browseEndpoint":{"browseId":"unavailable-song"}}),
        );
        let row = native_track(&unavailable_song, "unavailable-song".into());
        assert!(!row.collection);
        assert!(!row.playable);
    }

    #[test]
    fn playlist_add_search_keeps_unique_youtube_songs_only() {
        let song = fixture("song", json!({"watchEndpoint":{"videoId":"abcdefghijk"}}));
        let duplicate = song.clone();
        let mut local = fixture("song", json!({"watchEndpoint":{"videoId":"abcdefghijk"}}));
        local.source = Some("local".into());
        let mut malformed = song.clone();
        malformed.id = "short".into();
        let album = fixture(
            "album",
            json!({"browseEndpoint":{"browseId":"MPREalbum123"}}),
        );

        let rows = playlist_search_rows([song, duplicate, local, malformed, album], 7);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "playlist-add-7:0");
        assert_eq!(rows[0].1.id, "abcdefghijk");
    }
}

fn write_synthetic_wav(directory: &std::path::Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    const RATE: u32 = 48_000;
    const SECONDS: u32 = 3;
    let samples = RATE * SECONDS;
    let path = directory.join("native-playback-probe.wav");
    let mut file = std::fs::File::create(&path)?;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + samples * 2).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&RATE.to_le_bytes())?;
    file.write_all(&(RATE * 2).to_le_bytes())?;
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&(samples * 2).to_le_bytes())?;
    for index in 0..samples {
        let phase = TAU * 440.0 * index as f32 / RATE as f32;
        let edge = (index.min(samples - index - 1) as f32 / (RATE / 20) as f32).min(1.0);
        let sample = (phase.sin() * edge * 0.12 * i16::MAX as f32) as i16;
        file.write_all(&sample.to_le_bytes())?;
    }
    Ok(path)
}

fn process_child_count(pid: u32) -> Result<usize, std::io::Error> {
    let tasks = std::fs::read_dir(format!("/proc/{pid}/task"))?;
    let mut children = std::collections::HashSet::new();
    for task in tasks {
        let task = task?;
        let path = task.path().join("children");
        let contents = std::fs::read_to_string(path)?;
        children.extend(contents.split_whitespace().map(str::to_owned));
    }
    Ok(children.len())
}

fn set_status(weak: slint::Weak<MainWindow>, text: impl Into<String> + 'static) {
    let text = SharedString::from(text.into());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            window.set_feed_status(text);
        }
    });
}

async fn native_diagnostic_report(player: &neisora_player::Player) -> Result<String, String> {
    let state = player.snapshot().await;
    let report = json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "shell": "slint-native",
        "audioEngine": "embedded-libmpv",
        "extractor": "native-rust",
        "player": {
            "active": state.active,
            "paused": state.paused,
            "buffering": state.buffering,
        },
        "events": player.diagnostics.snapshot(),
    });
    serde_json::to_string_pretty(&report).map_err(|_| "Не удалось подготовить отчёт".into())
}

fn set_audio_output_status(weak: slint::Weak<MainWindow>, text: &'static str) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            window.set_audio_output_status(text.into());
        }
    });
}

fn set_sleep_timer_status(weak: slint::Weak<MainWindow>, text: &'static str) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            window.set_sleep_timer_status(text.into());
        }
    });
}

fn show_now_playing(weak: slint::Weak<MainWindow>, item: &Item, status: &'static str) {
    let title = item.title.clone();
    let artist = item.subtitle.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            window.set_current_title(title.into());
            window.set_current_artist_short(artist.split('•').next().unwrap_or_default().trim().into());
            window.set_current_artist(artist.into());
            window.set_feed_status(status.into());
        }
    });
}

async fn load_player_artwork(
    item: &Item,
    local: &Arc<LocalMusic>,
    remote: &neisora_core::artwork::Artwork,
) -> Option<PathBuf> {
    if item.source.as_deref() == Some("local") {
        local.artwork(item.id.clone(), true).await.ok().flatten()?;
        local.cached_artwork_path(&item.id, true)
    } else if item.image.is_empty() {
        None
    } else {
        remote.load(&item.image).await.ok()
    }
}

fn request_is_current(latest: &Option<(Arc<AtomicU64>, u64)>) -> bool {
    latest
        .as_ref()
        .is_none_or(|(counter, request)| counter.load(Ordering::Acquire) == *request)
}

fn restored_position(position: f64, duration: f64) -> f64 {
    if position.is_finite()
        && (0.0..=604_800.0).contains(&position)
        && duration.is_finite()
        && (0.0..=604_800.0).contains(&duration)
        && (duration == 0.0 || position < duration - 0.5)
    {
        position
    } else {
        0.0
    }
}

#[derive(Deserialize)]
struct RestoredCheckpoint {
    queue: Queue,
    position: f64,
    duration: f64,
    #[serde(default)]
    partial: bool,
}

async fn save_checkpoint(
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    player: Arc<neisora_player::Player>,
    store: Arc<Session>,
    restore_position: Arc<AtomicU64>,
    restore_duration: Arc<AtomicU64>,
) -> Result<(), String> {
    let snapshot = owner.snapshot();
    if snapshot
        .queue
        .as_ref()
        .is_some_and(|queue| queue.title == "Проверка встроенного звука")
    {
        return Ok(());
    }
    let raw = if let Some(queue) = snapshot.queue.as_ref() {
        let state = player.snapshot().await;
        let current = owner.snapshot();
        if current.queue_generation != snapshot.queue_generation
            || current.playback_generation != snapshot.playback_generation
            || current.player_generation != snapshot.player_generation
        {
            return Ok(());
        }
        let saved_duration = f64::from_bits(restore_duration.load(Ordering::Acquire));
        let player_generation = player.generation();
        let bound_to_player = snapshot.player_generation == Some(player_generation);
        if !bound_to_player && saved_duration <= 0.0 {
            return Ok(());
        }
        let (position, duration) = if !bound_to_player {
            (
                f64::from_bits(restore_position.load(Ordering::Acquire)),
                saved_duration,
            )
        } else {
            (state.position, state.duration)
        };
        session::checkpoint(queue, snapshot.index, position, duration)?
    } else {
        None
    };
    store.save(raw).await
}

async fn restored_play_request(
    api: &Api,
    owner: &neisora_player::queue_owner::QueueOwner,
    latest: &Arc<AtomicU64>,
    request: u64,
) -> Result<Option<neisora_player::queue_owner::PlaybackRequest>, String> {
    if latest.load(Ordering::Acquire) != request {
        return Ok(None);
    }
    let snapshot = owner.snapshot();
    let Some(queue) = snapshot.queue.clone() else {
        return Ok(None);
    };
    if queue.dynamic && queue.context["restored"].as_bool() == Some(true) {
        let Some(track) = queue.items.get(snapshot.index).cloned() else {
            return Ok(None);
        };
        let radio_id = queue.context["playlistId"].as_str();
        let mut refreshed = if track.source.as_deref() == Some("local") && radio_id.is_none() {
            let mut finite = queue;
            finite.dynamic = false;
            finite.continuation = None;
            finite.context = json!({"restored":true});
            finite
        } else {
            let endpoint = if track.source.as_deref() == Some("local") {
                json!({"watchPlaylistEndpoint":{"playlistId":radio_id.unwrap_or_default()}})
            } else {
                let mut watch = json!({"videoId":track.id});
                if let Some(radio_id) = radio_id {
                    watch["playlistId"] = json!(radio_id);
                }
                json!({"watchEndpoint":watch})
            };
            let page = api.next(endpoint).await?;
            let current = owner.snapshot();
            if current.queue_generation != snapshot.queue_generation
                || current.playback_generation != snapshot.playback_generation
                || latest.load(Ordering::Acquire) != request
            {
                return Ok(None);
            }
            let first_id = page
                .items
                .iter()
                .map(neisora_core::queue::queue_item_id)
                .max()
                .unwrap_or_default()
                .saturating_add(1);
            let Some((queue, _, _)) =
                neisora_core::queue::refresh_radio(&queue, snapshot.index, &page, first_id)
            else {
                return Ok(None);
            };
            queue
        };
        refreshed.selected = refreshed
            .selected
            .min(refreshed.items.len().saturating_sub(1));
        return Ok(owner.replace_if_current(
            snapshot.queue_generation,
            snapshot.playback_generation,
            refreshed,
        ));
    }
    Ok(owner.select(snapshot.index))
}

#[derive(Clone)]
struct QueueExecution {
    api: Api,
    player: Arc<neisora_player::Player>,
    local_music: Arc<LocalMusic>,
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    refresh_chain: Arc<tokio::sync::Mutex<()>>,
    weak: slint::Weak<MainWindow>,
}

fn next_remote_track_to_prefetch(
    snapshot: &neisora_player::queue_owner::QueueSnapshot,
) -> Option<String> {
    let queue = snapshot.queue.as_ref()?;
    queue
        .items
        .iter()
        .skip(snapshot.index.saturating_add(1))
        .find(|item| {
            item.source.as_deref() != Some("local")
                && !item.id.starts_with("local:")
                && !item.id.is_empty()
        })
        .map(|item| item.id.clone())
}

fn prefetch_next_remote_track(
    owner: Arc<neisora_player::queue_owner::QueueOwner>,
    player: Arc<neisora_player::Player>,
) {
    let snapshot = owner.snapshot();
    let queue_generation = snapshot.queue_generation;
    let Some(id) = next_remote_track_to_prefetch(&snapshot) else {
        return;
    };
    tokio::spawn(async move {
        if owner.snapshot().queue_generation != queue_generation {
            return;
        }
        // Resolving now warms the URL cache; playback remains owned by the
        // queue transition when this occurrence becomes current.
        let _ = player.prefetch(&id).await;
    });
}

async fn execute_queue_action(
    execution: QueueExecution,
    mut action: neisora_player::queue_owner::QueueAction,
    latest: Option<(Arc<AtomicU64>, u64)>,
    start_position: f64,
) -> Result<(), String> {
    let QueueExecution {
        api,
        player,
        local_music,
        owner,
        refresh_chain,
        weak,
    } = execution;
    use neisora_player::queue_owner::QueueAction;
    for _ in 0..64 {
        if !request_is_current(&latest) {
            return Ok(());
        }
        match action {
            QueueAction::Play(request) => {
                let snapshot = owner.snapshot();
                if snapshot.playback_generation != request.generation {
                    return Ok(());
                }
                refresh_queue_view(weak.clone(), owner.clone());
                if let Some(signal) = request.radio_skip.clone() {
                    let api = api.clone();
                    let owner = owner.clone();
                    let chain = refresh_chain.clone();
                    let queue_generation = snapshot.queue_generation;
                    tokio::spawn(async move {
                        let _guard = chain.lock().await;
                        let current = owner.snapshot();
                        if current.queue_generation != queue_generation {
                            return;
                        }
                        let context = current
                            .queue
                            .map(|queue| queue.context)
                            .unwrap_or(signal.context);
                        let signals = json!({"videoInteraction":[{
                            "videoId":signal.video_id,
                            "queueIndex":signal.queue_position,
                            "playbackSkip":{}
                        }]});
                        if let Ok(Some(updated)) =
                            api.refresh_queue(context, signal.endpoint, signals).await
                        {
                            owner.apply_radio_context(queue_generation, &updated.context);
                        }
                    });
                }
                let is_local = request.item.source.as_deref() == Some("local");
                show_now_playing(
                    weak,
                    &request.item,
                    if is_local {
                        "Открываем локальный файл…"
                    } else {
                        "Подключаем встроенный экстрактор YouTube…"
                    },
                );
                if is_local {
                    let path = local_music.resolve(&request.item.id)?;
                    player
                        .play_local(request.item.id, path, start_position, request.automatic)
                        .await?;
                } else {
                    player
                        .play(request.item.id, start_position, request.automatic)
                        .await?;
                }
                owner.bind_player_generation(request.generation, player.generation());
                prefetch_next_remote_track(owner.clone(), player.clone());
                return Ok(());
            }
            QueueAction::LoadContinuation(token) => {
                let page = api.next(token.endpoint.clone()).await?;
                if !owner.apply_continuation(token.clone(), page) {
                    return Ok(());
                }
                refresh_queue_view(weak.clone(), owner.clone());
                action = owner.advance_after_continuation(&token);
            }
            QueueAction::Finished => return Ok(()),
        }
    }
    Err("Продолжение очереди не продвинулось".into())
}

async fn native_playback_probe(directory: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&directory)?;
    neisora_core::platform::private_directory(&directory)?;
    std::env::set_var("VESPER_MPV_AO", "null");
    let wav = write_synthetic_wav(&directory)?;
    let api = Api::new(directory.clone()).map_err(std::io::Error::other)?;
    let sleep = Arc::new(neisora_player::sleep_timer::SleepTimer::default());
    let player = Arc::new(neisora_player::Player::new(directory.clone(), sleep, api));
    let mut player_events = player
        .events
        .take_receiver()
        .ok_or("native playback probe already has an event receiver")?;
    let queue_owner = neisora_player::queue_owner::QueueOwner::default();
    player.start();

    let id = format!("local:{}", "a".repeat(40));
    let request = queue_owner
        .replace(synthetic_queue(&id))
        .ok_or("synthetic queue unexpectedly empty")?;
    let result = async {
        player
            .play_local(request.item.id, wav.clone(), 0.0, request.automatic)
            .await
            .map_err(std::io::Error::other)?;
        queue_owner.bind_player_generation(request.generation, player.generation());
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        let snapshot = loop {
            let snapshot = player.snapshot().await;
            if snapshot.active && snapshot.duration >= 2.9 && snapshot.position >= 0.15 {
                break snapshot;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(std::io::Error::other(format!(
                    "embedded player did not advance: active={}, duration={}, position={}",
                    snapshot.active, snapshot.duration, snapshot.position
                )));
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        player
            .set_visualizer(true)
            .await
            .map_err(std::io::Error::other)?;
        player
            .control("seek".into(), Some(1.0))
            .await
            .map_err(std::io::Error::other)?;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let seek_position = loop {
            let state = player.snapshot().await;
            if (state.position - 1.0).abs() <= 0.2 {
                break state.position;
            }
            if state.position > 1.2 {
                return Err(std::io::Error::other(format!(
                    "embedded player seek overshot its target: {}",
                    state.position
                )));
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(std::io::Error::other(format!(
                    "embedded player seek did not land: {}",
                    state.position
                )));
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        let mut audio_level_seen = false;
        let ended = tokio::time::timeout(std::time::Duration::from_secs(4), async {
            loop {
                match player_events.recv().await {
                    Some(neisora_player::player_events::PlayerEvent::AudioLevel(level)) => {
                        audio_level_seen |= level.rms > 0.0 || level.peak > 0.0;
                    }
                    Some(neisora_player::player_events::PlayerEvent::TrackEnded {
                        generation,
                    }) => break Ok(generation),
                    Some(neisora_player::player_events::PlayerEvent::Error(error)) => {
                        break Err(error);
                    }
                    Some(neisora_player::player_events::PlayerEvent::StreamError(_)) => {
                        break Err("embedded stream failed before EOF".to_owned())
                    }
                    Some(_) => {}
                    None => break Err("embedded player event receiver closed before EOF".to_owned()),
                }
            }
        })
        .await;
        let ended_generation = match ended {
            Ok(Ok(generation)) => generation,
            Ok(Err(error)) => return Err(std::io::Error::other(error)),
            Err(_) => {
                let state = player.snapshot().await;
                return Err(std::io::Error::other(format!(
                    "embedded player did not report natural EOF (active={}, position={}, duration={})",
                    state.active, state.position, state.duration
                )));
            }
        };
        if ended_generation != player.generation() {
            return Err(std::io::Error::other(format!(
                "EOF generation {ended_generation} did not match active player generation {}",
                player.generation()
            )));
        }
        if !audio_level_seen {
            return Err(std::io::Error::other(
                "embedded visualizer did not report a measured audio level",
            ));
        }
        if !matches!(
            queue_owner.advance_from_player(
                ended_generation,
                neisora_player::queue_owner::RepeatMode::Off,
            ),
            neisora_player::queue_owner::QueueAction::Finished
        ) {
            return Err(std::io::Error::other(
                "single-item queue did not finish after natural EOF",
            ));
        }
        let child_count = process_child_count(std::process::id())?;
        if child_count != 0 {
            return Err(std::io::Error::other(format!(
                "native playback probe spawned {child_count} child processes"
            )));
        }
        println!(
            "{}",
            json!({"probe":"native-playback","active":snapshot.active,"duration":snapshot.duration,"seek_position":seek_position,"eof_generation":ended_generation,"audio_level_seen":audio_level_seen,"child_processes":child_count})
        );
        Ok::<(), std::io::Error>(())
    }
    .await;
    player.shutdown().await;
    let _ = std::fs::remove_file(wav);
    let _ = std::fs::remove_dir_all(directory);
    result?;
    Ok(())
}

async fn native_library_probe(directory: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let _ = std::fs::remove_dir_all(&directory);
    let music_folder = directory.join("music");
    std::fs::create_dir_all(&music_folder)?;
    let wav = write_synthetic_wav(&music_folder)?;
    std::fs::write(
        wav.with_extension("lrc"),
        "[00:01.25]Первая синтетическая строка\n[00:02.50]Вторая синтетическая строка\n",
    )?;
    neisora_core::platform::private_directory(&directory)?;
    let local_music = Arc::new(LocalMusic::new(directory.clone()));
    let mut updates = local_music.subscribe_updates();
    local_music.start();
    local_music
        .add_folder(music_folder.clone())
        .map_err(std::io::Error::other)?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let status = local_music.status();
        if status.total == 1 && !status.scanning {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(std::io::Error::other(format!(
                "local index did not discover the synthetic WAV: total={}, scanning={}",
                status.total, status.scanning
            ))
            .into());
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(200), updates.recv()).await;
    }
    let page = local_music.page(String::new(), String::new(), String::new(), 0);
    let item = page
        .items
        .into_iter()
        .next()
        .ok_or("local index returned no item")?;
    if item.source.as_deref() != Some("local") || item.available == Some(false) {
        return Err(std::io::Error::other("indexed local track is not playable").into());
    }
    let local_lyrics = local_music
        .lyrics(&item.id)
        .map_err(std::io::Error::other)?;
    if !local_lyrics.synced
        || local_lyrics.lines.len() != 2
        || local_lyrics.lines[0].time != 1.25
        || local_lyrics.lines[1].time != 2.5
    {
        return Err(std::io::Error::other("local LRC timestamps were not preserved").into());
    }
    let path = local_music
        .resolve(&item.id)
        .map_err(std::io::Error::other)?;
    let api = Api::new(directory.clone()).map_err(std::io::Error::other)?;
    let player = Arc::new(neisora_player::Player::new(
        directory.clone(),
        Arc::new(neisora_player::sleep_timer::SleepTimer::default()),
        api,
    ));
    let mut player_events = player
        .events
        .take_receiver()
        .ok_or("native library probe already has an event receiver")?;
    let queue_owner = neisora_player::queue_owner::QueueOwner::default();
    player.start();
    let result = async {
        let request = queue_owner
            .replace(local_library_queue(vec![item], 0, 1))
            .ok_or_else(|| std::io::Error::other("local playback queue was empty"))?;
        player
            .play_local(request.item.id, path, 0.0, request.automatic)
            .await
            .map_err(std::io::Error::other)?;
        queue_owner.bind_player_generation(request.generation, player.generation());
        let ended_generation = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            async {
                loop {
                    match player_events.recv().await {
                        Some(neisora_player::player_events::PlayerEvent::TrackEnded {
                            generation,
                        }) => break Ok(generation),
                        Some(neisora_player::player_events::PlayerEvent::Error(_))
                        | Some(neisora_player::player_events::PlayerEvent::StreamError(_)) => {
                            break Err("embedded player failed on indexed local audio")
                        }
                        Some(_) => {}
                        None => break Err("player event receiver closed before local EOF"),
                    }
                }
            },
        )
        .await
        .map_err(|_| std::io::Error::other("indexed local track did not reach EOF"))?
        .map_err(std::io::Error::other)?;
        if !matches!(
            queue_owner.advance_from_player(
                ended_generation,
                neisora_player::queue_owner::RepeatMode::Off,
            ),
            neisora_player::queue_owner::QueueAction::Finished
        ) {
            return Err(std::io::Error::other("local queue did not finish at EOF"));
        }
        let child_count = process_child_count(std::process::id())?;
        if child_count != 0 {
            return Err(std::io::Error::other(format!(
                "native library playback spawned {child_count} child processes"
            )));
        }
        println!("{}", json!({"probe":"native-library","indexed_tracks":1,"local_lyrics_lines":local_lyrics.lines.len(),"played":true,"eof_generation":ended_generation,"child_processes":child_count}));
        Ok::<(), std::io::Error>(())
    }
    .await;
    player.shutdown().await;
    drop(local_music);
    result?;
    Ok(())
}

async fn native_extractor_probe(
    directory: PathBuf,
    video_id: String,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&directory)?;
    neisora_core::platform::private_directory(&directory)?;
    std::env::set_var("VESPER_MPV_AO", "null");
    let api = Api::new(directory.clone()).map_err(std::io::Error::other)?;
    let player = Arc::new(neisora_player::Player::new(
        directory.clone(),
        Arc::new(neisora_player::sleep_timer::SleepTimer::default()),
        api,
    ));
    player.start();
    let result = async {
        let resolve_started = std::time::Instant::now();
        let resolved = match player.resolve(&video_id).await {
            Ok(resolved) => resolved,
            Err(error) => {
                let error_class = match error.strip_prefix("native_extractor:") {
                    Some("playability_rejected") => "playability_rejected",
                    Some("missing_audio_formats") => "missing_audio_formats",
                    Some("player_script_unavailable") => "player_script_unavailable",
                    Some("challenge_unavailable") => "challenge_unavailable",
                    Some("network_or_http") => "network_or_http",
                    Some("session_changed") => "session_changed",
                    Some("youtube_config_unavailable") => "youtube_config_unavailable",
                    Some("response_mismatch") => "response_mismatch",
                    Some("provider_rejected") => "provider_rejected",
                    _ => "unknown",
                };
                let child_count = process_child_count(std::process::id())?;
                println!("{}", json!({"probe":"native-extractor","resolved":false,"error_class":error_class,"child_processes":child_count}));
                return Err(std::io::Error::other("native extractor probe failed"));
            }
        };
        let parsed = url::Url::parse(&resolved)
            .map_err(|_| std::io::Error::other("native extractor returned an invalid media URL"))?;
        let host = parsed.host_str().unwrap_or_default();
        if parsed.scheme() != "https" || !host.ends_with(".googlevideo.com") {
            return Err(std::io::Error::other("native extractor returned an untrusted media host"));
        }
        let resolve_ms = resolve_started.elapsed().as_millis();
        let child_count = process_child_count(std::process::id())?;
        if child_count != 0 {
            return Err(std::io::Error::other(format!(
                "native extractor spawned {child_count} child processes"
            )));
        }
        let play_started = std::time::Instant::now();
        match tokio::time::timeout(
            std::time::Duration::from_secs(30),
            player.play(video_id, 0.0, false),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                let child_count = process_child_count(std::process::id())?;
                println!("{}", json!({"probe":"native-extractor-playback","resolved":true,"opened":false,"error_class":"playback_failed","host":host,"child_processes":child_count}));
                return Err(std::io::Error::other("native extractor stream playback failed"));
            }
            Err(_) => {
                let child_count = process_child_count(std::process::id())?;
                println!("{}", json!({"probe":"native-extractor-playback","resolved":true,"opened":false,"error_class":"playback_timeout","host":host,"child_processes":child_count}));
                return Err(std::io::Error::other("native extractor stream playback timed out"));
            }
        }
        let open_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        let state = loop {
            let state = player.snapshot().await;
            if state.active && state.position >= 0.2 {
                break state;
            }
            if tokio::time::Instant::now() >= open_deadline {
                let child_count = process_child_count(std::process::id())?;
                println!("{}", json!({"probe":"native-extractor-playback","resolved":true,"opened":false,"error_class":"stream_did_not_advance","host":host,"child_processes":child_count}));
                return Err(std::io::Error::other("native extractor stream did not advance"));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        let first_position_ms = play_started.elapsed().as_millis();
        player
            .control("seek".into(), Some(1.0))
            .await
            .map_err(|_| std::io::Error::other("native stream seek failed"))?;
        let seek_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        let seek_position = loop {
            let state = player.snapshot().await;
            if (state.position - 1.0).abs() <= 0.25 {
                break state.position;
            }
            if tokio::time::Instant::now() >= seek_deadline {
                return Err(std::io::Error::other("native stream exact seek did not land"));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        let child_count = process_child_count(std::process::id())?;
        if child_count != 0 {
            return Err(std::io::Error::other(format!(
                "native stream playback spawned {child_count} child processes"
            )));
        }
        println!("{}", json!({"probe":"native-extractor-playback","resolved":true,"opened":true,"host":host,"resolve_ms":resolve_ms,"first_position_ms":first_position_ms,"duration":state.duration,"seek_position":seek_position,"child_processes":child_count}));
        Ok::<(), std::io::Error>(())
    }
    .await;
    player.shutdown().await;
    let _ = std::fs::remove_dir_all(directory);
    result?;
    Ok(())
}

async fn native_session_probe(directory: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&directory)?;
    neisora_core::platform::private_directory(&directory)?;
    let store = Arc::new(Session::new(directory.clone()));
    let api = Api::new(directory.clone()).map_err(std::io::Error::other)?;
    let player = Arc::new(neisora_player::Player::new(
        directory.clone(),
        Arc::new(neisora_player::sleep_timer::SleepTimer::default()),
        api,
    ));
    let owner = Arc::new(neisora_player::queue_owner::QueueOwner::default());
    let id = format!("local:{}", "a".repeat(40));
    let mut queue = synthetic_queue(&id);
    queue.title = "Session checkpoint probe".into();
    owner
        .replace(queue)
        .ok_or("synthetic queue unexpectedly empty")?;
    let restore_position = Arc::new(AtomicU64::new(12.5f64.to_bits()));
    let restore_duration = Arc::new(AtomicU64::new(200.0f64.to_bits()));
    save_checkpoint(
        owner,
        player.clone(),
        store.clone(),
        restore_position,
        restore_duration,
    )
    .await
    .map_err(std::io::Error::other)?;
    let raw = store
        .read()
        .await
        .ok_or("session checkpoint was not persisted")?;
    let restored: RestoredCheckpoint = serde_json::from_str(&raw).map_err(std::io::Error::other)?;
    let restored_owner = neisora_player::queue_owner::QueueOwner::default();
    restored_owner
        .replace(restored.queue.clone())
        .ok_or("restored queue unexpectedly empty")?;
    if restored.position != 12.5
        || restored.duration != 200.0
        || restored_owner.snapshot().queue.unwrap().items[0].id != id
        || player.snapshot().await.active
    {
        return Err(std::io::Error::other("native session restore invariant failed").into());
    }
    if raw.contains("queueContextParams") || raw.contains("private") || raw.contains("token") {
        return Err(
            std::io::Error::other("session checkpoint retained private playback data").into(),
        );
    }
    let child_count = process_child_count(std::process::id())?;
    println!(
        "{}",
        json!({"probe":"native-session","restored":true,"paused":true,"position":restored.position,"child_processes":child_count})
    );
    player.shutdown().await;
    let _ = std::fs::remove_dir_all(directory);
    Ok(())
}

fn native_profile_name(args: &[String]) -> &'static str {
    if args.iter().any(|arg| arg == "--production-profile") {
        // Explicit candidate mode keeps the historical Tauri profile identity.
        // Development and smoke tests continue to use an isolated preview profile.
        "local.kumite.vesper"
    } else {
        "neisora-native-preview"
    }
}

#[cfg(test)]
mod native_prefetch_tests {
    use super::*;

    #[test]
    fn prefetch_selects_the_next_remote_item_and_skips_local_occurrences() {
        let mut queue = synthetic_queue(&format!("local:{}", "a".repeat(40)));
        let local = queue.items[0].clone();
        let mut remote = local.clone();
        remote.id = "abcdefghijk".into();
        remote.source = None;
        queue.items.push(local);
        queue.items.push(remote);
        let snapshot = neisora_player::queue_owner::QueueSnapshot {
            queue: Some(queue),
            index: 0,
            queue_generation: 3,
            radio_generation: 0,
            playback_generation: 4,
            player_generation: None,
        };

        assert_eq!(
            next_remote_track_to_prefetch(&snapshot).as_deref(),
            Some("abcdefghijk")
        );
        let mut exhausted = snapshot;
        exhausted.index = 2;
        assert_eq!(next_remote_track_to_prefetch(&exhausted), None);
    }
}

#[cfg(test)]
mod profile_mode_tests {
    use super::native_profile_name;

    #[test]
    fn production_profile_requires_an_explicit_flag() {
        assert_eq!(native_profile_name(&[]), "neisora-native-preview");
        assert_eq!(
            native_profile_name(&["--production-profile".into()]),
            "local.kumite.vesper"
        );
    }
}

#[cfg(test)]
mod local_artwork_range_tests {
    use super::local_artwork_range;

    #[test]
    fn range_tracks_scroll_and_viewport_using_the_actual_row_height() {
        assert_eq!(local_artwork_range(0.0, 560.0, 100), 0..13);
        assert_eq!(local_artwork_range(560.0, 560.0, 100), 7..23);
        assert_eq!(local_artwork_range(5_600.0, 560.0, 30), 17..30);
        assert_eq!(local_artwork_range(0.0, 560.0, 0), 0..0);
    }
}

#[cfg(test)]
mod listening_sync_presentation_tests {
    use super::listening_sync_message;
    use neisora_player::listening::Status;

    #[test]
    fn messages_reflect_privacy_account_and_delivery_state() {
        let mut status = Status {
            enabled: false,
            state: "failed",
        };
        assert_eq!(
            listening_sync_message(&status, false),
            "Отправка прослушиваний отключена."
        );
        status.enabled = true;
        assert_eq!(
            listening_sync_message(&status, false),
            "Для синхронизации войди в аккаунт."
        );
        assert!(listening_sync_message(&status, true).contains("не принял"));
        status.state = "sent";
        assert!(listening_sync_message(&status, true).contains("отправлены"));
        status.state = "waiting";
        assert!(listening_sync_message(&status, true).contains("Ожидаем"));
    }
}

#[cfg(test)]
mod visualizer_level_tests {
    use super::visualizer_level_step;

    #[test]
    fn level_smoothing_is_bounded_and_speed_controls_response() {
        let slow = visualizer_level_step(0.0, 1.0, 0.05, 0.5);
        let fast = visualizer_level_step(0.0, 1.0, 0.05, 2.0);
        assert!(slow > 0.0 && slow < 1.0);
        assert!(fast > slow && fast < 1.0);
        let non_finite_target = visualizer_level_step(0.5, f64::NAN, 0.05, 1.0);
        assert!((non_finite_target - 0.5 * (-0.7f64).exp()).abs() < 1e-12);
        assert_eq!(
            visualizer_level_step(0.5, 2.0, 0.05, 1.0),
            visualizer_level_step(0.5, 1.0, 0.05, 1.0)
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let profile_name = native_profile_name(&args);
    let directory = dirs::config_dir()
        .ok_or("Не найден каталог настроек")?
        .join(profile_name);
    std::fs::create_dir_all(&directory)?;
    neisora_core::platform::private_directory(&directory)?;
    let mut _profile_instance = match neisora_core::platform::ProfileInstance::acquire(&directory)?
    {
        Some(instance) => instance,
        None => return Ok(()),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    if args.iter().any(|arg| arg == "--native-playback-probe") {
        let probe_directory = directory.join("playback-probe");
        runtime.block_on(native_playback_probe(probe_directory))?;
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--native-library-probe") {
        let probe_directory = directory.join("library-probe");
        let result = runtime.block_on(native_library_probe(probe_directory.clone()));
        runtime.shutdown_timeout(std::time::Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(probe_directory);
        result?;
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--native-session-probe") {
        let probe_directory = directory.join("session-probe");
        runtime.block_on(native_session_probe(probe_directory))?;
        return Ok(());
    }
    if let Some(position) = args
        .iter()
        .position(|arg| arg == "--native-extractor-probe")
    {
        let video_id = args
            .get(position + 1)
            .cloned()
            .ok_or("Укажи ID публичного тестового видео")?;
        let probe_directory = directory.join("extractor-probe");
        runtime.block_on(native_extractor_probe(probe_directory, video_id))?;
        return Ok(());
    }

    // Interactive Google login runs in a separate ephemeral helper; Settings can
    // also import an existing browser session. Keep the production
    // profile opt-in until login and the remaining screen parity are complete.
    let api = Api::new(directory.clone())?;
    let sleep_timer = Arc::new(neisora_player::sleep_timer::SleepTimer::default());
    let player = Arc::new(neisora_player::Player::new(
        directory.clone(),
        sleep_timer.clone(),
        api.clone(),
    ));
    let queue_owner = Arc::new(neisora_player::queue_owner::QueueOwner::default());
    let repeat_mode = Arc::new(AtomicUsize::new(0));
    let queue_shuffle_busy = Arc::new(AtomicBool::new(false));
    let queue_undo = Arc::new(Mutex::new(None::<QueueUndo>));
    #[cfg(target_os = "linux")]
    let media_state = Arc::new(RwLock::new(media::Snapshot::default()));
    #[cfg(target_os = "linux")]
    let (media_commands, media_command_rx) = tokio::sync::mpsc::unbounded_channel();
    #[cfg(target_os = "linux")]
    media::start(media_state.clone(), media_commands.clone())?;
    let session_store = Arc::new(Session::new(directory.clone()));
    let restored = runtime
        .block_on(session_store.read())
        .and_then(|raw| serde_json::from_str::<RestoredCheckpoint>(&raw).ok());
    let restore_position = Arc::new(AtomicU64::new(
        restored
            .as_ref()
            .map(|saved| saved.position.to_bits())
            .unwrap_or(0.0f64.to_bits()),
    ));
    let restore_duration = Arc::new(AtomicU64::new(
        restored
            .as_ref()
            .map(|saved| saved.duration.to_bits())
            .unwrap_or(0.0f64.to_bits()),
    ));
    if let Some(saved) = restored.as_ref() {
        let _ = queue_owner.replace(saved.queue.clone());
    }
    let appearance = Arc::new(Appearance::new(directory.clone()));
    let initial_preferences = runtime.block_on(appearance.state()).preferences;
    runtime.block_on(player.set_visualizer(initial_preferences.visualizer.mode != "off"))?;
    let history = Arc::new(neisora_core::history::History::new(directory.clone()));
    let remote_artwork = Arc::new(neisora_core::artwork::Artwork::new(directory.clone())?);
    let local_music = Arc::new(LocalMusic::new(directory.clone()));
    let mut local_updates = local_music.subscribe_updates();
    let start_local_music = local_music.clone();
    runtime.spawn(async move { start_local_music.start() });
    let radio_refresh_chain = Arc::new(tokio::sync::Mutex::new(()));
    let mut player_events = player
        .events
        .take_receiver()
        .expect("native preview owns the playback event receiver");
    let start_player = player.clone();
    runtime.spawn(async move { start_player.start() });
    let latest_request = Arc::new(AtomicU64::new(0));
    let latest_play_request = Arc::new(AtomicU64::new(0));
    let latest_track_like = Arc::new(AtomicU64::new(0));
    let local_page_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let history_page_active = Arc::new(AtomicBool::new(false));
    let history_render_revision = Arc::new(AtomicU64::new(0));
    let local_filters: LocalFilterState = Arc::new(RwLock::new(LocalFilters::default()));
    let local_artwork_requests: LocalArtworkRequests =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let local_loaded = Arc::new(AtomicUsize::new(0));
    let local_loading = Arc::new(AtomicBool::new(false));
    let library_feed_state = Arc::new(RwLock::new(LibraryFeedState {
        category: "local".into(),
        page: "Медиатека".into(),
        continuation: None,
        loaded: 0,
        collection: None,
    }));
    let library_feed_loading = Arc::new(AtomicBool::new(false));
    let catalog: Catalog = Arc::new(RwLock::new(HashMap::new()));
    let catalog_feed_state = Arc::new(RwLock::new(CatalogFeedState::default()));
    let browse_history = Arc::new(Mutex::new(Vec::<BrowseSnapshot>::new()));
    let playlist_search_catalog: Catalog = Arc::new(RwLock::new(HashMap::new()));
    let latest_playlist_search = Arc::new(AtomicU64::new(0));
    let recordings = Arc::new(neisora_core::catalog::Cache::default());
    let lyrics_cache = Arc::new(neisora_core::lyrics::LyricsCache::default());
    let lyric_choices = Arc::new(neisora_core::lyric_choices::Store::new(directory.clone()));
    let lyrics_view: LyricsView = Arc::new(RwLock::new(None));
    let lyrics_page_active = Arc::new(AtomicBool::new(false));
    let latest_lyrics_request = Arc::new(AtomicU64::new(0));
    let requested_lyrics_generation = Arc::new(AtomicU64::new(u64::MAX));
    let latest_lyric_version_search = Arc::new(AtomicU64::new(0));
    let latest_lyric_version_preview = Arc::new(AtomicU64::new(0));
    let latest_lyric_version_selection = Arc::new(AtomicU64::new(0));

    #[cfg(target_os = "linux")]
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|attributes| {
            use slint::winit_030::winit::platform::{
                wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11,
            };
            let attributes = WindowAttributesExtWayland::with_name(
                attributes,
                "local.kumite.vesper",
                "local.kumite.vesper",
            );
            WindowAttributesExtX11::with_name(
                attributes,
                "local.kumite.vesper",
                "local.kumite.vesper",
            )
        })
        .select()?;
    let window = MainWindow::new()?;
    {
        use slint::winit_030::{
            winit::{
                event::{ElementState, WindowEvent},
                keyboard::{Key, NamedKey},
            },
            EventResult, WinitWindowAccessor,
        };
        let weak = window.as_weak();
        window.window().on_winit_window_event(move |_, event| {
            // A transient surface can outlive the control that opened it.
            // Handle Escape even when focus is between the two surfaces.
            if let WindowEvent::KeyboardInput { event, .. } = event {
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape)
                    && weak.upgrade().is_some_and(|ui| ui.invoke_dismiss_active_surface())
                {
                    return EventResult::PreventDefault;
                }
            }
            EventResult::Propagate
        });
    }
    window.on_format_playback_time(|seconds| {
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, 604_800.0) as u64
        } else {
            0
        };
        if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
            .into()
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60).into()
        }
    });
    window.set_volume(runtime.block_on(player.snapshot()).volume as f32);
    // `ComponentHandle::run()` exits when its last visible window is hidden.
    // Returning KeepWindowShown here races the close request against a queued
    // quit_event_loop call and can leave the native shell alive with its window
    // still mapped. Let Slint apply its normal hide action synchronously.
    window
        .window()
        .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    let weak = window.as_weak();
    window.on_minimize_window({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_minimized(true);
            }
        }
    });
    window.on_toggle_maximize_window({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                let maximized = ui.window().is_maximized();
                ui.window().set_maximized(!maximized);
            }
        }
    });
    window.on_close_window({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.window().hide();
            }
        }
    });
    window.set_repeat_mode(repeat_mode_name(repeat_mode.load(Ordering::Acquire)).into());
    window.on_cycle_repeat_requested({
        let repeat_weak = weak.clone();
        let repeat_mode = repeat_mode.clone();
        #[cfg(target_os = "linux")]
        let media_state = media_state.clone();
        move || {
            let value = (repeat_mode.fetch_add(1, Ordering::AcqRel) + 1) % 3;
            if let Some(window) = repeat_weak.upgrade() {
                window.set_repeat_mode(repeat_mode_name(value).into());
            }
            #[cfg(target_os = "linux")]
            if let Ok(mut snapshot) = media_state.write() {
                snapshot.repeat = repeat_mode_name(value).into();
            }
        }
    });
    let activation_socket = _profile_instance
        .take_socket()
        .ok_or("Activation socket уже используется")?;
    let activation_socket = {
        let _runtime_guard = runtime.enter();
        tokio::net::UnixDatagram::from_std(activation_socket)?
    };
    let activation_window = weak.clone();
    runtime.spawn(async move {
        let mut message = [0; 2];
        while let Ok(size) = activation_socket.recv(&mut message).await {
            if size == 1 && message[0] == 1 {
                let weak = activation_window.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() {
                        window.window().set_minimized(false);
                    }
                });
            }
        }
    });
    let account_authenticated = runtime.block_on(api.authenticated());
    window.set_account_session_authenticated(account_authenticated);
    window.set_account_session_status(if account_authenticated {
        "Сессия YouTube Music подключена".into()
    } else {
        "Сессия не подключена".into()
    });
    window.on_toggle_track_like({
        let weak = weak.clone();
        let api = api.clone();
        let owner = queue_owner.clone();
        let player = player.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_account_session_authenticated() {
                ui.set_active_page("Настройки".into());
                ui.invoke_navigate("Настройки".into());
                return;
            }
            let id = ui.get_current_track_id().to_string();
            if id.len() != 11 || ui.get_track_like_busy() {
                return;
            }
            let liked = ui.get_track_liked();
            let generation = api.session_generation();
            let playback_generation = player.generation();
            if owner.snapshot().player_generation != Some(playback_generation) {
                return;
            }
            ui.set_track_like_busy(true);
            ui.set_track_like_status("Сохраняем…".into());
            let weak = weak.clone();
            let api = api.clone();
            let owner = owner.clone();
            let player = player.clone();
            runtime.spawn(async move {
                let result = api.like(id.clone(), !liked).await;
                let still_current = api.session_generation() == generation
                    && player.generation() == playback_generation
                    && owner.snapshot().player_generation == Some(playback_generation)
                    && weak.upgrade().is_some_and(|ui| {
                        ui.get_current_track_id().as_str() == id
                            && ui.get_account_session_authenticated()
                    });
                if !still_current {
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_track_like_busy(false);
                        match result {
                            Ok(()) => {
                                ui.set_track_liked(!liked);
                                ui.set_track_like_status("".into());
                            }
                            Err(_) => ui.set_track_like_status(
                                "Не удалось изменить отметку нравится.".into(),
                            ),
                        }
                    }
                });
            });
        }
    });
    window.on_share_current_track({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let id = ui.get_current_track_id().to_string();
            let target = serde_json::from_value::<neisora_core::sharing::Target>(
                json!({"kind":"song", "id":id}),
            );
            let link = target
                .map_err(|_| "Для этого трека нет ссылки YouTube Music".to_owned())
                .and_then(neisora_core::sharing::url);
            match link {
                Ok(link) => {
                    ui.set_share_url(link.into());
                    ui.set_share_title(ui.get_current_title());
                    ui.set_share_status("".into());
                    ui.set_share_dialog_open(true);
                }
                Err(error) => set_status(weak.clone(), error),
            }
        }
    });
    window.on_copy_share_link({
        let weak = weak.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let link = ui.get_share_url().to_string();
            if link.is_empty() || ui.get_share_busy() {
                return;
            }
            ui.set_share_busy(true);
            let weak = weak.clone();
            runtime.spawn_blocking(move || {
                let result =
                    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(link));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_share_busy(false);
                        ui.set_share_status(
                            if result.is_ok() {
                                "Ссылка скопирована"
                            } else {
                                "Не удалось скопировать ссылку"
                            }
                            .into(),
                        );
                    }
                });
            });
        }
    });
    window.on_open_share_link({
        let weak = weak.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let link = ui.get_share_url().to_string();
            if link.is_empty() || ui.get_share_busy() {
                return;
            }
            ui.set_share_busy(true);
            let weak = weak.clone();
            runtime.spawn(async move {
                #[cfg(target_os = "linux")]
                let result: Result<(), String> = match url::Url::parse(&link) {
                    Ok(uri) => ashpd::desktop::open_uri::OpenFileRequest::default()
                        .send_uri(&uri)
                        .await
                        .map(|_| ())
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                #[cfg(not(target_os = "linux"))]
                let result: Result<(), String> =
                    Err("Открытие ссылок пока доступно только в Linux".into());
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_share_busy(false);
                        if result.is_ok() {
                            ui.set_share_status("Ссылка отправлена системному порталу".into());
                            ui.set_share_dialog_open(false);
                        } else {
                            ui.set_share_status("Не удалось открыть системный браузер".into());
                        }
                    }
                });
            });
        }
    });
    window.on_close_share_dialog({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                if !ui.get_share_busy() {
                    ui.set_share_dialog_open(false);
                }
            }
        }
    });
    window.on_refresh_diagnostic_report({
        let weak = weak.clone();
        let player = player.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_diagnostic_busy() {
                return;
            }
            ui.set_diagnostic_busy(true);
            ui.set_diagnostic_copied(false);
            let weak = weak.clone();
            let player = player.clone();
            runtime.spawn(async move {
                let report = native_diagnostic_report(&player).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_diagnostic_busy(false);
                        match report {
                            Ok(report) => {
                                ui.set_diagnostic_report(report.into());
                                ui.set_diagnostic_status(
                                    "Отчёт обновлён. Он содержит только разрешённые поля.".into(),
                                );
                            }
                            Err(error) => ui.set_diagnostic_status(error.into()),
                        }
                    }
                });
            });
        }
    });
    window.on_copy_diagnostic_report({
        let weak = weak.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_diagnostic_busy() || ui.get_diagnostic_report().is_empty() {
                return;
            }
            ui.set_diagnostic_busy(true);
            let report = ui.get_diagnostic_report().to_string();
            let weak = weak.clone();
            runtime.spawn_blocking(move || {
                let result =
                    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(report));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_diagnostic_busy(false);
                        ui.set_diagnostic_copied(result.is_ok());
                        ui.set_diagnostic_status(
                            if result.is_ok() {
                                "Обезличенный отчёт скопирован в буфер обмена."
                            } else {
                                "Не удалось скопировать отчёт."
                            }
                            .into(),
                        );
                    }
                });
            });
        }
    });
    window.on_clear_diagnostic_report({
        let weak = weak.clone();
        let player = player.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            player.diagnostics.clear();
            ui.set_diagnostic_report("".into());
            ui.set_diagnostic_copied(false);
            ui.set_diagnostic_status("Журнал диагностических событий очищен.".into());
        }
    });
    apply_listening_sync(&window, &player.listening.status());
    let account_operation_busy = Arc::new(AtomicBool::new(false));
    let (login_cancel, _) = tokio::sync::watch::channel(false);
    window.on_cancel_google_login({
        let login_cancel = login_cancel.clone();
        move || {
            login_cancel.send_replace(true);
        }
    });
    window.on_import_browser_session({
        let login_cancel = login_cancel.clone();
        let clear_history = browse_history.clone();
        let weak = weak.clone();
        let api = api.clone();
        let player = player.clone();
        let owner = queue_owner.clone();
        let session = session_store.clone();
        let latest_play = latest_play_request.clone();
        let restore_position = restore_position.clone();
        let restore_duration = restore_duration.clone();
        let busy = account_operation_busy.clone();
        let account_lyrics = latest_lyrics_request.clone();
        let account_likes = latest_track_like.clone();
        let latest_request = latest_request.clone();
        let latest_playlist_search = latest_playlist_search.clone();
        let catalog = catalog.clone();
        let playlist_search_catalog = playlist_search_catalog.clone();
        let library_feed_state = library_feed_state.clone();
        let runtime = runtime.handle().clone();
        move |browser| {
            if busy.swap(true, Ordering::AcqRel) { return; }
            let browser = browser.to_string();
            login_cancel.send_replace(false);
            let cancel_login = login_cancel.subscribe();
            latest_request.fetch_add(1, Ordering::AcqRel);
            latest_playlist_search.fetch_add(1, Ordering::AcqRel);
            *catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            *playlist_search_catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            library_feed_state
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection = None;
            let api = api.clone();
            let player = player.clone();
            let weak = weak.clone();
            let generation = api.session_generation();
            let Some(home) = dirs::home_dir() else {
                busy.store(false, Ordering::Release);
                if let Some(window) = weak.upgrade() {
                    window.set_account_session_status("Не найден домашний каталог".into());
                }
                return;
            };
            if let Some(window) = weak.upgrade() {
                window.set_account_session_busy(true);
                window.set_account_login_active(browser == "native-login");
                window.set_collection_editable(false);
                window.set_collection_edit_open(false);
                window.set_collection_edit_busy(false);
                window.set_collection_delete_confirm(false);
                window.set_collection_delete_busy(false);
                let browser_label = match browser.as_str() {
                    "native-login" => "Google",
                    "firefox" => "Firefox",
                    "chrome" => "Chrome",
                    "chromium" => "Chromium",
                    "brave" => "Brave",
                    "vivaldi" => "Vivaldi",
                    _ => "браузера",
                };
                window.set_account_session_status(
                    if browser == "native-login" { "Открываем окно входа Google…".into() } else { format!("Импортируем cookies {browser_label}…").into() },
                );
            }
            let busy = busy.clone();
            let owner = owner.clone();
            let session = session.clone();
            let latest_play = latest_play.clone();
            let restore_position = restore_position.clone();
            let restore_duration = restore_duration.clone();
            let invalidate_feed = latest_request.clone();
            let account_lyrics = account_lyrics.clone();
            let account_likes = account_likes.clone();
            let clear_history = clear_history.clone();
            let clear_catalog = catalog.clone();
            let clear_library = library_feed_state.clone();
            runtime.spawn(async move {
                let raw = if browser == "native-login" {
                    #[cfg(target_os = "linux")]
                    { login::session(cancel_login.clone()).await }
                    #[cfg(not(target_os = "linux"))]
                    { Err("Вход через отдельное окно пока доступен только в Linux".into()) }
                } else if browser == "firefox" {
                    let home_for_read = home.clone();
                    tokio::task::spawn_blocking(move || {
                        neisora_core::auth::read_firefox_youtube_cookies(&home_for_read)
                    })
                    .await
                    .map_err(|_| "Не удалось прочитать профиль Firefox".to_owned())
                    .and_then(|result| result)
                } else {
                    #[cfg(target_os = "linux")]
                    {
                        neisora_core::auth::read_chromium_youtube_cookies(&home, &browser).await
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        Err("Импорт этого браузера пока доступен только в Linux".into())
                    }
                };
                let raw = if browser == "native-login" && *cancel_login.borrow() {
                    Err("Вход отменён".to_owned())
                } else { raw };
                let mut imported = false;
                let status = match raw {
                    Ok(raw) => match api.save_cookies_if_current(&raw, generation).await {
                        Ok(_) => {
                            imported = true;
                            clear_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
                            invalidate_feed.fetch_add(1, Ordering::AcqRel);
                            account_lyrics.fetch_add(1, Ordering::AcqRel);
                            account_likes.fetch_add(1, Ordering::AcqRel);
                            clear_catalog.write().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
                            {
                                let mut library = clear_library.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                library.collection = None;
                                library.continuation = None;
                                library.loaded = 0;
                            }
                            latest_play.fetch_add(1, Ordering::AcqRel);
                            owner.clear();
                            restore_position.store(0.0f64.to_bits(), Ordering::Release);
                            restore_duration.store(0.0f64.to_bits(), Ordering::Release);
                            let _ = player.control("stop".into(), None).await;
                            player.clear().await;
                            player.diagnostics.clear();
                            match session.save(None).await {
                                Ok(()) => "Сессия YouTube Music импортирована".to_owned(),
                                Err(_) => "Сессия импортирована; не удалось удалить прежнюю сохранённую очередь".to_owned(),
                            }
                        }
                        Err(error) => error,
                    },
                    Err(error) => error,
                };
                let authenticated = api.authenticated().await;
                let listening_status = player.listening.status();
                if imported { refresh_queue_view(weak.clone(), owner); }
                busy.store(false, Ordering::Release);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() {
                        window.set_account_session_busy(false);
                        window.set_account_login_active(false);
                        if imported {
                            window.set_catalog_has_more(false);
                            window.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                            window.set_current_title("".into());
                            window.set_current_artist("Выбери трек из списка".into());
                            window.set_current_track_id("".into());
                            window.set_current_track_shareable(false);
                            window.set_position(0.0);
                            window.set_duration(0.0);
                            window.set_playing(false);
                            window.set_buffering(false);
                            window.set_lyric_lines(ModelRc::new(VecModel::from(Vec::<LyricLine>::new())));
                            window.set_lyric_plain("".into());
                            window.set_lyric_source("".into());
                            window.set_lyric_synced(false);
                        }
                        window.set_account_session_status(status.into());
                        window.set_account_session_authenticated(authenticated);
                        apply_listening_sync(&window, &listening_status);
                    }
                });
            });
        }
    });
    window.on_logout_account_requested({
        let clear_history = browse_history.clone();
        let busy = account_operation_busy.clone();
        let weak = weak.clone();
        let api = api.clone();
        let player = player.clone();
        let queue_owner = queue_owner.clone();
        let session_store = session_store.clone();
        let runtime = runtime.handle().clone();
        let latest_request = latest_request.clone();
        let latest_play_request = latest_play_request.clone();
        let latest_track_like = latest_track_like.clone();
        let latest_lyrics_request = latest_lyrics_request.clone();
        let latest_lyric_version_search = latest_lyric_version_search.clone();
        let latest_lyric_version_preview = latest_lyric_version_preview.clone();
        let latest_lyric_version_selection = latest_lyric_version_selection.clone();
        let latest_playlist_search = latest_playlist_search.clone();
        let catalog = catalog.clone();
        let playlist_search_catalog = playlist_search_catalog.clone();
        let library_feed_state = library_feed_state.clone();
        move || {
            if busy.swap(true, Ordering::AcqRel) {
                return;
            }
            latest_request.fetch_add(1, Ordering::AcqRel);
            latest_play_request.fetch_add(1, Ordering::AcqRel);
            latest_track_like.fetch_add(1, Ordering::AcqRel);
            latest_lyrics_request.fetch_add(1, Ordering::AcqRel);
            latest_lyric_version_search.fetch_add(1, Ordering::AcqRel);
            latest_lyric_version_preview.fetch_add(1, Ordering::AcqRel);
            latest_lyric_version_selection.fetch_add(1, Ordering::AcqRel);
            latest_playlist_search.fetch_add(1, Ordering::AcqRel);
            library_feed_state
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection = None;
            *catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            *playlist_search_catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            if let Some(window) = weak.upgrade() {
                window.set_account_session_busy(true);
                window.set_collection_editable(false);
                window.set_collection_edit_open(false);
                window.set_collection_edit_busy(false);
                window.set_collection_delete_confirm(false);
                window.set_collection_delete_busy(false);
                window.set_account_session_status("Выходим из аккаунта…".into());
            }
            let weak = weak.clone();
            let api = api.clone();
            let player = player.clone();
            let queue_owner = queue_owner.clone();
            let session_store = session_store.clone();
            let catalog = catalog.clone();
            let busy = busy.clone();
            let clear_history = clear_history.clone();
            runtime.spawn(async move {
                let logout = api.logout().await;
                clear_history
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clear();
                let _ = player.control("stop".into(), None).await;
                player.clear().await;
                player.diagnostics.clear();
                queue_owner.clear();
                *catalog
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
                let checkpoint = session_store.save(None).await;
                let status = match (logout, checkpoint) {
                    (Err(error), _) => format!("Не удалось завершить выход: {error}"),
                    (_, Err(_)) => "Выход выполнен; не удалось удалить сохранённую очередь".into(),
                    _ => "Сессия YouTube Music отключена".into(),
                };
                let authenticated = api.authenticated().await;
                let listening_status = player.listening.status();
                refresh_queue_view(weak.clone(), queue_owner);
                busy.store(false, Ordering::Release);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() {
                        window.set_account_session_busy(false);
                        window.set_account_session_status(status.into());
                        window.set_account_session_authenticated(authenticated);
                        apply_listening_sync(&window, &listening_status);
                        window.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                        window.set_feed_status("Сессия отключена".into());
                        window.set_library_has_more(false);
                        window.set_catalog_has_more(false);
                        window.set_current_title("".into());
                        window.set_current_artist("Выбери трек из списка".into());
                        window.set_current_track_id("".into());
                        window.set_current_track_shareable(false);
                        window.set_track_liked(false);
                        window.set_track_like_busy(false);
                        window
                            .set_lyric_lines(ModelRc::new(VecModel::from(Vec::<LyricLine>::new())));
                        window.set_lyric_plain("".into());
                        window.set_lyric_source("".into());
                        window.set_lyric_status("Открой текст для текущего трека.".into());
                    }
                });
            });
        }
    });
    let listening_sync_requests = Arc::new(AtomicU64::new(0));
    window.on_set_listening_sync({
        let weak = weak.clone();
        let player = player.clone();
        let runtime = runtime.handle().clone();
        let requests = listening_sync_requests.clone();
        move |enabled| {
            let request = requests.fetch_add(1, Ordering::AcqRel) + 1;
            if let Some(window) = weak.upgrade() {
                window.set_listening_sync_busy(true);
                window.set_listening_sync_error("".into());
            }
            let weak = weak.clone();
            let player = player.clone();
            let requests = requests.clone();
            runtime.spawn(async move {
                let result = player.listening.set_enabled(enabled).await;
                let status = player.listening.status();
                let _ = slint::invoke_from_event_loop(move || {
                    if requests.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        apply_listening_sync(&window, &status);
                        window.set_listening_sync_busy(false);
                        window.set_listening_sync_error(result.err().unwrap_or_default().into());
                    }
                });
            });
        }
    });
    let library_context = LibraryFeedContext {
        api: api.clone(),
        weak: weak.clone(),
        latest_request: latest_request.clone(),
        catalog: catalog.clone(),
        state: library_feed_state.clone(),
        loading: library_feed_loading.clone(),
        runtime: runtime.handle().clone(),
    };
    let lyric_version_actions = LyricsVersionActions {
        weak: weak.clone(),
        search_request: latest_lyric_version_search.clone(),
        preview_request: latest_lyric_version_preview.clone(),
        selection_request: latest_lyric_version_selection.clone(),
        active: lyrics_page_active.clone(),
        owner: queue_owner.clone(),
        player: player.clone(),
        api: api.clone(),
        lyrics: lyrics_cache.clone(),
        choices: lyric_choices.clone(),
        view: lyrics_view.clone(),
        latest_lyrics_request: latest_lyrics_request.clone(),
        requested_generation: requested_lyrics_generation.clone(),
        local_music: local_music.clone(),
        recordings: recordings.clone(),
        runtime: runtime.handle().clone(),
    };
    window.on_search_lyric_versions({
        let actions = lyric_version_actions.clone();
        move |query| actions.search(query.to_string())
    });
    window.on_preview_lyric_version({
        let actions = lyric_version_actions.clone();
        move |id| actions.preview(id.to_string())
    });
    window.on_shift_lyric_offset({
        let weak = weak.clone();
        let owner = queue_owner.clone();
        let player = player.clone();
        let choices = lyric_choices.clone();
        let latest = latest_lyrics_request.clone();
        let runtime = runtime.handle().clone();
        move |delta| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !ui.get_lyric_synced() || ui.get_lyric_loading() || ui.get_lyric_version_busy() {
                return;
            }
            let snapshot = owner.snapshot();
            let Some(item) = snapshot
                .queue
                .as_ref()
                .and_then(|q| q.items.get(snapshot.index))
            else {
                return;
            };
            let id = item.id.clone();
            let generation = player.generation();
            if snapshot.player_generation != Some(generation) {
                return;
            }
            let version = ui.get_lyric_version_selected_id().parse::<u64>().ok();
            let request = latest.load(Ordering::Acquire);
            let choices = choices.clone();
            let latest = latest.clone();
            let player = player.clone();
            let weak = weak.clone();
            runtime.spawn(async move {
                if player.generation() != generation || latest.load(Ordering::Acquire) != request {
                    return;
                }
                let result = choices
                    .shift_offset(&id, version, (delta != 0.0).then_some(f64::from(delta)))
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if player.generation() != generation
                        || latest.load(Ordering::Acquire) != request
                    {
                        return;
                    }
                    if let Some(ui) = weak.upgrade() {
                        match result {
                            Ok(offset) => ui.set_lyric_offset(offset as f32),
                            Err(_) => {
                                ui.set_lyric_status("Не удалось сохранить смещение текста.".into())
                            }
                        }
                    }
                });
            });
        }
    });
    window.on_select_lyric_version({
        let actions = lyric_version_actions.clone();
        move |id| actions.select(id.to_string())
    });
    let category_library_context = library_context.clone();
    let navigation = std::rc::Rc::new(std::cell::RefCell::new(NavigationHistory::new()));
    window.on_library_category_requested({
        let weak = weak.clone();
        let navigation = navigation.clone();
        let history_active = history_page_active.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let state = library_feed_state.clone();
        let network_loading = library_feed_loading.clone();
        let local_active = local_page_active.clone();
        let local_filters = local_filters.clone();
        let local_loaded = local_loaded.clone();
        let local_loading = local_loading.clone();
        let local_music = local_music.clone();
        let runtime = runtime.handle().clone();
        move |category| {
            let category = category.to_string();
            if !["playlists", "albums", "songs", "local"].contains(&category.as_str()) {
                return;
            }
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            *catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            if let Some(ui) = weak.upgrade() {
                ui.set_active_page("Медиатека".into());
                ui.set_library_category(category.clone().into());
                ui.set_library_has_more(false);
                navigation.borrow_mut().record(NavigationTarget::Library(category.clone()), &ui);
                ui.set_library_loading(true);
                history_active.store(false, Ordering::Release);
                ui.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                ui.set_feed_status(if category == "local" {
                    "Загружаем локальную коллекцию…".into()
                } else {
                    "Загружаем медиатеку YouTube Music…".into()
                });
            }
            if category == "local" {
                local_active.store(true, Ordering::Release);
                network_loading.store(false, Ordering::Release);
                local_loaded.store(0, Ordering::Release);
                local_loading.store(false, Ordering::Release);
                *local_filters
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = LocalFilters::default();
                if let Some(ui) = weak.upgrade() {
                    ui.set_local_query("".into());
                    ui.set_library_artist("Все исполнители".into());
                    ui.set_library_album("Все альбомы".into());
                }
                {
                    let mut state = state
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.category = "local".into();
                    state.page = "Медиатека".into();
                    state.continuation = None;
                    state.loaded = 0;
                    state.collection = None;
                }
                show_local_page(LocalPageRequest {
                    weak: weak.clone(),
                    request,
                    latest_request: latest.clone(),
                    catalog: catalog.clone(),
                    local_music: local_music.clone(),
                    filters: local_filters.clone(),
                    offset: 0,
                    append: false,
                    loaded: local_loaded.clone(),
                    loading: local_loading.clone(),
                    runtime: runtime.clone(),
                });
            } else {
                local_active.store(false, Ordering::Release);
                network_loading.store(true, Ordering::Release);
                load_library_category(category_library_context.clone(), category, request);
            }
        }
    });
    let collection_library_context = library_context.clone();
    window.on_open_collection_requested({
        let history = browse_history.clone();
        let feed_state = catalog_feed_state.clone();
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let state = library_feed_state.clone();
        let network_loading = library_feed_loading.clone();
        let local_active = local_page_active.clone();
        let latest_playlist_search = latest_playlist_search.clone();
        let playlist_search_catalog = playlist_search_catalog.clone();
        let runtime = runtime.handle().clone();
        move |key| {
            latest_playlist_search.fetch_add(1, Ordering::AcqRel);
            *playlist_search_catalog
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
            local_active.store(false, Ordering::Release);
            let key = key.to_string();
            let item = catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .cloned();
            let Some(item) = item.filter(item_has_browse_endpoint) else {
                set_status(weak.clone(), "Эта подборка устарела. Обнови медиатеку.");
                return;
            };
            if let Some(ui) = weak.upgrade() {
                let rows = {
                    let catalog = catalog.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                    ui.get_tracks()
                        .iter()
                        .map(|track| {
                            let item = catalog.get(track.id.as_str()).cloned();
                            (track, item)
                        })
                        .collect()
                };
                let mut history = history
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                history.retain(|entry| entry.account == api.session_generation());
                if history.len() >= 4 {
                    history.remove(0);
                }
                history.push(BrowseSnapshot {
                    account: api.session_generation(),
                    page: ui.get_active_page().to_string(),
                    rows,
                    library: state
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone(),
                    feed: feed_state
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone(),
                    title: ui.get_collection_title().to_string(),
                    status: ui.get_feed_status().to_string(),
                    query: ui.get_search_query().to_string(),
                    scroll: ui.get_tracks_scroll_y(),
                });
            }
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let category = {
                let mut state = state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.page = "Подборка".into();
                state.continuation = None;
                state.loaded = 0;
                state.collection = None;
                state.category.clone()
            };
            network_loading.store(true, Ordering::Release);
            if let Some(ui) = weak.upgrade() {
                ui.set_active_page("Подборка".into());
                ui.set_can_go_back(true);
                ui.set_collection_title(item.title.clone().into());
                ui.set_collection_save_available(false);
                ui.set_collection_save_busy(false);
                ui.set_collection_save_status("".into());
                ui.set_collection_editable(false);
                ui.set_collection_edit_open(false);
                ui.set_collection_edit_busy(false);
                ui.set_collection_edit_status("".into());
                ui.set_collection_delete_confirm(false);
                ui.set_collection_delete_busy(false);
                ui.set_collection_delete_status("".into());
                ui.set_playlist_add_open(false);
                ui.set_playlist_add_busy(false);
                ui.set_playlist_add_results(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                ui.set_playlist_add_status("".into());
                ui.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                ui.set_library_has_more(false);
                ui.set_library_loading(true);
                ui.set_feed_status("Загружаем подборку…".into());
            }
            let endpoint = item.endpoint.clone();
            let api = api.clone();
            let context = collection_library_context.clone();
            runtime.spawn(async move {
                let result = api.browse(endpoint).await;
                show_library_feed(context, request, category, "Подборка".into(), false, result);
            });
        }
    });
    window.on_back_from_collection({
        let history = browse_history.clone();
        let navigation = navigation.clone();
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let playlist_search = latest_playlist_search.clone();
        let catalog = catalog.clone();
        let library = library_feed_state.clone();
        let feed = catalog_feed_state.clone();
        let loading = library_feed_loading.clone();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let previous = history
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pop();
            let Some(mut previous) =
                previous.filter(|entry| entry.account == api.session_generation())
            else {
                ui.set_active_page("Главная".into());
                ui.invoke_navigate("Главная".into());
                return;
            };
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            playlist_search.fetch_add(1, Ordering::AcqRel);
            let collection = previous.library.collection.clone();
            let library_more = previous.library.continuation.is_some();
            let feed_more = previous.feed.continuation.is_some();
            let category = previous.library.category.clone();
            previous.feed.request = request;
            let mut items = HashMap::new();
            let tracks = previous
                .rows
                .into_iter()
                .enumerate()
                .map(|(index, (mut track, item))| {
                    let key = if matches!(previous.page.as_str(), "Подборка" | "Медиатека") {
                        format!("library-{request}:{index}")
                    } else {
                        format!("{request}:{index}")
                    };
                    if let Some(item) = item {
                        items.insert(key.clone(), item);
                    }
                    track.id = key.into();
                    track
                })
                .collect::<Vec<_>>();
            *catalog.write().unwrap_or_else(std::sync::PoisonError::into_inner) = items;
            *library
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = previous.library;
            *feed
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = previous.feed;
            loading.store(false, Ordering::Release);
            ui.set_active_page(previous.page.into());
            navigation.borrow().update_buttons(&ui);
            ui.set_collection_title(previous.title.into());
            ui.set_feed_status(previous.status.into());
            ui.set_search_query(previous.query.into());
            ui.set_library_category(category.into());
            ui.set_library_has_more(library_more);
            ui.set_library_loading(false);
            ui.set_catalog_has_more(feed_more);
            ui.set_catalog_loading(false);
            ui.set_collection_editable(collection.as_ref().is_some_and(|value| value.editable));
            ui.set_collection_save_available(collection.is_some());
            ui.set_collection_saved(
                collection
                    .as_ref()
                    .is_some_and(|value| value.saved == Some(true)),
            );
            ui.set_collection_save_busy(false);
            ui.set_collection_save_status("".into());
            if let Some(collection) = collection {
                ui.set_collection_description_input(collection.description.into());
                ui.set_collection_privacy_input(
                    match collection.privacy.as_str() {
                        "PUBLIC" => "Публичный",
                        "UNLISTED" => "Доступ по ссылке",
                        _ => "Приватный",
                    }
                    .into(),
                );
            }
            ui.set_collection_edit_open(false);
            ui.set_collection_edit_busy(false);
            ui.set_collection_delete_confirm(false);
            ui.set_collection_delete_busy(false);
            ui.set_playlist_add_open(false);
            ui.set_tracks(ModelRc::new(VecModel::from(tracks)));
            ui.set_tracks_scroll_y(previous.scroll);
            ui.invoke_local_artwork_visible_range_requested();
        }
    });
    window.on_toggle_collection_save({
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let state = library_feed_state.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_active_page() != "Подборка"
                || ui.get_collection_save_busy()
                || !ui.get_account_session_authenticated()
                || ui.get_account_session_busy()
            {
                return;
            }
            let Some(collection) = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .clone()
            else {
                return;
            };
            let saved = collection.saved != Some(true);
            let request = latest.load(Ordering::Acquire);
            let account = api.session_generation();
            ui.set_collection_save_busy(true);
            ui.set_collection_save_status("".into());
            let (weak, api, latest, state) =
                (weak.clone(), api.clone(), latest.clone(), state.clone());
            runtime.spawn(async move {
                let result = api
                    .save_collection_for_generation(collection.browse_id.clone(), saved, account)
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request
                        || api.session_generation() != account
                    {
                        return;
                    }
                    let mut state = state
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let Some(current) = state
                        .collection
                        .as_mut()
                        .filter(|value| value.browse_id == collection.browse_id)
                    else {
                        return;
                    };
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    if ui.get_active_page() != "Подборка" {
                        return;
                    }
                    ui.set_collection_save_busy(false);
                    if result.is_ok() {
                        current.saved = Some(saved);
                        ui.set_collection_saved(saved);
                        ui.set_collection_save_status(
                            if saved {
                                "Добавлено в медиатеку"
                            } else {
                                "Убрано из медиатеки"
                            }
                            .into(),
                        );
                    } else {
                        ui.set_collection_save_status(
                            "Не удалось изменить медиатеку. Попробуй ещё раз.".into(),
                        );
                    }
                });
            });
        }
    });
    window.on_save_playlist_details_requested({
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let state = library_feed_state.clone();
        let runtime = runtime.handle().clone();
        move |title, description, privacy| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_collection_edit_busy() {
                return;
            }
            if !ui.get_account_session_authenticated() {
                ui.set_collection_edit_status(
                    "Сначала подключи YouTube Music в настройках.".into(),
                );
                return;
            }
            let Some(collection) = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .clone()
                .filter(|collection| collection.editable)
            else {
                ui.set_collection_edit_status(
                    "Не удалось подтвердить права на этот плейлист. Обнови его страницу.".into(),
                );
                return;
            };
            let request = latest.load(Ordering::Acquire);
            if request == 0 || ui.get_active_page() != "Подборка" {
                return;
            }
            let privacy = match privacy.as_str() {
                "Доступ по ссылке" => "UNLISTED",
                "Публичный" => "PUBLIC",
                _ => "PRIVATE",
            }
            .to_owned();
            let privacy_state = privacy.clone();
            let session_generation = api.session_generation();
            ui.set_collection_edit_busy(true);
            ui.set_collection_edit_status("Сохраняем изменения…".into());
            let api = api.clone();
            let state = state.clone();
            let weak = weak.clone();
            let latest = latest.clone();
            runtime.spawn(async move {
                let result = api
                    .playlist_change_for_generation(
                        PlaylistChange::Update {
                            playlist_id: collection.playlist_id.clone(),
                            title: title.to_string(),
                            description: description.to_string(),
                            privacy,
                        },
                        session_generation,
                    )
                    .await;
                let title = title.to_string();
                let description = description.to_string();
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    let Some(ui) = weak
                        .upgrade()
                        .filter(|ui| ui.get_active_page() == "Подборка")
                    else {
                        return;
                    };
                    ui.set_collection_edit_busy(false);
                    match result {
                        Ok(None) => {
                            let mut state = state
                                .write()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if let Some(current) = state
                                .collection
                                .as_mut()
                                .filter(|current| current.playlist_id == collection.playlist_id)
                            {
                                current.description = description.clone();
                                current.privacy = privacy_state;
                            }
                            drop(state);
                            ui.set_collection_title(title.trim().into());
                            ui.set_collection_description_input(description.into());
                            ui.set_collection_edit_status("Изменения сохранены.".into());
                            ui.set_collection_edit_open(false);
                        }
                        Ok(Some(_)) => ui
                            .set_collection_edit_status("YouTube вернул неожиданный ответ.".into()),
                        Err(error) => ui.set_collection_edit_status(error.into()),
                    }
                });
            });
        }
    });
    window.on_delete_playlist_requested({
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let state = library_feed_state.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_collection_delete_confirm()
                || ui.get_collection_delete_busy()
                || ui.get_collection_edit_busy()
                || ui.get_active_page() != "Подборка"
            {
                return;
            }
            if !ui.get_account_session_authenticated() {
                ui.set_collection_delete_status(
                    "Сначала подключи YouTube Music в настройках.".into(),
                );
                return;
            }
            let Some(collection) = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .clone()
                .filter(|collection| collection.editable)
            else {
                ui.set_collection_delete_status(
                    "Можно удалить только собственный плейлист.".into(),
                );
                return;
            };
            let request = latest.load(Ordering::Acquire);
            if request == 0 {
                return;
            }
            let session_generation = api.session_generation();
            ui.set_collection_delete_busy(true);
            ui.set_collection_edit_busy(true);
            ui.set_collection_delete_status("Удаляем плейлист…".into());
            let api = api.clone();
            let latest = latest.clone();
            let state = state.clone();
            let weak = weak.clone();
            runtime.spawn(async move {
                let result = api
                    .playlist_change_for_generation(
                        PlaylistChange::Delete {
                            playlist_id: collection.playlist_id.clone(),
                        },
                        session_generation,
                    )
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    let Some(ui) = weak
                        .upgrade()
                        .filter(|ui| ui.get_active_page() == "Подборка")
                    else {
                        return;
                    };
                    ui.set_collection_delete_busy(false);
                    ui.set_collection_edit_busy(false);
                    match result {
                        Ok(None) => {
                            let category = {
                                let mut state = state
                                    .write()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if !state.collection.as_ref().is_some_and(|current| {
                                    current.editable
                                        && current.playlist_id == collection.playlist_id
                                }) {
                                    return;
                                }
                                state.collection = None;
                                state.category.clone()
                            };
                            ui.set_collection_delete_confirm(false);
                            ui.set_collection_editable(false);
                            ui.set_active_page("Медиатека".into());
                            ui.set_feed_status("Плейлист удалён. Обновляем медиатеку…".into());
                            ui.invoke_library_category_requested(category.into());
                        }
                        Ok(Some(_)) => ui.set_collection_delete_status(
                            "YouTube вернул неожиданный ответ.".into(),
                        ),
                        Err(error) => ui.set_collection_delete_status(error.into()),
                    }
                });
            });
        }
    });
    window.on_playlist_entry_change_requested({
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let state = library_feed_state.clone();
        let catalog = catalog.clone();
        let runtime = runtime.handle().clone();
        let refresh_context = library_context.clone();
        move |operation, row_key, before_key| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_collection_edit_busy() {
                return;
            }
            if !ui.get_account_session_authenticated() || ui.get_active_page() != "Подборка"
            {
                return;
            }
            let request = latest.load(Ordering::Acquire);
            let prefix = format!("library-{request}:");
            if request == 0
                || !row_key.as_str().starts_with(&prefix)
                || (!before_key.is_empty() && !before_key.as_str().starts_with(&prefix))
            {
                ui.set_collection_edit_status(
                    "Строка устарела. Обнови плейлист перед изменением.".into(),
                );
                return;
            }
            let Some(collection) = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .clone()
                .filter(|collection| collection.editable)
            else {
                ui.set_collection_edit_status("Можно менять только собственный плейлист.".into());
                return;
            };
            let rows = catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(item) = rows
                .get(row_key.as_str())
                .cloned()
                .filter(|item| item.kind == "song" && item.source.as_deref() != Some("local"))
            else {
                ui.set_collection_edit_status(
                    "Трек устарел или не поддерживает изменение плейлиста.".into(),
                );
                return;
            };
            let Some(set_video_id) = item.set_video_id.clone() else {
                ui.set_collection_edit_status(
                    "YouTube не вернул идентификатор этой позиции плейлиста.".into(),
                );
                return;
            };
            let change = match operation.as_str() {
                "remove" => PlaylistChange::Remove {
                    playlist_id: collection.playlist_id.clone(),
                    video_id: item.id,
                    set_video_id,
                },
                "move" => {
                    let before = if before_key.is_empty() {
                        None
                    } else {
                        let Some(target) = rows.get(before_key.as_str()).filter(|target| {
                            target.kind == "song" && target.source.as_deref() != Some("local")
                        }) else {
                            ui.set_collection_edit_status(
                                "Позиция назначения устарела. Обнови плейлист.".into(),
                            );
                            return;
                        };
                        let Some(target_id) = target.set_video_id.clone() else {
                            ui.set_collection_edit_status(
                                "YouTube не вернул идентификатор позиции назначения.".into(),
                            );
                            return;
                        };
                        Some(target_id)
                    };
                    PlaylistChange::Move {
                        playlist_id: collection.playlist_id.clone(),
                        set_video_id,
                        before,
                    }
                }
                _ => {
                    ui.set_collection_edit_status(
                        "Неизвестная команда изменения плейлиста.".into(),
                    );
                    return;
                }
            };
            drop(rows);
            let session_generation = api.session_generation();
            ui.set_collection_edit_busy(true);
            ui.set_collection_edit_status("Сохраняем порядок плейлиста…".into());
            let api = api.clone();
            let latest = latest.clone();
            let weak = weak.clone();
            let runtime = runtime.clone();
            let refresh_context = refresh_context.clone();
            runtime.clone().spawn(async move {
                let result = api
                    .playlist_change_for_generation(change, session_generation)
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    let Some(ui) = weak
                        .upgrade()
                        .filter(|ui| ui.get_active_page() == "Подборка")
                    else {
                        return;
                    };
                    ui.set_collection_edit_busy(false);
                    match result {
                        Ok(None) => {
                            refresh_collection_feed(
                                refresh_context.clone(),
                                &ui,
                                collection,
                                "Плейлист изменён. Обновляем список…",
                            );
                        }
                        Ok(Some(_)) => ui
                            .set_collection_edit_status("YouTube вернул неожиданный ответ.".into()),
                        Err(error) => ui.set_collection_edit_status(error.into()),
                    }
                });
            });
        }
    });
    window.on_search_playlist_tracks_requested({
        let weak = weak.clone();
        let api = api.clone();
        let collection_request = latest_request.clone();
        let search_request = latest_playlist_search.clone();
        let state = library_feed_state.clone();
        let search_catalog = playlist_search_catalog.clone();
        let runtime = runtime.handle().clone();
        move |query| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_playlist_add_busy()
                || !ui.get_playlist_add_open()
                || ui.get_active_page() != "Подборка"
            {
                return;
            }
            if !ui.get_account_session_authenticated() {
                ui.set_playlist_add_status("Сначала подключи YouTube Music в настройках.".into());
                return;
            }
            if !state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .as_ref()
                .is_some_and(|collection| collection.editable)
            {
                ui.set_playlist_add_status(
                    "Добавлять треки можно только в собственный плейлист.".into(),
                );
                return;
            }
            let query = query.trim().to_string();
            if query.is_empty() || query.chars().count() > 200 {
                ui.set_playlist_add_status("Введи запрос длиной от 1 до 200 символов.".into());
                return;
            }
            let collection_generation = collection_request.load(Ordering::Acquire);
            let request = search_request.fetch_add(1, Ordering::AcqRel) + 1;
            let session_generation = api.session_generation();
            ui.set_playlist_add_busy(true);
            ui.set_playlist_add_status("Ищем треки…".into());
            ui.set_playlist_add_results(ModelRc::new(VecModel::from(Vec::<Track>::new())));
            let api = api.clone();
            let weak = weak.clone();
            let collection_request = collection_request.clone();
            let search_request = search_request.clone();
            let search_catalog = search_catalog.clone();
            runtime.spawn(async move {
                let result = api.search(query).await;
                if api.session_generation() != session_generation
                    || collection_request.load(Ordering::Acquire) != collection_generation
                    || search_request.load(Ordering::Acquire) != request
                {
                    return;
                }
                let (rows, error) = match result {
                    Ok(feed) => (
                        playlist_search_rows(
                            feed.sections.into_iter().flat_map(|section| section.items),
                            request,
                        ),
                        None,
                    ),
                    Err(_) => (
                        Vec::new(),
                        Some("Не удалось выполнить поиск. Проверь подключение."),
                    ),
                };
                let tracks = rows
                    .iter()
                    .map(|(key, item)| native_track(item, key.clone()))
                    .collect::<Vec<_>>();
                let count = tracks.len();
                let _ = slint::invoke_from_event_loop(move || {
                    if collection_request.load(Ordering::Acquire) != collection_generation
                        || search_request.load(Ordering::Acquire) != request
                    {
                        return;
                    }
                    let Some(ui) = weak.upgrade().filter(|ui| {
                        ui.get_active_page() == "Подборка" && ui.get_playlist_add_open()
                    }) else {
                        return;
                    };
                    *search_catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        rows.into_iter().collect();
                    ui.set_playlist_add_busy(false);
                    ui.set_playlist_add_results(ModelRc::new(VecModel::from(tracks)));
                    ui.set_playlist_add_status(
                        error
                            .map_or_else(|| format!("Найдено треков: {count}"), str::to_owned)
                            .into(),
                    );
                });
            });
        }
    });
    window.on_add_playlist_track_requested({
        let weak = weak.clone();
        let api = api.clone();
        let collection_request = latest_request.clone();
        let search_request = latest_playlist_search.clone();
        let state = library_feed_state.clone();
        let search_catalog = playlist_search_catalog.clone();
        let runtime = runtime.handle().clone();
        let refresh_context = library_context.clone();
        move |row_key| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_playlist_add_busy()
                || !ui.get_playlist_add_open()
                || ui.get_active_page() != "Подборка"
            {
                return;
            }
            if !ui.get_account_session_authenticated() {
                ui.set_playlist_add_status("Сначала подключи YouTube Music в настройках.".into());
                return;
            }
            let collection_generation = collection_request.load(Ordering::Acquire);
            let search_generation = search_request.load(Ordering::Acquire);
            let prefix = format!("playlist-add-{search_generation}:");
            if !row_key.as_str().starts_with(&prefix) {
                ui.set_playlist_add_status("Результат поиска устарел. Повтори поиск.".into());
                return;
            }
            let Some(collection) = state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .collection
                .clone()
                .filter(|collection| collection.editable)
            else {
                ui.set_playlist_add_status("Можно менять только собственный плейлист.".into());
                return;
            };
            let Some(item) = search_catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(row_key.as_str())
                .cloned()
                .filter(|item| item.kind == "song" && item.source.as_deref() != Some("local"))
            else {
                ui.set_playlist_add_status(
                    "Результат поиска больше недоступен. Повтори поиск.".into(),
                );
                return;
            };
            let session_generation = api.session_generation();
            ui.set_playlist_add_busy(true);
            ui.set_playlist_add_status("Добавляем трек…".into());
            let api = api.clone();
            let collection_request = collection_request.clone();
            let search_request = search_request.clone();
            let weak = weak.clone();
            let runtime = runtime.clone();
            let refresh_context = refresh_context.clone();
            let search_catalog = search_catalog.clone();
            runtime.spawn(async move {
                let result = api
                    .playlist_change_for_generation(
                        PlaylistChange::Add {
                            playlist_id: collection.playlist_id.clone(),
                            video_id: item.id,
                        },
                        session_generation,
                    )
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if collection_request.load(Ordering::Acquire) != collection_generation
                        || search_request.load(Ordering::Acquire) != search_generation
                    {
                        return;
                    }
                    let Some(ui) = weak.upgrade().filter(|ui| {
                        ui.get_active_page() == "Подборка" && ui.get_playlist_add_open()
                    }) else {
                        return;
                    };
                    ui.set_playlist_add_busy(false);
                    match result {
                        Ok(None) => {
                            search_request.fetch_add(1, Ordering::AcqRel);
                            *search_catalog
                                .write()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                HashMap::new();
                            ui.set_playlist_add_status("Трек добавлен. Обновляем плейлист…".into());
                            refresh_collection_feed(
                                refresh_context.clone(),
                                &ui,
                                collection,
                                "Трек добавлен. Обновляем плейлист…",
                            );
                        }
                        Ok(Some(_)) => {
                            ui.set_playlist_add_status("YouTube вернул неожиданный ответ.".into())
                        }
                        Err(error) => ui.set_playlist_add_status(error.into()),
                    }
                });
            });
        }
    });
    let wallpaper_theme_state = Arc::new(RwLock::new(None::<Theme>));
    if initial_preferences.follow_wallpaper {
        if let Ok(path) = neisora_core::wallpaper::current_path() {
            if let Ok(theme) = runtime.block_on(appearance.wallpaper_theme(path)) {
                *wallpaper_theme_state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(theme);
            }
        }
    }
    apply_shared_appearance(&window, &initial_preferences, &wallpaper_theme_state);
    if let Ok(mut changes) = neisora_core::wallpaper::watch_changes() {
        let appearance = appearance.clone();
        let wallpaper_theme_state = wallpaper_theme_state.clone();
        let wallpaper_latest = Arc::new(AtomicU64::new(0));
        let weak = weak.clone();
        runtime.spawn(async move {
            while changes.changed().await.is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                let request = wallpaper_latest.fetch_add(1, Ordering::AcqRel) + 1;
                let preferences = appearance.preferences.lock().await.clone();
                if !preferences.follow_wallpaper {
                    continue;
                }
                let theme = match neisora_core::wallpaper::current_path() {
                    Ok(path) => appearance.wallpaper_theme(path).await.ok(),
                    Err(_) => None,
                };
                if wallpaper_latest.load(Ordering::Acquire) != request {
                    continue;
                }
                let preferences = appearance.preferences.lock().await.clone();
                if !preferences.follow_wallpaper {
                    continue;
                }
                *wallpaper_theme_state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = theme.clone();
                let wallpaper_theme_state = wallpaper_theme_state.clone();
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() {
                        apply_shared_appearance(&window, &preferences, &wallpaper_theme_state);
                    }
                });
            }
        });
    }
    apply_sleep_timer(&window, &runtime.block_on(sleep_timer.snapshot()));
    refresh_queue_view(weak.clone(), queue_owner.clone());
    if let Some(saved) = restored.as_ref() {
        let snapshot = queue_owner.snapshot();
        if let Some(queue) = snapshot.queue {
            if let Some(track) = queue.items.get(snapshot.index) {
                window.set_current_title(track.title.clone().into());
                window.set_current_artist_short(track.subtitle.split('•').next().unwrap_or_default().trim().into());
                window.set_current_artist(track.subtitle.clone().into());
                window.set_current_track_id(track.id.clone().into());
                window.set_current_track_shareable(track.source.as_deref() != Some("local"));
                let track = track.clone();
                let owner = queue_owner.clone();
                let local = local_music.clone();
                let remote = remote_artwork.clone();
                let weak = weak.clone();
                runtime.spawn(async move {
                    let path = load_player_artwork(&track, &local, &remote).await;
                    if let Some(path) = path {
                        let _ = slint::invoke_from_event_loop(move || {
                            if owner.snapshot().playback_generation != snapshot.playback_generation {
                                return;
                            }
                            if let Some(ui) = weak.upgrade() {
                                if ui.get_current_track_id().as_str() == track.id {
                                    if let Ok(image) = slint::Image::load_from_path(&path) {
                                        ui.set_current_cover(image);
                                        ui.set_current_cover_available(true);
                                    }
                                }
                            }
                        });
                    }
                });
                window.set_position(saved.position as f32);
                window.set_duration(saved.duration as f32);
                window.set_feed_status(if saved.partial {
                    "Восстановлена часть очереди. Нажми ▶, чтобы продолжить.".into()
                } else {
                    "Очередь восстановлена. Нажми ▶, чтобы продолжить.".into()
                });
            }
        }
    }
    let choose_appearance = appearance.clone();
    let appearance_gate = Arc::new(tokio::sync::Mutex::new(()));
    let appearance_latest = Arc::new(AtomicU64::new(0));
    let appearance_runtime = runtime.handle().clone();
    window.on_choose_theme({
        let weak = weak.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let gate = appearance_gate.clone();
        let latest = appearance_latest.clone();
        let runtime = appearance_runtime.clone();
        move |theme_id| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let appearance = choose_appearance.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            let weak = weak.clone();
            let wallpaper_state = wallpaper_state.clone();
            runtime.spawn(async move {
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let mut preferences = appearance.preferences.lock().await.clone();
                let Some(theme) = available_themes(&preferences)
                    .into_iter()
                    .find(|theme| theme.id == theme_id.as_str())
                else {
                    set_status(weak, "Неизвестная цветовая тема.");
                    return;
                };
                preferences.selected = theme.id;
                preferences.follow_wallpaper = false;
                if appearance.save(preferences.clone()).await.is_err() {
                    set_status(weak, "Не удалось сохранить цветовую тему.");
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        *wallpaper_state
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                        apply_shared_appearance(&window, &preferences, &wallpaper_state);
                        window.set_feed_status("Цветовая тема сохранена.".into());
                    }
                });
            });
        }
    });
    window.on_change_follow_wallpaper({
        let weak = weak.clone();
        let appearance = appearance.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let gate = appearance_gate.clone();
        let latest = appearance_latest.clone();
        let runtime = appearance_runtime.clone();
        move |enabled| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let weak = weak.clone();
            let appearance = appearance.clone();
            let wallpaper_state = wallpaper_state.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            runtime.spawn(async move {
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let theme = if enabled {
                    match neisora_core::wallpaper::current_path() {
                        Ok(path) => match appearance.wallpaper_theme(path).await {
                            Ok(theme) => Some(theme),
                            Err(error) => {
                                set_status(weak, error);
                                return;
                            }
                        },
                        Err(error) => {
                            set_status(weak, error);
                            return;
                        }
                    }
                } else {
                    None
                };
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let mut preferences = appearance.preferences.lock().await.clone();
                preferences.follow_wallpaper = enabled;
                if let Err(error) = appearance.save(preferences.clone()).await {
                    set_status(weak, error);
                    return;
                }
                *wallpaper_state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = theme;
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        apply_shared_appearance(&window, &preferences, &wallpaper_state);
                    }
                });
            });
        }
    });
    window.on_create_theme({
        let weak = weak.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let appearance = appearance.clone();
        let gate = appearance_gate.clone();
        let latest = appearance_latest.clone();
        let runtime = appearance_runtime.clone();
        move |name, accent, background, surface, text| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let weak = weak.clone();
            let appearance = appearance.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            let wallpaper_state = wallpaper_state.clone();
            runtime.spawn(async move {
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let mut preferences = appearance.preferences.lock().await.clone();
                if preferences.custom.len() >= 40 {
                    let _ = slint::invoke_from_event_loop(move || {
                        if latest.load(Ordering::Acquire) == request {
                            if let Some(window) = weak.upgrade() {
                                window.set_feed_status("Удалите одну из 40 пользовательских тем, чтобы добавить новую.".into());
                            }
                        }
                    });
                    return;
                }
                let name = name.trim();
                let created_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let theme = Theme {
                    id: format!("custom-{created_at}-{request}"),
                    name: if name.is_empty() { "Моя палитра".into() } else { name.chars().take(100).collect() },
                    accent: accent.trim().into(),
                    background: background.trim().into(),
                    surface: surface.trim().into(),
                    text: text.trim().into(),
                };
                if preferences.custom.iter().any(|old| old.id == theme.id) {
                    return;
                }
                preferences.selected = theme.id.clone();
                preferences.follow_wallpaper = false;
                preferences.custom.push(theme);
                if let Err(error) = appearance.save(preferences.clone()).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        if latest.load(Ordering::Acquire) == request {
                            if let Some(window) = weak.upgrade() {
                                window.set_feed_status(error.into());
                            }
                        }
                    });
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        apply_shared_appearance(&window, &preferences, &wallpaper_state);
                        window.set_feed_status("Пользовательская палитра сохранена и применена.".into());
                    }
                });
            });
        }
    });
    window.on_delete_theme({
        let weak = weak.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let appearance = appearance.clone();
        let gate = appearance_gate.clone();
        let latest = appearance_latest.clone();
        let runtime = appearance_runtime.clone();
        move |theme_id| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let weak = weak.clone();
            let appearance = appearance.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            let wallpaper_state = wallpaper_state.clone();
            runtime.spawn(async move {
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let mut preferences = appearance.preferences.lock().await.clone();
                let old_len = preferences.custom.len();
                preferences
                    .custom
                    .retain(|theme| theme.id != theme_id.as_str());
                if preferences.custom.len() == old_len {
                    return;
                }
                if preferences.selected == theme_id.as_str() {
                    preferences.selected = "violet".into();
                }
                if let Err(error) = appearance.save(preferences.clone()).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        if latest.load(Ordering::Acquire) == request {
                            if let Some(window) = weak.upgrade() {
                                window.set_feed_status(error.into());
                            }
                        }
                    });
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        apply_shared_appearance(&window, &preferences, &wallpaper_state);
                        window.set_feed_status("Пользовательская палитра удалена.".into());
                    }
                });
            });
        }
    });
    window.on_change_interface_style({
        let weak = weak.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let appearance = appearance.clone();
        let gate = appearance_gate.clone();
        let latest = appearance_latest.clone();
        let runtime = appearance_runtime.clone();
        move |style| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let style = style.to_string();
            if !["classic", "frosted"].contains(&style.as_str()) {
                set_status(weak.clone(), "Неизвестный стиль интерфейса.");
                return;
            }
            let weak = weak.clone();
            let appearance = appearance.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            let wallpaper_state = wallpaper_state.clone();
            runtime.spawn(async move {
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let previous = appearance.preferences.lock().await.clone();
                let mut preferences = previous.clone();
                preferences.interface_style = style;
                if let Err(error) = appearance.save(preferences.clone()).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        if latest.load(Ordering::Acquire) == request {
                            if let Some(window) = weak.upgrade() {
                                apply_shared_appearance(&window, &previous, &wallpaper_state);
                                window.set_feed_status(error.into());
                            }
                        }
                    });
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if let Some(window) = weak.upgrade() {
                        apply_shared_appearance(&window, &preferences, &wallpaper_state);
                        window.set_feed_status("Стиль интерфейса сохранён.".into());
                    }
                });
            });
        }
    });
    let visualizer_latest = Arc::new(AtomicU64::new(0));
    window.on_change_visualizer({
        let weak = weak.clone();
        let wallpaper_state = wallpaper_theme_state.clone();
        let appearance = appearance.clone();
        let player = player.clone();
        let gate = appearance_gate.clone();
        let latest = visualizer_latest.clone();
        let runtime = appearance_runtime.clone();
        move |mode, intensity, speed| {
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let mode = mode.to_string();
            if !["off", "ribbon", "rings", "waves"].contains(&mode.as_str())
                || !intensity.is_finite()
                || !(0.0..=1.0).contains(&intensity)
                || !speed.is_finite()
                || !(0.5..=2.0).contains(&speed)
            {
                set_status(weak.clone(), "Некорректные настройки визуализатора.");
                return;
            }
            let weak = weak.clone();
            let appearance = appearance.clone();
            let player = player.clone();
            let gate = gate.clone();
            let latest = latest.clone();
            let wallpaper_state = wallpaper_state.clone();
            runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(160)).await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) != request {
                    return;
                }
                let previous = appearance.preferences.lock().await.clone();
                let previous_enabled = previous.visualizer.mode != "off";
                let mut preferences = previous.clone();
                preferences.visualizer.mode = mode;
                preferences.visualizer.intensity = intensity as f64;
                preferences.visualizer.speed = speed as f64;
                let enabled = preferences.visualizer.mode != "off";
                if let Err(error) = player.set_visualizer(enabled).await {
                    if latest.load(Ordering::Acquire) == request {
                        let _ = slint::invoke_from_event_loop(move || {
                            if latest.load(Ordering::Acquire) == request {
                                if let Some(window) = weak.upgrade() {
                                    apply_shared_appearance(&window, &previous, &wallpaper_state);
                                    window.set_feed_status(error.into());
                                }
                            }
                        });
                    }
                    return;
                }
                if let Err(error) = appearance.save(preferences).await {
                    let _ = player.set_visualizer(previous_enabled).await;
                    if latest.load(Ordering::Acquire) == request {
                        let _ = slint::invoke_from_event_loop(move || {
                            if latest.load(Ordering::Acquire) == request {
                                if let Some(window) = weak.upgrade() {
                                    apply_shared_appearance(&window, &previous, &wallpaper_state);
                                    window.set_feed_status(error.into());
                                }
                            }
                        });
                    }
                }
            });
        }
    });
    let audio_output_requests = Arc::new(AtomicU64::new(0));
    let audio_output_player = player.clone();
    let audio_output_runtime = runtime.handle().clone();
    window.on_refresh_audio_outputs({
        let weak = weak.clone();
        let requests = audio_output_requests.clone();
        move || {
            let request = requests.fetch_add(1, Ordering::AcqRel) + 1;
            let requests = requests.clone();
            let player = audio_output_player.clone();
            let weak = weak.clone();
            audio_output_runtime.spawn(async move {
                if let Err(error) = player.audio_outputs().await {
                    if requests.load(Ordering::Acquire) == request {
                        eprintln!("native preview audio output refresh failed: {error}");
                        set_audio_output_status(weak, "Не удалось обновить список аудиовыходов.");
                    }
                }
            });
        }
    });
    let audio_output_player = player.clone();
    let audio_output_runtime = runtime.handle().clone();
    window.on_choose_audio_output({
        let weak = weak.clone();
        let requests = audio_output_requests.clone();
        move |name| {
            let request = requests.fetch_add(1, Ordering::AcqRel) + 1;
            let requests = requests.clone();
            let player = audio_output_player.clone();
            let weak = weak.clone();
            audio_output_runtime.spawn(async move {
                if let Err(error) = player.set_audio_output(name.to_string()).await {
                    if requests.load(Ordering::Acquire) == request {
                        eprintln!("native preview audio output selection failed: {error}");
                        set_audio_output_status(weak, "Не удалось переключить аудиовыход.");
                    }
                }
            });
        }
    });
    let sleep_timer_requests = Arc::new(AtomicU64::new(0));
    let sleep_timer_runtime = runtime.handle().clone();
    window.on_set_sleep_timer({
        let weak = weak.clone();
        let sleep_timer = sleep_timer.clone();
        let requests = sleep_timer_requests.clone();
        move |mode, minutes| {
            let request_id = requests.fetch_add(1, Ordering::AcqRel) + 1;
            let request = match mode.as_str() {
                "off" => Some(neisora_player::sleep_timer::Request::Off {}),
                "track" => Some(neisora_player::sleep_timer::Request::Track {}),
                "minutes" => u32::try_from(minutes)
                    .ok()
                    .map(|minutes| neisora_player::sleep_timer::Request::Minutes { minutes }),
                _ => None,
            };
            let Some(request) = request else {
                set_sleep_timer_status(weak.clone(), "Некорректная настройка таймера сна.");
                return;
            };
            if let Some(ui) = weak.upgrade() {
                ui.set_sleep_dialog_busy(true);
            }
            let weak = weak.clone();
            let sleep_timer = sleep_timer.clone();
            let requests = requests.clone();
            sleep_timer_runtime.spawn(async move {
                match sleep_timer.set(request).await {
                    Ok(snapshot) if requests.load(Ordering::Acquire) == request_id => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if requests.load(Ordering::Acquire) != request_id {
                                return;
                            }
                            if let Some(window) = weak.upgrade() {
                                window.set_sleep_dialog_busy(false);
                                window.set_sleep_dialog_open(false);
                                apply_sleep_timer(&window, &snapshot);
                            }
                        });
                    }
                    Err(_) if requests.load(Ordering::Acquire) == request_id => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if requests.load(Ordering::Acquire) == request_id {
                                if let Some(ui) = weak.upgrade() {
                                    ui.set_sleep_dialog_busy(false);
                                    ui.set_sleep_timer_status("Не удалось включить таймер сна.".into());
                                }
                            }
                        });
                    }
                    _ => {}
                }
            });
        }
    });
    window.on_filter_history_requested({
        let weak = weak.clone();
        move |query| {
            let Some(ui) = weak.upgrade().filter(|ui| ui.get_active_page() == "История") else {
                return;
            };
            let query = query.trim().to_lowercase();
            let tracks = ui
                .get_history_tracks()
                .iter()
                .filter(|track| {
                    query.is_empty()
                        || format!("{} {}", track.title, track.artist).to_lowercase().contains(&query)
                })
                .collect::<Vec<_>>();
            ui.set_tracks_scroll_y(0.0);
            ui.set_local_covers(ModelRc::default());
            ui.set_tracks(ModelRc::new(VecModel::from(tracks)));
            ui.invoke_local_artwork_visible_range_requested();
        }
    });
    let clear_history_service = history.clone();
    let clear_history_runtime = runtime.handle().clone();
    let clear_history_latest = latest_request.clone();
    let clear_history_catalog = catalog.clone();
    let clear_history_active = history_page_active.clone();
    let clear_history_render = history_render_revision.clone();
    window.on_clear_history_requested({
        let weak = weak.clone();
        move || {
            if !clear_history_active.load(Ordering::Acquire) {
                return;
            }
            let request = clear_history_latest.fetch_add(1, Ordering::AcqRel) + 1;
            let latest = clear_history_latest.clone();
            let history = clear_history_service.clone();
            let catalog = clear_history_catalog.clone();
            let active = clear_history_active.clone();
            let latest_render = clear_history_render.clone();
            let weak = weak.clone();
            clear_history_runtime.spawn(async move {
                if history.clear().await.is_err() {
                    if latest.load(Ordering::Acquire) == request {
                        set_status(weak, "Не удалось очистить историю.");
                    }
                    return;
                }
                if active.load(Ordering::Acquire) && latest.load(Ordering::Acquire) == request {
                    let render = latest_render.fetch_add(1, Ordering::AcqRel) + 1;
                    show_history_page(HistoryPageRequest {
                        weak,
                        request,
                        latest_request: latest,
                        latest_render,
                        render,
                        catalog,
                        history,
                        runtime: tokio::runtime::Handle::current(),
                    });
                }
            });
        }
    });
    let home_feed_state = catalog_feed_state.clone();
    let home_api = api.clone();
    let home_runtime = runtime.handle().clone();
    let home_requests = latest_request.clone();
    let home_catalog = catalog.clone();
    let home_library_context = library_context.clone();
    window.on_navigation_back_requested({
        let weak = weak.clone();
        let navigation = navigation.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return; };
            if ui.get_active_page() == "Подборка" {
                ui.invoke_back_from_collection();
                return;
            }
            let target = navigation.borrow_mut().step(-1);
            if let Some(target) = target {
                target.open(&ui);
            }
        }
    });
    window.on_navigation_forward_requested({
        let weak = weak.clone();
        let navigation = navigation.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return; };
            let target = navigation.borrow_mut().step(1);
            if let Some(target) = target {
                target.open(&ui);
            }
        }
    });
    window.on_navigate({
        let weak = weak.clone();
        let navigation = navigation.clone();
        let local_music = local_music.clone();
        let local_page_active = local_page_active.clone();
        let local_filters = local_filters.clone();
        let local_loaded = local_loaded.clone();
        let local_loading = local_loading.clone();
        let audio_output_requests = audio_output_requests.clone();
        let audio_output_player = player.clone();
        let audio_output_runtime = runtime.handle().clone();
        let history_page_active = history_page_active.clone();
        let history_render_revision = history_render_revision.clone();
        let history = history.clone();
        let library_context = home_library_context.clone();
        move |page| {
            if let Some(ui) = weak.upgrade() {
                navigation.borrow_mut().record(NavigationTarget::Page(page.to_string()), &ui);
            }
            let category = library_context
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .category
                .clone();
            local_page_active.store(
                page == "Медиатека" && category == "local",
                Ordering::Release,
            );
            history_page_active.store(page == "История", Ordering::Release);
            let request = home_requests.fetch_add(1, Ordering::AcqRel) + 1;
            if page == "Очередь" {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_local_artwork_visible_range_requested();
                }
                return;
            }
            if page != "История" {
                if let Some(ui) = weak.upgrade() {
                    ui.set_history_confirm_clear(false);
                }
            }
            if page == "Медиатека" {
                if category != "local" {
                    local_loaded.store(0, Ordering::Release);
                    local_loading.store(false, Ordering::Release);
                    library_context.loading.store(true, Ordering::Release);
                    *home_catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = HashMap::new();
                    if let Some(ui) = weak.upgrade() {
                        ui.set_library_category(category.clone().into());
                        ui.set_search_query("".into());
                        ui.set_feed_status("Загружаем медиатеку YouTube Music…".into());
                        ui.set_library_has_more(false);
                        ui.set_library_loading(true);
                        ui.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
                    }
                    load_library_category(library_context.clone(), category, request);
                    return;
                }
                library_context.loading.store(false, Ordering::Release);
                {
                    let mut state = library_context
                        .state
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.category = "local".into();
                    state.page = "Медиатека".into();
                    state.continuation = None;
                    state.loaded = 0;
                }
                local_loaded.store(0, Ordering::Release);
                local_loading.store(false, Ordering::Release);
                *local_filters
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = LocalFilters::default();
                if let Some(ui) = weak.upgrade() {
                    ui.set_library_category("local".into());
                    ui.set_local_query("".into());
                    ui.set_library_artist("Все исполнители".into());
                    ui.set_library_album("Все альбомы".into());
                    ui.set_feed_status("Загружаем локальную коллекцию…".into());
                    ui.set_library_has_more(false);
                    ui.set_library_loading(false);
                }
                show_local_page(LocalPageRequest {
                    weak: weak.clone(),
                    request,
                    latest_request: home_requests.clone(),
                    catalog: home_catalog.clone(),
                    local_music: local_music.clone(),
                    filters: local_filters.clone(),
                    offset: 0,
                    append: false,
                    loaded: local_loaded.clone(),
                    loading: local_loading.clone(),
                    runtime: home_runtime.clone(),
                });
                return;
            }
            if page == "История" {
                let render = history_render_revision.fetch_add(1, Ordering::AcqRel) + 1;
                if let Some(ui) = weak.upgrade() {
                    ui.set_feed_status("Загружаем историю прослушиваний…".into());
                    ui.set_history_confirm_clear(false);
                }
                show_history_page(HistoryPageRequest {
                    weak: weak.clone(),
                    request,
                    latest_request: home_requests.clone(),
                    latest_render: history_render_revision.clone(),
                    render,
                    catalog: home_catalog.clone(),
                    history: history.clone(),
                    runtime: home_runtime.clone(),
                });
                return;
            }
            if page == "Настройки" {
                if let Some(ui) = weak.upgrade() {
                    ui.set_audio_output_status("Загружаем аудиовыходы…".into());
                }
                let output_request = audio_output_requests.fetch_add(1, Ordering::AcqRel) + 1;
                let requests = audio_output_requests.clone();
                let player = audio_output_player.clone();
                let weak = weak.clone();
                audio_output_runtime.spawn(async move {
                    if player.audio_outputs().await.is_err()
                        && requests.load(Ordering::Acquire) == output_request
                    {
                        set_audio_output_status(weak, "Не удалось загрузить список аудиовыходов.");
                    }
                });
                return;
            }
            let browse_id = match page.as_str() {
                "Главная" => "FEmusic_home",
                "Обзор" => "FEmusic_explore",
                "Миксы" => "FEmusic_mixed_for_you",
                "Мне нравится" => "VLLM",
                _ => return,
            };
            if let Some(ui) = weak.upgrade() {
                ui.set_feed_status(
                    if page == "Главная" { "Загружаем подборки…" } else { "Загружаем музыку…" }.into(),
                );
                ui.set_catalog_has_more(false);
                ui.set_catalog_error(false);
                ui.set_catalog_loading(true);
                ui.set_tracks(ModelRc::default());
                ui.set_tracks_scroll_y(0.0);
            }
            let api = home_api.clone();
            let weak = weak.clone();
            let latest = home_requests.clone();
            let catalog = home_catalog.clone();
            let feed_state = home_feed_state.clone();
            home_runtime.spawn(async move {
                let result = api.browse(json!({"browseId":browse_id})).await;
                show_feed(weak, request, latest, catalog, feed_state, false, result);
            });
        }
    });

    let lyrics_request = LyricsRequest {
        weak: weak.clone(),
        latest: latest_lyrics_request.clone(),
        requested_generation: requested_lyrics_generation.clone(),
        active: lyrics_page_active.clone(),
        owner: queue_owner.clone(),
        player: player.clone(),
        api: api.clone(),
        local_music: local_music.clone(),
        recordings: recordings.clone(),
        lyrics: lyrics_cache.clone(),
        choices: lyric_choices.clone(),
        view: lyrics_view.clone(),
        runtime: runtime.handle().clone(),
    };
    window.on_refresh_lyrics_requested({
        let request = lyrics_request.clone();
        move || request_current_lyrics(request.clone(), true)
    });
    window.on_lyrics_visibility({
        let version_search = latest_lyric_version_search.clone();
        let version_preview = latest_lyric_version_preview.clone();
        let version_selection = latest_lyric_version_selection.clone();
        move |visible| {
            lyrics_request.active.store(visible, Ordering::Release);
            if visible {
                request_current_lyrics(lyrics_request.clone(), false);
            } else {
                lyrics_request.latest.fetch_add(1, Ordering::AcqRel);
                lyrics_request.requested_generation.store(u64::MAX, Ordering::Release);
                version_search.fetch_add(1, Ordering::AcqRel);
                version_preview.fetch_add(1, Ordering::AcqRel);
                version_selection.fetch_add(1, Ordering::AcqRel);
                if let Some(ui) = lyrics_request.weak.upgrade() {
                    ui.set_lyric_versions_open(false);
                    ui.set_lyric_version_busy(false);
                }
            }
        }
    });

    window.on_load_more_catalog_requested({
        let weak = weak.clone();
        let api = api.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let state = catalog_feed_state.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_catalog_loading()
                || !matches!(ui.get_active_page().as_str(), "Главная" | "Поиск" | "Обзор" | "Миксы" | "Мне нравится")
            {
                return;
            }
            let request = latest.load(Ordering::Acquire);
            let (endpoint, page) = {
                let mut state = state
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.request != request || state.page != ui.get_active_page().as_str() {
                    return;
                }
                let Some(endpoint) = state.continuation.clone() else {
                    return;
                };
                state.seen.insert(endpoint.to_string());
                (endpoint, state.page.clone())
            };
            ui.set_catalog_loading(true);
            let (api, latest, catalog, state, weak) = (
                api.clone(),
                latest.clone(),
                catalog.clone(),
                state.clone(),
                weak.clone(),
            );
            runtime.spawn(async move {
                let route = if page == "Поиск" {
                    "search"
                } else {
                    "browse"
                };
                let result = match api.request(route, endpoint.clone()).await {
                    Ok(data) => Ok(model::feed(&data, api.authenticated().await)),
                    Err(error) => {
                        let mut current = state
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if current.request == request {
                            current.seen.remove(&endpoint.to_string());
                        }
                        Err(error)
                    }
                };
                show_feed(weak, request, latest, catalog, state, true, result);
            });
        }
    });
    let search_runtime = runtime.handle().clone();
    let search_requests = latest_request.clone();
    let search_catalog = catalog.clone();
    let search_local_music = local_music.clone();
    let search_local_page_active = local_page_active.clone();
    let search_local_filters = local_filters.clone();
    let search_local_loaded = local_loaded.clone();
    let search_local_loading = local_loading.clone();
    window.on_local_search_requested({
        let weak = weak.clone();
        move |query| {
            let query = query.trim().to_owned();
            if search_local_page_active.load(Ordering::Acquire) {
                search_local_filters
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .query = query;
                search_local_loaded.store(0, Ordering::Release);
                search_local_loading.store(false, Ordering::Release);
                let request = search_requests.fetch_add(1, Ordering::AcqRel) + 1;
                if let Some(ui) = weak.upgrade() {
                    ui.set_library_has_more(false);
                    ui.set_library_loading(false);
                }
                show_local_page(LocalPageRequest {
                    weak: weak.clone(),
                    request,
                    latest_request: search_requests.clone(),
                    catalog: search_catalog.clone(),
                    local_music: search_local_music.clone(),
                    filters: search_local_filters.clone(),
                    offset: 0,
                    append: false,
                    loaded: search_local_loaded.clone(),
                    loading: search_local_loading.clone(),
                    runtime: search_runtime.clone(),
                });
                return;
            }
        }
    });
    window.on_search_requested({
        let weak = weak.clone();
        let navigation = navigation.clone();
        let local_active = local_page_active.clone();
        let history_active = history_page_active.clone();
        let latest = latest_request.clone();
        let api = api.clone();
        let catalog = catalog.clone();
        let feed_state = catalog_feed_state.clone();
        let runtime = runtime.handle().clone();
        move |query| {
            let query = query.trim().to_owned();
            if query.is_empty() {
                return;
            }
            local_active.store(false, Ordering::Release);
            history_active.store(false, Ordering::Release);
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            if let Some(ui) = weak.upgrade() {
                ui.set_active_page("Поиск".into());
                navigation.borrow_mut().record(NavigationTarget::Search(query.clone()), &ui);
                ui.set_catalog_error(false);
                ui.set_feed_status("Ищем музыку…".into());
                ui.set_catalog_has_more(false);
                ui.set_catalog_loading(true);
                ui.set_tracks(ModelRc::new(VecModel::from(Vec::<Track>::new())));
            }
            let api = api.clone();
            let weak = weak.clone();
            let latest = latest.clone();
            let catalog = catalog.clone();
            let feed_state = feed_state.clone();
            runtime.spawn(async move {
                let result = api.search(query).await;
                show_feed(weak, request, latest, catalog, feed_state, false, result);
            });
        }
    });

    window.on_local_filters_requested({
        let weak = weak.clone();
        let active = local_page_active.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let local_music = local_music.clone();
        let filters = local_filters.clone();
        let loaded = local_loaded.clone();
        let loading = local_loading.clone();
        let runtime = runtime.handle().clone();
        move |artist, album| {
            if !active.load(Ordering::Acquire) {
                return;
            }
            {
                let mut filters = filters
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                filters.artist = if artist == "Все исполнители" {
                    String::new()
                } else {
                    artist.to_string()
                };
                filters.album = if album == "Все альбомы" {
                    String::new()
                } else {
                    album.to_string()
                };
            }
            loaded.store(0, Ordering::Release);
            loading.store(false, Ordering::Release);
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            if let Some(ui) = weak.upgrade() {
                ui.set_library_has_more(false);
                ui.set_library_loading(true);
                ui.set_feed_status("Фильтруем локальную медиатеку…".into());
            }
            show_local_page(LocalPageRequest {
                weak: weak.clone(),
                request,
                latest_request: latest.clone(),
                catalog: catalog.clone(),
                local_music: local_music.clone(),
                filters: filters.clone(),
                offset: 0,
                append: false,
                loaded: loaded.clone(),
                loading: loading.clone(),
                runtime: runtime.clone(),
            });
        }
    });

    window.on_local_artwork_visible_range_requested({
        let owner = queue_owner.clone();
        let remote_artwork = remote_artwork.clone();
        let weak = weak.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let local_music = local_music.clone();
        let requests = local_artwork_requests.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let page = ui.get_active_page().to_string();
            let queue_open = ui.get_queue_panel_open();
            if page == "Очередь" {
                request_visible_local_artwork(
                    weak.clone(), latest.clone(), catalog.clone(), owner.clone(),
                    local_music.clone(), remote_artwork.clone(), requests.clone(),
                    runtime.clone(), true,
                );
            } else {
                if !matches!(page.as_str(), "Настройки" | "Текст") {
                    request_visible_local_artwork(
                        weak.clone(), latest.clone(), catalog.clone(), owner.clone(),
                        local_music.clone(), remote_artwork.clone(), requests.clone(),
                        runtime.clone(), false,
                    );
                }
                if queue_open {
                    request_visible_local_artwork(
                        weak.clone(), latest.clone(), catalog.clone(), owner.clone(),
                        local_music.clone(), remote_artwork.clone(), requests.clone(),
                        runtime.clone(), true,
                    );
                }
            }
        }
    });

    let update_weak = weak.clone();
    let update_latest = latest_request.clone();
    let update_catalog = catalog.clone();
    let update_local_music = local_music.clone();
    let update_page_active = local_page_active.clone();
    let update_local_filters = local_filters.clone();
    let update_local_loaded = local_loaded.clone();
    let update_local_loading = local_loading.clone();
    runtime.spawn(async move {
        while local_updates.recv().await.is_ok() {
            if !update_page_active.load(Ordering::Acquire) {
                continue;
            }
            let request = update_latest.fetch_add(1, Ordering::AcqRel) + 1;
            update_local_loaded.store(0, Ordering::Release);
            update_local_loading.store(false, Ordering::Release);
            show_local_page(LocalPageRequest {
                weak: update_weak.clone(),
                request,
                latest_request: update_latest.clone(),
                catalog: update_catalog.clone(),
                local_music: update_local_music.clone(),
                filters: update_local_filters.clone(),
                offset: 0,
                append: false,
                loaded: update_local_loaded.clone(),
                loading: update_local_loading.clone(),
                runtime: tokio::runtime::Handle::current(),
            });
        }
    });

    let more_local_latest = latest_request.clone();
    let more_local_catalog = catalog.clone();
    let more_local_music = local_music.clone();
    let more_local_active = local_page_active.clone();
    let more_local_filters = local_filters.clone();
    let more_local_loaded = local_loaded.clone();
    let more_local_loading = local_loading.clone();
    let more_local_runtime = runtime.handle().clone();
    let more_library_context = library_context.clone();
    window.on_load_more_library_requested({
        let weak = weak.clone();
        move || {
            if more_local_active.load(Ordering::Acquire) {
                if more_local_loading
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    return;
                }
                let Some(ui) = weak.upgrade() else {
                    more_local_loading.store(false, Ordering::Release);
                    return;
                };
                ui.set_library_loading(true);
                let request = more_local_latest.load(Ordering::Acquire);
                let offset = more_local_loaded.load(Ordering::Acquire);
                show_local_page(LocalPageRequest {
                    weak: weak.clone(),
                    request,
                    latest_request: more_local_latest.clone(),
                    catalog: more_local_catalog.clone(),
                    local_music: more_local_music.clone(),
                    filters: more_local_filters.clone(),
                    offset,
                    append: true,
                    loaded: more_local_loaded.clone(),
                    loading: more_local_loading.clone(),
                    runtime: more_local_runtime.clone(),
                });
                return;
            }
            if more_library_context
                .loading
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let (category, page, continuation) = {
                let state = more_library_context
                    .state
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (
                    state.category.clone(),
                    state.page.clone(),
                    state.continuation.clone(),
                )
            };
            let Some(continuation) = continuation else {
                more_library_context.loading.store(false, Ordering::Release);
                return;
            };
            let Some(ui) = weak.upgrade() else {
                more_library_context.loading.store(false, Ordering::Release);
                return;
            };
            ui.set_library_loading(true);
            let request = more_local_latest.fetch_add(1, Ordering::AcqRel) + 1;
            let latest = more_local_latest.clone();
            let weak = weak.clone();
            let catalog = more_local_catalog.clone();
            let mut context = more_library_context.clone();
            context.weak = weak;
            context.latest_request = latest;
            context.catalog = catalog;
            more_local_runtime.spawn(async move {
                let result = context.api.browse(continuation).await;
                show_library_feed(context, request, category, page, true, result);
            });
        }
    });

    let add_local_music = local_music.clone();
    let add_local_runtime = runtime.handle().clone();
    let add_local_weak = weak.clone();
    window.on_add_library_folder({
        let weak = weak.clone();
        move |path| {
            let path = path.trim().to_owned();
            if path.is_empty() {
                set_status(weak.clone(), "Укажи абсолютный путь к папке с музыкой.");
                return;
            }
            if let Some(ui) = weak.upgrade() {
                ui.set_feed_status("Подключаем папку и запускаем сканирование…".into());
            }
            let local_music = add_local_music.clone();
            let weak = add_local_weak.clone();
            add_local_runtime.spawn_blocking(move || {
                if local_music.add_folder(PathBuf::from(path)).is_err() {
                    set_status(
                        weak,
                        "Не удалось подключить папку. Проверь путь и права доступа.",
                    );
                }
            });
        }
    });

    window.on_remove_library_folder({
        let weak = weak.clone();
        let active = local_page_active.clone();
        let latest = latest_request.clone();
        let catalog = catalog.clone();
        let local_music = local_music.clone();
        let filters = local_filters.clone();
        let loaded = local_loaded.clone();
        let loading = local_loading.clone();
        let runtime = runtime.handle().clone();
        move |folder_id| {
            if !active.load(Ordering::Acquire) {
                return;
            }
            let folder_id = folder_id.to_string();
            if folder_id.is_empty() {
                return;
            }
            loading.store(true, Ordering::Release);
            loaded.store(0, Ordering::Release);
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            if let Some(ui) = weak.upgrade() {
                ui.set_library_loading(true);
                ui.set_library_has_more(false);
                ui.set_feed_status("Отключаем папку и обновляем индекс…".into());
            }
            let weak = weak.clone();
            let latest = latest.clone();
            let catalog = catalog.clone();
            let local_music = local_music.clone();
            let filters = filters.clone();
            let loaded = loaded.clone();
            let loading = loading.clone();
            let runtime = runtime.clone();
            let callback_runtime = runtime.clone();
            runtime.spawn_blocking(move || {
                let result = local_music.remove_folder(&folder_id);
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    if let Err(error) = result {
                        loading.store(false, Ordering::Release);
                        ui.set_library_loading(false);
                        eprintln!("native UI local folder removal failed: {error}");
                        ui.set_feed_status(
                            "Не удалось отключить папку. Обнови медиатеку и попробуй ещё раз."
                                .into(),
                        );
                        return;
                    }
                    show_local_page(LocalPageRequest {
                        weak,
                        request,
                        latest_request: latest,
                        catalog,
                        local_music,
                        filters,
                        offset: 0,
                        append: false,
                        loaded,
                        loading,
                        runtime: callback_runtime,
                    });
                });
            });
        }
    });

    let folder_dialog_runtime = runtime.handle().clone();
    window.on_choose_library_folder({
        let weak = weak.clone();
        move || {
            let weak = weak.clone();
            folder_dialog_runtime.spawn(async move {
                let Some(folder) = rfd::AsyncFileDialog::new()
                    .set_title("Выбери папку с музыкой")
                    .pick_folder()
                    .await
                else {
                    return;
                };
                let path = folder.path().to_path_buf();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() {
                        window
                            .invoke_add_library_folder(path.to_string_lossy().into_owned().into());
                    }
                });
            });
        }
    });

    let refresh_local_music = local_music.clone();
    window.on_refresh_library_requested(move || {
        refresh_local_music.request_scan();
    });

    let featured_api = api.clone();
    let featured_catalog = catalog.clone();
    let featured_latest = Arc::new(AtomicU64::new(0));
    let featured_play_latest = latest_play_request.clone();
    let featured_runtime = runtime.handle().clone();
    window.on_play_feature_requested({
        let weak = weak.clone();
        let latest = featured_latest.clone();
        move |row_key| {
            let row_key = row_key.to_string();
            let item = featured_catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&row_key)
                .cloned();
            let Some(item) = item else {
                set_status(weak.clone(), "Подборка устарела. Обнови список и попробуй снова.");
                return;
            };
            let endpoint = item.play.as_ref().unwrap_or(&item.endpoint);
            if model::watch_payload(endpoint).is_some() {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_play_track_requested(row_key.into());
                }
                return;
            }
            if !item_has_browse_endpoint(&item) {
                set_status(weak.clone(), "Для этой подборки пока нет очереди воспроизведения.");
                return;
            }

            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let account_generation = featured_api.session_generation();
            let playback_generation = featured_play_latest.load(Ordering::Acquire);
            if let Some(ui) = weak.upgrade() {
                ui.set_featured_play_busy(true);
            }
            let api = featured_api.clone();
            let catalog = featured_catalog.clone();
            let play_latest = featured_play_latest.clone();
            let weak = weak.clone();
            let latest = latest.clone();
            featured_runtime.spawn(async move {
                let result = api.browse(item.endpoint).await;
                let current = latest.load(Ordering::Acquire) == request
                    && api.session_generation() == account_generation
                    && play_latest.load(Ordering::Acquire) == playback_generation;
                let track = result.ok().and_then(|feed| {
                    feed.sections
                        .into_iter()
                        .flat_map(|section| section.items)
                        .find(|candidate| {
                            model::watch_payload(candidate.play.as_ref().unwrap_or(&candidate.endpoint)).is_some()
                        })
                });
                let row_key = track.map(|track| {
                    let row_key = format!("native-feature-{request}");
                    catalog
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(row_key.clone(), track);
                    row_key
                });
                let _ = slint::invoke_from_event_loop(move || {
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    let Some(ui) = weak.upgrade() else { return; };
                    ui.set_featured_play_busy(false);
                    if !current {
                        return;
                    }
                    if let Some(row_key) = row_key {
                        ui.invoke_play_track_requested(row_key.into());
                    } else {
                        set_status(weak, "В этой подборке не нашлось доступных треков.");
                    }
                });
            });
        }
    });

    let play_api = api.clone();
    let play_player = player.clone();
    let play_local_music = local_music.clone();
    let play_owner = queue_owner.clone();
    let play_catalog = catalog.clone();
    let play_latest = latest_play_request.clone();
    let play_refresh = radio_refresh_chain.clone();
    let play_session = session_store.clone();
    let play_restore_position = restore_position.clone();
    let play_restore_duration = restore_duration.clone();
    let play_runtime = runtime.handle().clone();
    window.on_play_track_requested({
        let weak = weak.clone();
        move |id| {
            let item = play_catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(id.as_str())
                .cloned();
            let Some(item) = item else {
                set_status(
                    weak.clone(),
                    "Трек устарел. Обнови список и попробуй снова.",
                );
                return;
            };
            let request = play_latest.fetch_add(1, Ordering::AcqRel) + 1;
            play_restore_position.store(0.0f64.to_bits(), Ordering::Release);
            play_restore_duration.store(0.0f64.to_bits(), Ordering::Release);
            if item.source.as_deref() == Some("local") {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let displayed = (0..ui.get_tracks().row_count())
                    .filter_map(|index| ui.get_tracks().row_data(index))
                    .filter_map(|track| {
                        play_catalog
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get(track.id.as_str())
                            .cloned()
                    })
                    .collect::<Vec<_>>();
                let selected = displayed
                    .iter()
                    .position(|candidate| candidate.id == item.id)
                    .unwrap_or(0);
                if displayed.is_empty() {
                    set_status(weak.clone(), "Локальная коллекция пуста.");
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    ui.set_feed_status("Открываем локальный файл встроенным libmpv…".into());
                }
                let Some(playback) =
                    play_owner.replace(local_library_queue(displayed, selected, request))
                else {
                    set_status(
                        weak.clone(),
                        "Не удалось поставить локальный трек в очередь.",
                    );
                    return;
                };
                let action = neisora_player::queue_owner::QueueAction::Play(Box::new(playback));
                let execution = QueueExecution {
                    api: play_api.clone(),
                    player: play_player.clone(),
                    local_music: play_local_music.clone(),
                    owner: play_owner.clone(),
                    refresh_chain: play_refresh.clone(),
                    weak: weak.clone(),
                };
                let persist_owner = play_owner.clone();
                let persist_player = play_player.clone();
                let session = play_session.clone();
                let restore_position = play_restore_position.clone();
                let restore_duration = play_restore_duration.clone();
                let latest = play_latest.clone();
                let status_weak = weak.clone();
                play_runtime.spawn(async move {
                    let result = execute_queue_action(
                        execution,
                        action,
                        Some((latest.clone(), request)),
                        0.0,
                    )
                    .await;
                    if result.is_err() && request_is_current(&Some((latest.clone(), request))) {
                        set_status(status_weak.clone(), "Не удалось открыть локальный файл.");
                    } else if request_is_current(&Some((latest, request)))
                        && save_checkpoint(
                            persist_owner,
                            persist_player,
                            session,
                            restore_position,
                            restore_duration,
                        )
                        .await
                        .is_err()
                    {
                        set_status(
                            status_weak,
                            "Не удалось сохранить очередь на этом устройстве.",
                        );
                    }
                });
                return;
            }
            if let Some(ui) = weak.upgrade() {
                ui.set_feed_status("Запрашиваем очередь YouTube Music…".into());
            }
            let api = play_api.clone();
            let player = play_player.clone();
            let local_music = play_local_music.clone();
            let owner = play_owner.clone();
            let latest = play_latest.clone();
            let refresh = play_refresh.clone();
            let session = play_session.clone();
            let restore_position = play_restore_position.clone();
            let restore_duration = play_restore_duration.clone();
            let weak = weak.clone();
            let endpoint = item.play.unwrap_or(item.endpoint);
            play_runtime.spawn(async move {
                let queue = match api.next(endpoint).await {
                    Ok(queue) => queue,
                    Err(_) => {
                        if request_is_current(&Some((latest.clone(), request))) {
                            set_status(weak, "Не удалось получить очередь YouTube Music.");
                        }
                        return;
                    }
                };
                if !request_is_current(&Some((latest.clone(), request))) {
                    return;
                }
                let Some(playback) = owner.replace(queue) else {
                    set_status(weak, "YouTube Music не вернул треки для этой очереди.");
                    return;
                };
                let action = neisora_player::queue_owner::QueueAction::Play(Box::new(playback));
                let persist_owner = owner.clone();
                let persist_player = player.clone();
                let result = execute_queue_action(
                    QueueExecution {
                        api,
                        player,
                        local_music,
                        owner,
                        refresh_chain: refresh,
                        weak: weak.clone(),
                    },
                    action,
                    Some((latest.clone(), request)),
                    0.0,
                )
                .await;
                if result.is_err() && request_is_current(&Some((latest.clone(), request))) {
                    set_status(weak, "Встроенный экстрактор не смог открыть этот трек.");
                } else if request_is_current(&Some((latest, request)))
                    && save_checkpoint(
                        persist_owner,
                        persist_player,
                        session,
                        restore_position,
                        restore_duration,
                    )
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let enqueue_catalog = catalog.clone();
    let enqueue_owner = queue_owner.clone();
    let enqueue_sequence = Arc::new(AtomicU64::new(1));
    let enqueue_session = session_store.clone();
    let enqueue_player = player.clone();
    let enqueue_restore_position = restore_position.clone();
    let enqueue_restore_duration = restore_duration.clone();
    let enqueue_runtime = runtime.handle().clone();
    window.on_enqueue_track_requested({
        let weak = weak.clone();
        move |row_key, next| {
            let item = enqueue_catalog
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(row_key.as_str())
                .cloned();
            let Some(item) = item else {
                set_status(
                    weak.clone(),
                    "Трек устарел. Обнови список и попробуй снова.",
                );
                return;
            };
            let queue_key = format!(
                "native-{}-{}",
                std::process::id(),
                enqueue_sequence.fetch_add(1, Ordering::Relaxed)
            );
            let changed = if enqueue_owner.snapshot().queue.is_some() {
                enqueue_owner.insert(item, next, queue_key)
            } else {
                enqueue_owner
                    .replace(manual_queue(item, queue_key))
                    .is_some()
            };
            if !changed {
                set_status(weak.clone(), "Не удалось добавить трек в очередь.");
                return;
            }
            refresh_queue_view(weak.clone(), enqueue_owner.clone());
            set_status(weak.clone(), if next { "Будет играть следующим." } else { "Трек добавлен в очередь." });
            let owner = enqueue_owner.clone();
            let player = enqueue_player.clone();
            let session = enqueue_session.clone();
            let position = enqueue_restore_position.clone();
            let duration = enqueue_restore_duration.clone();
            let weak = weak.clone();
            enqueue_runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let select_owner = queue_owner.clone();
    let select_latest = latest_play_request.clone();
    let select_restore_position = restore_position.clone();
    let select_restore_duration = restore_duration.clone();
    let select_execution = QueueExecution {
        api: api.clone(),
        player: player.clone(),
        local_music: local_music.clone(),
        owner: queue_owner.clone(),
        refresh_chain: radio_refresh_chain.clone(),
        weak: weak.clone(),
    };
    let select_session = session_store.clone();
    let select_runtime = runtime.handle().clone();
    window.on_queue_select_requested({
        move |row_key| {
            let Some((generation, index)) = queue_row_key(row_key.as_str()) else {
                return;
            };
            if select_owner.snapshot().queue_generation != generation {
                return;
            }
            let Some(playback) = select_owner.select(index) else {
                return;
            };
            let request = select_latest.fetch_add(1, Ordering::AcqRel) + 1;
            select_restore_position.store(0.0f64.to_bits(), Ordering::Release);
            select_restore_duration.store(0.0f64.to_bits(), Ordering::Release);
            let execution = select_execution.clone();
            let owner = select_owner.clone();
            let player = execution.player.clone();
            let session = select_session.clone();
            let position = select_restore_position.clone();
            let duration = select_restore_duration.clone();
            let weak = execution.weak.clone();
            let action = neisora_player::queue_owner::QueueAction::Play(Box::new(playback));
            let latest = select_latest.clone();
            select_runtime.spawn(async move {
                let result =
                    execute_queue_action(execution, action, Some((latest.clone(), request)), 0.0)
                        .await;
                if result.is_err() && request_is_current(&Some((latest.clone(), request))) {
                    set_status(weak, "Не удалось запустить выбранный трек.");
                } else if request_is_current(&Some((latest, request)))
                    && save_checkpoint(owner, player, session, position, duration)
                        .await
                        .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    window.on_filter_queue_requested({
        let weak = weak.clone();
        move |query| {
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_filter(query.chars().take(200).collect::<String>().into());
                ui.set_tracks_scroll_y(0.0);
                ui.set_queue_scroll_y(0.0);
                filter_queue_view(&ui);
                ui.invoke_local_artwork_visible_range_requested();
            }
        }
    });
    window.on_queue_toggle_selection({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_selection_mode(!ui.get_queue_selection_mode());
                let rows = (0..ui.get_queue_tracks().row_count())
                    .filter_map(|index| ui.get_queue_tracks().row_data(index))
                    .map(|mut track| {
                        track.marked = false;
                        track
                    })
                    .collect::<Vec<_>>();
                let scroll = ui.get_tracks_scroll_y();
                ui.set_queue_tracks(ModelRc::new(VecModel::from(rows)));
                filter_queue_view(&ui);
                ui.set_tracks_scroll_y(scroll);
                ui.set_queue_marked_count(0);
            }
        }
    });
    window.on_queue_mark_requested({
        let weak = weak.clone();
        let owner = queue_owner.clone();
        move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !ui.get_queue_selection_mode() {
                return;
            }
            let Some((generation, index)) = queue_row_key(key.as_str()) else {
                return;
            };
            let snapshot = owner.snapshot();
            if snapshot.queue_generation != generation || snapshot.index == index {
                return;
            }
            let mut count = 0;
            let rows = (0..ui.get_queue_tracks().row_count())
                .filter_map(|index| ui.get_queue_tracks().row_data(index))
                .map(|mut track| {
                    if track.id == key {
                        track.marked = !track.marked;
                    }
                    if track.marked {
                        count += 1;
                    }
                    track
                })
                .collect::<Vec<_>>();
            let scroll = ui.get_tracks_scroll_y();
            ui.set_queue_tracks(ModelRc::new(VecModel::from(rows)));
            filter_queue_view(&ui);
            ui.set_tracks_scroll_y(scroll);
            ui.set_queue_marked_count(count);
        }
    });
    window.on_queue_remove_marked_requested({
        let weak = weak.clone();
        let owner = queue_owner.clone();
        let undo = queue_undo.clone();
        let player = player.clone();
        let session = session_store.clone();
        let position = restore_position.clone();
        let duration = restore_duration.clone();
        let runtime = runtime.handle().clone();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !ui.get_queue_selection_mode() {
                return;
            }
            let before = owner.snapshot();
            let rows = ui.get_queue_tracks();
            let keys = (0..rows.row_count())
                .filter_map(|index| rows.row_data(index))
                .filter(|track| track.marked)
                .map(|track| queue_row_key(track.id.as_str()))
                .collect::<Option<Vec<_>>>();
            let Some(keys) = keys else {
                return;
            };
            if keys
                .iter()
                .any(|(generation, _)| *generation != before.queue_generation)
            {
                return;
            }
            let positions = keys.into_iter().map(|(_, index)| index).collect::<Vec<_>>();
            if !owner.remove_many_if_current(before.queue_generation, &positions) {
                return;
            }
            let after = owner.snapshot();
            *undo
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(QueueUndo {
                previous: before,
                expected_queue_generation: after.queue_generation,
                expected_playback_generation: after.playback_generation,
            });
            ui.set_queue_undo_generation(after.queue_generation.to_string().into());
            ui.set_queue_undo_playback_generation(after.playback_generation.to_string().into());
            refresh_queue_view(weak.clone(), owner.clone());
            let (owner, player, session, position, duration, weak) = (
                owner.clone(),
                player.clone(),
                session.clone(),
                position.clone(),
                duration.clone(),
                weak.clone(),
            );
            runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let remove_owner = queue_owner.clone();
    let remove_session = session_store.clone();
    let remove_player = player.clone();
    let remove_position = restore_position.clone();
    let remove_duration = restore_duration.clone();
    let remove_runtime = runtime.handle().clone();
    let remove_undo = queue_undo.clone();
    window.on_queue_remove_requested({
        let weak = weak.clone();
        move |row_key| {
            let Some((generation, index)) = queue_row_key(row_key.as_str()) else {
                return;
            };
            let snapshot = remove_owner.snapshot();
            if snapshot.queue_generation != generation || snapshot.index == index {
                return;
            }
            if !remove_owner.remove_many_if_current(generation, &[index]) {
                return;
            }
            let after = remove_owner.snapshot();
            *remove_undo
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(QueueUndo {
                previous: snapshot,
                expected_queue_generation: after.queue_generation,
                expected_playback_generation: after.playback_generation,
            });
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_undo_generation(after.queue_generation.to_string().into());
                ui.set_queue_undo_playback_generation(after.playback_generation.to_string().into());
            }
            refresh_queue_view(weak.clone(), remove_owner.clone());
            let owner = remove_owner.clone();
            let player = remove_player.clone();
            let session = remove_session.clone();
            let position = remove_position.clone();
            let duration = remove_duration.clone();
            let weak = weak.clone();
            remove_runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let move_owner = queue_owner.clone();
    let move_session = session_store.clone();
    let move_player = player.clone();
    let move_position = restore_position.clone();
    let move_duration = restore_duration.clone();
    let move_runtime = runtime.handle().clone();
    window.on_queue_move_requested({
        let weak = weak.clone();
        move |from_key, to_key| {
            let Some((generation, from)) = queue_row_key(from_key.as_str()) else {
                return;
            };
            let Some((target_generation, to)) = queue_row_key(to_key.as_str()) else {
                return;
            };
            if generation != target_generation
                || !move_owner.move_queued_if_current(generation, from, to)
            {
                return;
            }
            refresh_queue_view(weak.clone(), move_owner.clone());
            let owner = move_owner.clone();
            let player = move_player.clone();
            let session = move_session.clone();
            let position = move_position.clone();
            let duration = move_duration.clone();
            let weak = weak.clone();
            move_runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let clear_owner = queue_owner.clone();
    let clear_undo = queue_undo.clone();
    let clear_session = session_store.clone();
    let clear_player = player.clone();
    let clear_position = restore_position.clone();
    let clear_duration = restore_duration.clone();
    let clear_runtime = runtime.handle().clone();
    window.on_queue_clear_following_requested({
        let weak = weak.clone();
        move || {
            let snapshot = clear_owner.snapshot();
            let Some(previous) = clear_owner.clear_following_if_current(
                snapshot.queue_generation,
                snapshot.playback_generation,
            ) else {
                return;
            };
            let after = clear_owner.snapshot();
            *clear_undo
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(QueueUndo {
                previous,
                expected_queue_generation: after.queue_generation,
                expected_playback_generation: after.playback_generation,
            });
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_undo_generation(after.queue_generation.to_string().into());
                ui.set_queue_undo_playback_generation(after.playback_generation.to_string().into());
            }
            refresh_queue_view(weak.clone(), clear_owner.clone());
            let owner = clear_owner.clone();
            let player = clear_player.clone();
            let session = clear_session.clone();
            let position = clear_position.clone();
            let duration = clear_duration.clone();
            let weak = weak.clone();
            clear_runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let undo_owner = queue_owner.clone();
    let undo_state = queue_undo.clone();
    let undo_session = session_store.clone();
    let undo_player = player.clone();
    let undo_position = restore_position.clone();
    let undo_duration = restore_duration.clone();
    let undo_runtime = runtime.handle().clone();
    window.on_queue_undo_requested({
        let weak = weak.clone();
        move || {
            let Some(undo) = undo_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            else {
                return;
            };
            if !undo_owner.restore_queue_if_current(
                undo.expected_queue_generation,
                undo.expected_playback_generation,
                undo.previous,
            ) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_queue_undo_generation("none".into());
                    ui.set_queue_undo_playback_generation("none".into());
                }
                return;
            }
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_undo_generation("none".into());
                ui.set_queue_undo_playback_generation("none".into());
            }
            refresh_queue_view(weak.clone(), undo_owner.clone());
            let owner = undo_owner.clone();
            let player = undo_player.clone();
            let session = undo_session.clone();
            let position = undo_position.clone();
            let duration = undo_duration.clone();
            let weak = weak.clone();
            undo_runtime.spawn(async move {
                if save_checkpoint(owner, player, session, position, duration)
                    .await
                    .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    let save_queue_api = api.clone();
    let save_queue_owner = queue_owner.clone();
    let save_queue_runtime = runtime.handle().clone();
    window.on_save_queue_requested({
        let weak = weak.clone();
        move |title, privacy| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_queue_save_busy() {
                return;
            }
            if !ui.get_account_session_authenticated() {
                ui.set_queue_save_status("Сначала подключи YouTube Music в настройках.".into());
                return;
            }
            let snapshot = save_queue_owner.snapshot();
            let Some(queue) = snapshot.queue else {
                ui.set_queue_save_status("Очередь пуста.".into());
                return;
            };
            let local_count = queue.items.iter().filter(|item| item.source.as_deref() == Some("local")).count();
            let video_ids = queue.items.iter()
                .filter(|item| item.source.as_deref() != Some("local"))
                .filter(|item| item.kind == "song")
                .map(|item| item.id.clone())
                .collect::<Vec<_>>();
            if video_ids.is_empty() {
                ui.set_queue_save_status("В очереди нет треков YouTube Music для сохранения.".into());
                return;
            }
            if video_ids.len() > 2000 {
                ui.set_queue_save_status("За один раз можно сохранить до 2000 треков. Сократи очередь перед сохранением.".into());
                return;
            }
            let privacy = match privacy.as_str() {
                "Доступ по ссылке" => "UNLISTED",
                "Публичный" => "PUBLIC",
                _ => "PRIVATE",
            }.to_owned();
            let title = title.to_string();
            let continuation_pending = queue.continuation.is_some();
            let partial = local_count > 0 || continuation_pending;
            let session_generation = save_queue_api.session_generation();
            ui.set_queue_save_busy(true);
            ui.set_queue_save_status("Создаём плейлист…".into());
            let api = save_queue_api.clone();
            let weak = weak.clone();
            save_queue_runtime.spawn(async move {
                let result = api.playlist_change_for_generation(PlaylistChange::Create {
                    title,
                    description: String::new(),
                    privacy,
                    video_id: None,
                    video_ids: Some(video_ids),
                }, session_generation).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_queue_save_busy(false);
                        match result {
                            Ok(Some(_)) if partial => {
                                ui.set_queue_save_done(true);
                                let detail = if local_count > 0 && continuation_pending {
                                    "Плейлист создан. Локальные файлы и незагруженное продолжение остались вне него."
                                } else if local_count > 0 {
                                    "Плейлист создан. Локальные файлы остались только на этом устройстве."
                                } else {
                                    "Плейлист создан. Незагруженное продолжение очереди в него не вошло."
                                };
                                ui.set_queue_save_status(detail.into());
                            }
                            Ok(Some(_)) => {
                                ui.set_queue_save_status("Плейлист создан в YouTube Music.".into());
                                ui.set_queue_save_open(false);
                            }
                            Ok(None) => ui.set_queue_save_status("YouTube не подтвердил создание плейлиста.".into()),
                            Err(error) => ui.set_queue_save_status(error.into()),
                        }
                    }
                });
            });
        }
    });

    let skip_api = api.clone();
    let skip_player = player.clone();
    let skip_local_music = local_music.clone();
    let skip_owner = queue_owner.clone();
    let skip_latest = latest_play_request.clone();
    let skip_refresh = radio_refresh_chain.clone();
    let skip_session = session_store.clone();
    let skip_restore_position = restore_position.clone();
    let skip_restore_duration = restore_duration.clone();
    let skip_runtime = runtime.handle().clone();
    window.on_skip_requested({
        let weak = weak.clone();
        move || {
            skip_latest.fetch_add(1, Ordering::AcqRel);
            skip_restore_position.store(0.0f64.to_bits(), Ordering::Release);
            skip_restore_duration.store(0.0f64.to_bits(), Ordering::Release);
            let action = skip_owner.advance(
                neisora_player::queue_owner::AdvanceReason::ExplicitSkip,
                neisora_player::queue_owner::RepeatMode::Off,
            );
            if matches!(action, neisora_player::queue_owner::QueueAction::Finished) {
                return;
            }
            let api = skip_api.clone();
            let player = skip_player.clone();
            let local_music = skip_local_music.clone();
            let owner = skip_owner.clone();
            let refresh = skip_refresh.clone();
            let session = skip_session.clone();
            let restore_position = skip_restore_position.clone();
            let restore_duration = skip_restore_duration.clone();
            let weak = weak.clone();
            skip_runtime.spawn(async move {
                let persist_owner = owner.clone();
                let persist_player = player.clone();
                let result = execute_queue_action(
                    QueueExecution {
                        api,
                        player,
                        local_music,
                        owner,
                        refresh_chain: refresh,
                        weak: weak.clone(),
                    },
                    action,
                    None,
                    0.0,
                )
                .await;
                if result.is_err() {
                    set_status(weak, "Не удалось продолжить очередь.");
                } else if save_checkpoint(
                    persist_owner,
                    persist_player,
                    session,
                    restore_position,
                    restore_duration,
                )
                .await
                .is_err()
                {
                    set_status(weak, "Не удалось сохранить очередь на этом устройстве.");
                }
            });
        }
    });

    window.on_previous_requested({
        let weak = weak.clone();
        let player = player.clone();
        let owner = queue_owner.clone();
        let api = api.clone();
        let local_music = local_music.clone();
        let refresh_chain = radio_refresh_chain.clone();
        let session = session_store.clone();
        let restore_position = restore_position.clone();
        let restore_duration = restore_duration.clone();
        let latest = latest_play_request.clone();
        let runtime = runtime.handle().clone();
        move || {
            let weak = weak.clone();
            let player = player.clone();
            let owner = owner.clone();
            let api = api.clone();
            let local_music = local_music.clone();
            let refresh_chain = refresh_chain.clone();
            let session = session.clone();
            let restore_position = restore_position.clone();
            let restore_duration = restore_duration.clone();
            let latest = latest.clone();
            runtime.spawn(async move {
                let state = player.snapshot().await;
                if state.position > 3.0 {
                    if let Err(error) = player.control("seek".into(), Some(0.0)).await {
                        set_status(weak, "Не удалось вернуться к началу трека.");
                        eprintln!("native previous seek failed: {error}");
                    }
                    return;
                }
                let snapshot = owner.snapshot();
                if snapshot.index == 0 {
                    return;
                }
                latest.fetch_add(1, Ordering::AcqRel);
                restore_position.store(0.0f64.to_bits(), Ordering::Release);
                restore_duration.store(0.0f64.to_bits(), Ordering::Release);
                let Some(request) = owner.select(snapshot.index - 1) else {
                    return;
                };
                let action = neisora_player::queue_owner::QueueAction::Play(Box::new(request));
                let result = execute_queue_action(
                    QueueExecution {
                        api,
                        player: player.clone(),
                        local_music,
                        owner: owner.clone(),
                        refresh_chain,
                        weak: weak.clone(),
                    },
                    action,
                    None,
                    0.0,
                )
                .await;
                if result.is_err() {
                    set_status(weak, "Не удалось запустить предыдущий трек.");
                } else {
                    let _ =
                        save_checkpoint(owner, player, session, restore_position, restore_duration)
                            .await;
                }
            });
        }
    });

    window.on_shuffle_queue_requested({
        let weak = weak.clone();
        let owner = queue_owner.clone();
        let api = api.clone();
        let player = player.clone();
        let session = session_store.clone();
        let restore_position = restore_position.clone();
        let restore_duration = restore_duration.clone();
        let busy = queue_shuffle_busy.clone();
        let runtime = runtime.handle().clone();
        move || {
            if busy.swap(true, Ordering::AcqRel) {
                return;
            }
            let snapshot = owner.snapshot();
            if snapshot
                .queue
                .as_ref()
                .is_none_or(|queue| queue.dynamic || queue.items.len() < 2)
            {
                busy.store(false, Ordering::Release);
                return;
            }
            let request_queue_generation = snapshot.queue_generation;
            let request_playback_generation = snapshot.playback_generation;
            let was_shuffled = snapshot.queue.as_ref().is_some_and(|queue| queue.shuffled);
            let request_account_generation = api.session_generation();
            if let Some(ui) = weak.upgrade() {
                ui.set_queue_shuffle_busy(true);
                ui.set_queue_shuffle_status("Загружаем продолжение очереди…".into());
            }
            let weak = weak.clone();
            let owner = owner.clone();
            let api = api.clone();
            let player = player.clone();
            let session = session.clone();
            let restore_position = restore_position.clone();
            let restore_duration = restore_duration.clone();
            let busy = busy.clone();
            runtime.spawn(async move {
                let mut loaded_pages = 0usize;
                let mut failure = None;
                while let Some(token) = owner.shuffle_continuation() {
                    if loaded_pages >= 100 {
                        failure =
                            Some("Очередь слишком длинная для полного перемешивания.".to_owned());
                        break;
                    }
                    if api.session_generation() != request_account_generation {
                        failure = Some("Сессия изменилась во время загрузки очереди.".to_owned());
                        break;
                    }
                    let page = match api.next(token.endpoint.clone()).await {
                        Ok(page) => page,
                        Err(_) => {
                            failure = Some(
                                "Не удалось загрузить очередь целиком. Попробуй ещё раз."
                                    .to_owned(),
                            );
                            break;
                        }
                    };
                    if api.session_generation() != request_account_generation
                        || !owner.apply_shuffle_continuation(token, page)
                    {
                        failure = Some("Очередь изменилась во время загрузки.".to_owned());
                        break;
                    }
                    loaded_pages += 1;
                }
                let current = owner.snapshot();
                let expected_generation =
                    request_queue_generation.wrapping_add(loaded_pages as u64);
                let same_request = current.queue_generation == expected_generation
                    && current.playback_generation == request_playback_generation;
                let shuffled = failure.is_none()
                    && same_request
                    && api.session_generation() == request_account_generation
                    && owner.shuffle_if_current(expected_generation, request_playback_generation);
                if shuffled || loaded_pages > 0 {
                    refresh_queue_view(weak.clone(), owner.clone());
                    let _ = save_checkpoint(
                        owner.clone(),
                        player,
                        session,
                        restore_position,
                        restore_duration,
                    )
                    .await;
                } else if failure.is_none() {
                    failure = Some("Не удалось перемешать эту очередь.".to_owned());
                }
                let final_generation = owner.snapshot().queue_generation;
                busy.store(false, Ordering::Release);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_queue_shuffle_busy(false);
                        if owner.snapshot().queue_generation == final_generation {
                            ui.set_queue_shuffle_status(match (shuffled, failure) {
                                (true, _) => if was_shuffled {
                                    "Порядок очереди восстановлен."
                                } else {
                                    "Очередь перемешана."
                                }
                                .into(),
                                (false, Some(error)) => error.into(),
                                (false, None) => "Перемешивание не выполнено.".into(),
                            });
                        }
                    }
                });
            });
        }
    });

    #[cfg(target_os = "linux")]
    {
        let weak = weak.clone();
        let player = player.clone();
        let repeat_mode = repeat_mode.clone();
        let media_state = media_state.clone();
        runtime.spawn(async move {
            let mut commands = media_command_rx;
            while let Some(command) = commands.recv().await {
                match command {
                    media::Command::Quit => {
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                // Hide the last window as the normal close handler
                                // does. window.run() then reaches checkpoint and
                                // player shutdown on the owning thread.
                                if ui.hide().is_err() {
                                    eprintln!("native window close failed");
                                }
                            }
                        });
                    }
                    media::Command::Raise => {
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.window().set_minimized(false);
                                let _ = ui.window().show();
                            }
                        });
                    }
                    media::Command::Next => {
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_skip_requested();
                            }
                        });
                    }
                    media::Command::Previous => {
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_previous_requested();
                            }
                        });
                    }
                    media::Command::PlayPause => {
                        let weak = weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.invoke_toggle_playback();
                            }
                        });
                    }
                    media::Command::Play => {
                        let state = player.snapshot().await;
                        if state.active {
                            if state.paused {
                                let _ = player.control("toggle".into(), None).await;
                            }
                        } else {
                            let weak = weak.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak.upgrade() {
                                    ui.invoke_toggle_playback();
                                }
                            });
                        }
                    }
                    media::Command::Pause => {
                        let _ = player.control("pause".into(), None).await;
                    }
                    media::Command::Stop => {
                        let _ = player.control("stop".into(), None).await;
                    }
                    media::Command::Seek(position) => {
                        let _ = player.control("seek".into(), Some(position)).await;
                    }
                    media::Command::Volume(volume) => {
                        let _ = player.control("volume".into(), Some(volume)).await;
                    }
                    media::Command::Repeat(value) => {
                        let code = match value.as_str() {
                            "Playlist" => 1,
                            "Track" => 2,
                            _ => 0,
                        };
                        repeat_mode.store(code, Ordering::Release);
                        if let Ok(mut snapshot) = media_state.write() {
                            snapshot.repeat = repeat_mode_name(code).into();
                        }
                        let weak = weak.clone();
                        let label = repeat_mode_name(code).to_owned();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.set_repeat_mode(label.into());
                            }
                        });
                    }
                }
            }
        });
    }

    let transport_player = player.clone();
    let transport_local_music = local_music.clone();
    let transport_owner = queue_owner.clone();
    let transport_api = api.clone();
    let transport_refresh = radio_refresh_chain.clone();
    let transport_session = session_store.clone();
    let transport_restore_position = restore_position.clone();
    let transport_restore_duration = restore_duration.clone();
    let transport_latest = latest_play_request.clone();
    let transport_runtime = runtime.handle().clone();
    window.on_toggle_playback({
        let weak = weak.clone();
        move || {
            let player = transport_player.clone();
            let local_music = transport_local_music.clone();
            let owner = transport_owner.clone();
            let api = transport_api.clone();
            let refresh = transport_refresh.clone();
            let session = transport_session.clone();
            let restore_position = transport_restore_position.clone();
            let restore_duration = transport_restore_duration.clone();
            let latest = transport_latest.clone();
            let weak = weak.clone();
            transport_runtime.spawn(async move {
                let snapshot = player.snapshot().await;
                if snapshot.active {
                    let command = if snapshot.paused { "play" } else { "pause" };
                    if let Err(error) = player.control(command.into(), None).await {
                        eprintln!("native preview playback control failed: {error}");
                    }
                    return;
                }
                let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
                let restored_queue = owner
                    .snapshot()
                    .queue
                    .is_some_and(|queue| queue.context["restored"].as_bool() == Some(true));
                let start_position = if restored_queue {
                    restored_position(
                        f64::from_bits(restore_position.load(Ordering::Acquire)),
                        f64::from_bits(restore_duration.load(Ordering::Acquire)),
                    )
                } else {
                    0.0
                };
                match restored_play_request(&api, &owner, &latest, request).await {
                    Ok(Some(playback)) if request_is_current(&Some((latest.clone(), request))) => {
                        let action =
                            neisora_player::queue_owner::QueueAction::Play(Box::new(playback));
                        let persist_owner = owner.clone();
                        let persist_player = player.clone();
                        if execute_queue_action(
                            QueueExecution {
                                api,
                                player,
                                local_music,
                                owner,
                                refresh_chain: refresh,
                                weak: weak.clone(),
                            },
                            action,
                            Some((latest.clone(), request)),
                            start_position,
                        )
                        .await
                        .is_err()
                        {
                            set_status(weak, "Не удалось восстановить воспроизведение.");
                        } else {
                            restore_position.store(0.0f64.to_bits(), Ordering::Release);
                            restore_duration.store(0.0f64.to_bits(), Ordering::Release);
                            if save_checkpoint(
                                persist_owner,
                                persist_player,
                                session,
                                restore_position,
                                restore_duration,
                            )
                            .await
                            .is_err()
                            {
                                set_status(
                                    weak,
                                    "Не удалось сохранить очередь на этом устройстве.",
                                );
                            }
                        }
                    }
                    Ok(None) => set_status(weak, "В очереди нет трека для запуска."),
                    Err(_) => set_status(weak, "Не удалось обновить восстановленную очередь."),
                    _ => {}
                }
            });
        }
    });

    let seek_player = player.clone();
    let seek_runtime = runtime.handle().clone();
    window.on_seek_requested(move |position| {
        let player = seek_player.clone();
        seek_runtime.spawn(async move {
            if let Err(error) = player.control("seek".into(), Some(position as f64)).await {
                eprintln!("native preview seek failed: {error}");
            }
        });
    });

    window.on_volume_requested({
        let player = player.clone();
        let runtime = runtime.handle().clone();
        let latest = Arc::new(AtomicU64::new(0));
        let gate = Arc::new(tokio::sync::Mutex::new(()));
        let weak = weak.clone();
        move |volume| {
            if !volume.is_finite() {
                return;
            }
            let volume = f64::from(volume).clamp(0.0, 100.0);
            let request = latest.fetch_add(1, Ordering::AcqRel) + 1;
            let latest = latest.clone();
            let player = player.clone();
            let gate = gate.clone();
            let weak = weak.clone();
            runtime.spawn(async move {
                {
                    let _guard = gate.lock().await;
                    if latest.load(Ordering::Acquire) != request {
                        return;
                    }
                    if player.control("volume".into(), Some(volume)).await.is_err() {
                        set_status(weak, "Не удалось изменить громкость.");
                        return;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                let _guard = gate.lock().await;
                if latest.load(Ordering::Acquire) == request
                    && player
                        .control("volume_commit".into(), Some(volume))
                        .await
                        .is_err()
                {
                    set_status(weak, "Не удалось сохранить громкость.");
                }
            });
        }
    });

    let event_weak = weak.clone();
    let event_queue_owner = queue_owner.clone();
    let event_player = player.clone();
    let event_local_music = local_music.clone();
    let event_api = api.clone();
    let event_refresh_chain = radio_refresh_chain.clone();
    let event_restore_position = restore_position.clone();
    let event_history = history.clone();
    let event_appearance = appearance.clone();
    let event_history_active = history_page_active.clone();
    let event_history_latest = latest_request.clone();
    let event_history_render = history_render_revision.clone();
    let event_latest_track_like = latest_track_like.clone();
    let event_repeat_mode = repeat_mode.clone();
    #[cfg(target_os = "linux")]
    let event_media_state = media_state.clone();
    let event_history_catalog = catalog.clone();
    let event_remote_artwork = remote_artwork.clone();
    let event_current_artwork_request = Arc::new(AtomicU64::new(0));
    let event_current_artwork_latest = event_current_artwork_request.clone();
    let event_lyrics_active = lyrics_page_active.clone();
    let event_lyrics_latest = latest_lyrics_request.clone();
    let event_lyrics_requested_generation = requested_lyrics_generation.clone();
    let event_lyrics_view = lyrics_view.clone();
    let event_lyrics_api = api.clone();
    let event_lyrics_recordings = recordings.clone();
    let event_lyrics_cache = lyrics_cache.clone();
    let event_lyric_choices = lyric_choices.clone();
    runtime.spawn(async move {
        let mut history_progress = HistoryProgress::default();
        let mut like_identity: Option<(u64, String, u64)> = None;
        let mut visualizer_rms = 0.0;
        let mut visualizer_peak = 0.0;
        let mut visualizer_at = std::time::Instant::now();
        while let Some(event) = player_events.recv().await {
            match event {
                neisora_player::player_events::PlayerEvent::State(state) => {
                    let queue = event_queue_owner.snapshot();
                    let player_generation = event_player.generation();
                    let current_item = (queue.player_generation == Some(player_generation))
                        .then(|| {
                            queue
                                .queue
                                .as_ref()
                                .and_then(|value| value.items.get(queue.index))
                                .cloned()
                        })
                        .flatten();
                    #[cfg(target_os = "linux")]
                    if let Ok(mut snapshot) = event_media_state.write() {
                        snapshot.id = current_item
                            .as_ref()
                            .map(|item| item.id.clone())
                            .unwrap_or_default();
                        snapshot.title = current_item
                            .as_ref()
                            .map(|item| item.title.clone())
                            .unwrap_or_default();
                        snapshot.artist = current_item
                            .as_ref()
                            .map(|item| item.subtitle.clone())
                            .unwrap_or_default();
                        snapshot.cover = current_item
                            .as_ref()
                            .map(|item| item.image.clone())
                            .unwrap_or_default();
                        snapshot.position = state.position.max(0.0);
                        snapshot.duration = state.duration.max(0.0);
                        snapshot.volume = state.volume.clamp(0.0, 100.0);
                        snapshot.paused = state.paused;
                        snapshot.active = state.active;
                        snapshot.can_previous = queue.index > 0;
                        snapshot.can_next = queue.queue.as_ref().is_some_and(|current| {
                            queue.index + 1 < current.items.len() || current.continuation.is_some()
                        });
                        snapshot.repeat =
                            repeat_mode_name(event_repeat_mode.load(Ordering::Acquire)).into();
                    }
                    let account_generation = event_api.session_generation();
                    let next_like_identity = current_item
                        .as_ref()
                        .map(|item| (player_generation, item.id.clone(), account_generation));
                    if next_like_identity != like_identity {
                        like_identity = next_like_identity.clone();
                        let artwork_request = event_current_artwork_request
                            .fetch_add(1, Ordering::AcqRel)
                            .saturating_add(1);
                        let artwork_item = current_item.clone();
                        let artwork_weak = event_weak.clone();
                        let artwork_latest = event_current_artwork_latest.clone();
                        let artwork_remote = event_remote_artwork.clone();
                        let artwork_local = event_local_music.clone();
                        let latest = event_latest_track_like.fetch_add(1, Ordering::AcqRel) + 1;
                        let item = current_item.clone();
                        let weak = event_weak.clone();
                        let owner = event_queue_owner.clone();
                        let player = event_player.clone();
                        let api = event_api.clone();
                        let request_counter = event_latest_track_like.clone();
                        let _ = slint::invoke_from_event_loop({
                            let weak = weak.clone();
                            let item = item.clone();
                            move || {
                                if let Some(ui) = weak.upgrade() {
                                    if let Some(item) = item {
                                        ui.set_current_track_id(item.id.clone().into());
                                        ui.set_current_cover_available(false);
                                        let available = item.kind == "song"
                                            && item.source.as_deref() != Some("local")
                                            && item.id.len() == 11;
                                        ui.set_current_track_shareable(available);
                                        ui.set_track_liked(false);
                                        ui.set_track_like_busy(
                                            available && ui.get_account_session_authenticated(),
                                        );
                                        ui.set_track_like_status("".into());
                                    } else {
                                        ui.set_current_track_id("".into());
                                        ui.set_current_cover_available(false);
                                        ui.set_current_cover(slint::Image::default());
                                        ui.set_current_track_shareable(false);
                                        ui.set_track_liked(false);
                                        ui.set_track_like_busy(false);
                                        ui.set_track_like_status("".into());
                                    }
                                }
                            }
                        });
                        if let Some(item) = artwork_item {
                            tokio::spawn(async move {
                                let path = load_player_artwork(&item, &artwork_local, &artwork_remote).await;
                                let _ = slint::invoke_from_event_loop(move || {
                                    if artwork_latest.load(Ordering::Acquire) != artwork_request {
                                        return;
                                    }
                                    if let Some(ui) = artwork_weak.upgrade() {
                                        if let Some(image) = path.and_then(|path| {
                                            slint::Image::load_from_path(&path).ok()
                                        }) {
                                            ui.set_current_cover(image);
                                            ui.set_current_cover_available(true);
                                        }
                                    }
                                });
                            });
                        }
                        if let Some(item) = item.filter(|item| {
                            item.kind == "song"
                                && item.source.as_deref() != Some("local")
                                && item.id.len() == 11
                        }) {
                            let id = item.id.clone();
                            tokio::spawn(async move {
                                if api.authenticated().await {
                                    let result = api.track_like(id.clone()).await;
                                    let snapshot = owner.snapshot();
                                    let current = snapshot.player_generation
                                        == Some(player.generation())
                                        && snapshot
                                            .queue
                                            .as_ref()
                                            .and_then(|q| q.items.get(snapshot.index))
                                            .is_some_and(|now| now.id == id);
                                    if request_counter.load(Ordering::Acquire) != latest
                                        || api.session_generation() != account_generation
                                        || !current
                                    {
                                        return;
                                    }
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(ui) = weak.upgrade() {
                                            if ui.get_current_track_id().as_str() != id {
                                                return;
                                            }
                                            ui.set_track_like_busy(false);
                                            match result {
                                                Ok(Some(liked)) => {
                                                    ui.set_track_liked(liked);
                                                    ui.set_track_like_status("".into());
                                                }
                                                Ok(None) => {
                                                    ui.set_track_liked(false);
                                                    ui.set_track_like_status(
                                                        "Статус отметки не получен".into(),
                                                    );
                                                }
                                                Err(_) => {
                                                    ui.set_track_like_status(
                                                        "Не удалось загрузить отметку нравится"
                                                            .into(),
                                                    );
                                                }
                                            }
                                        }
                                    });
                                } else {
                                    let weak = weak.clone();
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(ui) = weak.upgrade() {
                                            ui.set_track_like_busy(false);
                                        }
                                    });
                                }
                            });
                        }
                    }
                    if event_lyrics_active.load(Ordering::Acquire)
                        && queue.player_generation == Some(player_generation)
                    {
                        request_current_lyrics(
                            LyricsRequest {
                                weak: event_weak.clone(),
                                latest: event_lyrics_latest.clone(),
                                requested_generation: event_lyrics_requested_generation.clone(),
                                active: event_lyrics_active.clone(),
                                owner: event_queue_owner.clone(),
                                player: event_player.clone(),
                                api: event_lyrics_api.clone(),
                                local_music: event_local_music.clone(),
                                recordings: event_lyrics_recordings.clone(),
                                lyrics: event_lyrics_cache.clone(),
                                choices: event_lyric_choices.clone(),
                                view: event_lyrics_view.clone(),
                                runtime: tokio::runtime::Handle::current(),
                            },
                            false,
                        );
                        if let Some((_, lyrics)) = event_lyrics_view
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .as_ref()
                            .filter(|(generation, _)| *generation == player_generation)
                        {
                            let lyrics = lyrics.clone();
                            let position = state.position;
                            let weak = event_weak.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak.upgrade() {
                                    if ui.get_lyrics_view_open() {
                                        ui.set_lyric_current_index(lyric_index(
                                            &lyrics,
                                            position - f64::from(ui.get_lyric_offset()),
                                        ));
                                    }
                                }
                            });
                        }
                    }
                    if let Some(item) = current_item {
                        if let Some((mut item, playback)) = history_progress.observe_at(
                            player_generation,
                            &state,
                            &item,
                            std::time::Instant::now(),
                        ) {
                            if item.source.as_deref() == Some("local") {
                                item.image.clear();
                            }
                            let history = event_history.clone();
                            let active = event_history_active.clone();
                            let latest = event_history_latest.clone();
                            let latest_render = event_history_render.clone();
                            let catalog = event_history_catalog.clone();
                            let weak = event_weak.clone();
                            tokio::spawn(async move {
                                if history.record(item, playback).await.is_ok()
                                    && active.load(Ordering::Acquire)
                                {
                                    let request = latest.load(Ordering::Acquire);
                                    let render = latest_render.fetch_add(1, Ordering::AcqRel) + 1;
                                    show_history_page(HistoryPageRequest {
                                        weak,
                                        request,
                                        latest_request: latest,
                                        latest_render,
                                        render,
                                        catalog,
                                        history,
                                        runtime: tokio::runtime::Handle::current(),
                                    });
                                }
                            });
                        }
                    } else {
                        history_progress.reset();
                    }
                    let weak = event_weak.clone();
                    let restore_position = event_restore_position.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_playing(state.active && !state.paused);
                            ui.set_buffering(state.buffering);
                            ui.set_volume(state.volume.clamp(0.0, 100.0) as f32);
                            if state.active
                                || restore_position.load(Ordering::Acquire) == 0.0f64.to_bits()
                            {
                                ui.set_position(state.position as f32);
                                ui.set_duration(state.duration as f32);
                            }
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::TrackEnded { generation } => {
                    let transition = event_queue_owner.advance_from_player(
                        generation,
                        repeat_mode_from_code(event_repeat_mode.load(Ordering::Acquire)),
                    );
                    if !matches!(
                        &transition,
                        neisora_player::queue_owner::QueueAction::Finished
                    ) {
                        let owner = event_queue_owner.clone();
                        let player = event_player.clone();
                        let local_music = event_local_music.clone();
                        let api = event_api.clone();
                        let refresh_chain = event_refresh_chain.clone();
                        let weak = event_weak.clone();
                        tokio::spawn(async move {
                            if execute_queue_action(
                                QueueExecution {
                                    api,
                                    player,
                                    local_music,
                                    owner,
                                    refresh_chain,
                                    weak: weak.clone(),
                                },
                                transition,
                                None,
                                0.0,
                            )
                            .await
                            .is_err()
                            {
                                set_status(
                                    weak,
                                    "Не удалось продолжить очередь после окончания трека.",
                                );
                            }
                        });
                    }
                    let weak = event_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_playing(false);
                            ui.set_buffering(false);
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::AudioOutput(snapshot) => {
                    let weak = event_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            apply_audio_outputs(&ui, &snapshot);
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::AudioLevel(level) => {
                    let settings = event_appearance.preferences.lock().await.visualizer.clone();
                    let now = std::time::Instant::now();
                    let elapsed = now.duration_since(visualizer_at).as_secs_f64();
                    visualizer_at = now;
                    if settings.mode == "off" {
                        visualizer_rms = 0.0;
                        visualizer_peak = 0.0;
                    } else {
                        visualizer_rms = visualizer_level_step(
                            visualizer_rms,
                            level.rms,
                            elapsed,
                            settings.speed,
                        );
                        visualizer_peak = visualizer_level_step(
                            visualizer_peak,
                            level.peak,
                            elapsed,
                            (settings.speed * 1.6).clamp(0.5, 2.0),
                        );
                    }
                    let rms = visualizer_rms as f32;
                    let peak = visualizer_peak as f32;
                    let weak = event_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_visualizer_rms(rms);
                            ui.set_visualizer_peak(peak);
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::SleepTimerState(snapshot) => {
                    let weak = event_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            apply_sleep_timer(&ui, &snapshot);
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::ListeningSync(snapshot) => {
                    let weak = event_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            apply_listening_sync(&ui, &snapshot);
                        }
                    });
                }
                neisora_player::player_events::PlayerEvent::SleepTimerFired => {
                    set_status(event_weak.clone(), "Таймер сна остановил музыку.");
                }
                neisora_player::player_events::PlayerEvent::Error(error) => {
                    eprintln!("native preview player error: {error}");
                }
                _ => {}
            }
        }
    });

    let checkpoint_owner = queue_owner.clone();
    let checkpoint_player = player.clone();
    let checkpoint_store = session_store.clone();
    let checkpoint_position = restore_position.clone();
    let checkpoint_duration = restore_duration.clone();
    let checkpoint_weak = weak.clone();
    runtime.spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if save_checkpoint(
                checkpoint_owner.clone(),
                checkpoint_player.clone(),
                checkpoint_store.clone(),
                checkpoint_position.clone(),
                checkpoint_duration.clone(),
            )
            .await
            .is_err()
            {
                set_status(
                    checkpoint_weak.clone(),
                    "Не удалось сохранить очередь на этом устройстве.",
                );
            }
        }
    });
    let exit_owner = queue_owner.clone();
    let exit_player = player.clone();
    let exit_store = session_store.clone();
    let exit_position = restore_position.clone();
    let exit_duration = restore_duration.clone();

    let initial_api = api.clone();
    let initial_runtime = runtime.handle().clone();
    let initial_latest = latest_request.clone();
    let initial_weak = weak.clone();
    let initial_catalog = catalog.clone();
    let initial_feed_state = catalog_feed_state.clone();
    let initial_request = initial_latest.fetch_add(1, Ordering::AcqRel) + 1;
    initial_runtime.spawn(async move {
        let result = initial_api.browse(json!({"browseId":"FEmusic_home"})).await;
        show_feed(
            initial_weak,
            initial_request,
            initial_latest,
            initial_catalog,
            initial_feed_state,
            false,
            result,
        );
    });

    let run_result = window.run();
    login_cancel.send_replace(true);
    runtime.block_on(async {
        let _ = save_checkpoint(
            exit_owner,
            exit_player.clone(),
            exit_store,
            exit_position,
            exit_duration,
        )
        .await;
        let volume = exit_player.snapshot().await.volume;
        let _ = exit_player
            .control("volume_commit".into(), Some(volume))
            .await;
        exit_player.shutdown().await;
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    run_result?;
    Ok(())
}
