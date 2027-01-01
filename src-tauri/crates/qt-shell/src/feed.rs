use super::*;
use std::time::{Duration, Instant};

const AGAIN: &str = "Послушать ещё раз";
fn credit_item(credit: &neisora_core::model::Credit, kind: &str) -> Option<Item> {
    if !credit.valid() || (kind == "album") != credit.id.starts_with("MPRE") {
        return None;
    }
    let mut item = neisora_core::model::parse_item(
        &json!({"musicTwoRowItemRenderer":{"title":credit.name,"navigationEndpoint":credit.endpoint()}}),
    )?;
    item.kind = kind.into();
    Some(item)
}

// Only suppress dedicated video shelves. Mixed music recommendations, search
// and playlists can legitimately contain a video as the only available track.
fn music_home(feed: &mut Feed) {
    feed.sections.retain(|section| {
        let title = section.title.trim().to_lowercase().replace('ё', "е");
        let video_shelf = title.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "видеоклипы" | "видеоклипов" | "клипы" | "клипов" | "videos"
            )
        }) || matches!(title.as_str(), "видео" | "music video");
        !video_shelf && section.items.iter().any(|i| !i.is_music_video)
    });
}
fn is_again(title: &str) -> bool {
    matches!(
        title.trim().to_lowercase().replace('ё', "е").as_str(),
        "listen again"
            | "play again"
            | "послушать еще раз"
            | "послушайте еще раз"
            | "слушать снова"
            | "слушать еще раз"
            | "послушайте снова"
    )
}

fn add_again(home: &mut Feed, history: Option<Feed>, turn: usize, blocked: impl Fn(&Item) -> bool) {
    if !home.authenticated {
        return;
    }
    let native = home
        .sections
        .iter()
        .position(|section| is_again(&section.title));
    let mut pool = native
        .map(|index| home.sections.remove(index).items)
        .unwrap_or_default();
    if let Some(history) = history.filter(|f| f.authenticated) {
        pool.extend(
            history
                .sections
                .into_iter()
                .flat_map(|s| s.items)
                .filter(|i| i.kind == "song")
                .take(60),
        );
    }
    let mut seen = HashSet::new();
    pool.retain(|i| {
        !i.id.is_empty()
            && i.kind != "artist"
            && i.available != Some(false)
            && i.source.as_deref() != Some("local")
            && !blocked(i)
            && seen.insert(i.id.clone())
    });
    if pool.is_empty() {
        return;
    }
    // Keep the first few provider picks anchored and vary the remaining page.
    let pinned = pool.len().saturating_sub(2).min(3);
    let tail = &mut pool[pinned..];
    let step = if tail.len() > 6 { 4 } else { 1 };
    tail.rotate_left(turn.wrapping_mul(step) % tail.len());
    pool.truncate(27);
    let after_filters = home
        .sections
        .iter()
        .take_while(|s| s.items.iter().all(|i| i.kind == "navigation"))
        .count();
    home.sections.insert(
        after_filters,
        neisora_core::model::Section {
            title: AGAIN.into(),
            subtitle: String::new(),
            items: pool,
        },
    );
}

const TAB_TTL: Duration = Duration::from_secs(300);

struct CachedTab {
    account: u64,
    english: bool,
    loaded: Instant,
    feed: Arc<Feed>,
}

#[derive(Default)]
struct Tabs {
    revision: u64,
    entries: HashMap<String, CachedTab>,
}

impl Tabs {
    fn key(action: &str, args: &Value) -> Option<String> {
        match action {
            "home" | "overview" | "mixes" | "liked" => Some(action.into()),
            "library" => Some(format!(
                "library:{}",
                args["category"].as_str().unwrap_or("playlists")
            )),
            _ => None,
        }
    }

    fn get(
        &mut self,
        key: &str,
        account: u64,
        english: bool,
        authenticated: bool,
    ) -> Option<Arc<Feed>> {
        self.entries.retain(|_, tab| {
            tab.account == account
                && tab.english == english
                && tab.feed.authenticated == authenticated
                && tab.loaded.elapsed() < TAB_TTL
        });
        self.entries.get(key).map(|t| t.feed.clone())
    }

    fn insert(&mut self, revision: u64, key: String, tab: CachedTab) {
        if self.revision != revision
            || tab.feed.sections.is_empty()
            || tab
                .feed
                .sections
                .iter()
                .map(|s| s.items.len())
                .sum::<usize>()
                > 1000
        {
            return;
        }
        if self.entries.len() >= 12 {
            if let Some(old) = self
                .entries
                .iter()
                .min_by_key(|(_, t)| t.loaded)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&old);
            }
        }
        self.entries.insert(key, tab);
    }
}

#[derive(Clone)]
struct Target {
    key: u64,
    action: String,
    args: Value,
    account: u64,
}
#[derive(Default)]
pub(super) struct Navigation {
    entries: Vec<Target>,
    tabs: Tabs,
    cursor: usize,
    home_turn: usize,
}
impl Navigation {
    pub(super) fn invalidate_tabs(&mut self) {
        self.tabs.revision += 1;
        self.tabs.entries.clear();
    }

    pub(super) fn refreshes_playlist_changes(&self) -> bool {
        self.entries.get(self.cursor).is_some_and(|target| {
            matches!(target.action.as_str(), "browse" | "library")
                || (target.action == "search"
                    && matches!(
                        neisora_core::sharing::parse_link(
                            target.args["query"].as_str().unwrap_or_default()
                        ),
                        Ok(Some(neisora_core::sharing::Link::Collection(_)))
                    ))
        })
    }
    pub(super) fn showing_history(&self) -> bool {
        self.entries
            .get(self.cursor)
            .is_some_and(|target| target.action == "history")
    }
}
pub(super) struct FeedState {
    home: bool,
    pub request: u64,
    pub account: u64,
    pub continuation: Option<Value>,
    pub collection: Option<neisora_core::library::Collection>,
    pub sections: usize,
    pub busy: bool,
    pub row_keys: Vec<String>,
}
impl FeedState {
    pub(super) fn save_collection(
        &mut self,
        request: u64,
        account: u64,
        browse_id: &str,
        saved: bool,
    ) -> Option<neisora_core::library::Collection> {
        if self.request != request || self.account != account {
            return None;
        }
        let collection = self
            .collection
            .as_mut()
            .filter(|collection| collection.browse_id == browse_id)?;
        collection.saved = Some(saved);
        Some(collection.clone())
    }
}
impl Backend {
    pub(super) async fn more_feed(self: &Arc<Self>) -> Result<(), String> {
        let (request, account, endpoint, offset) = {
            let mut active = self.feed_state.lock().unwrap();
            let Some(feed) = active.as_mut() else {
                return Ok(());
            };
            if feed.busy
                || feed.request != self.page.load(Ordering::Acquire)
                || feed.account != self.api.session_generation()
            {
                return Ok(());
            }
            let Some(endpoint) = feed.continuation.clone() else {
                return Ok(());
            };
            feed.busy = true;
            (feed.request, feed.account, endpoint, feed.sections)
        };
        self.view_state(request, json!({"moreLoading":true}));
        let result = if endpoint.get("search").is_some() {
            self.api.search_more(endpoint.clone()).await
        } else {
            self.api.browse(endpoint.clone()).await
        };
        let mut active = self.feed_state.lock().unwrap();
        let Some(feed) = active.as_mut().filter(|f| {
            f.request == request
                && f.account == account
                && f.continuation.as_ref() == Some(&endpoint)
        }) else {
            return Ok(());
        };
        if self.page.load(Ordering::Acquire) != request || self.api.session_generation() != account
        {
            return Ok(());
        }
        feed.busy = false;
        let mut next = match result {
            Ok(next) => next,
            Err(_) => {
                self.view_state(request, json!({"moreLoading":false}));
                state(json!({"notice":"Не удалось загрузить продолжение. Попробуй ещё раз."}));
                return Ok(());
            }
        };
        if feed.home {
            music_home(&mut next);
        }
        let mut shown = Vec::new();
        let mut catalog = self.catalog.lock().unwrap();
        if self.page.load(Ordering::Acquire) != request {
            return Ok(());
        }
        for (section_index, section) in next.sections.iter().enumerate() {
            let items: Vec<_> = section
                .items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let key = format!("{request}:{}:{index}", offset + section_index);
                    if item.kind == "song" {
                        feed.row_keys.push(key.clone());
                    }
                    catalog.insert(key.clone(), item.clone());
                    let mut shown = present(item, &key);
                    shown["rowNumber"] = json!(index + 1);
                    shown
                })
                .collect();
            if !items.is_empty() {
                shown.push(json!({"title":section.title,"subtitle":section.subtitle,"cards":section.items.iter().any(|i|i.kind!="song"),"items":items}));
            }
        }
        feed.sections += next.sections.len();
        feed.continuation = next.continuation.filter(|token| token != &endpoint);
        // Append model rows rather than resetting the list and its scroll anchor.
        for section in shown {
            publish(
                json!({"type":"append-sections","viewGeneration":request.to_string(),"sections":[section]}),
            );
        }
        self.view_state(
            request,
            json!({"hasMore":feed.continuation.is_some(),"moreLoading":false}),
        );
        Ok(())
    }
    pub(super) async fn feed(
        self: Arc<Self>,
        action: &str,
        mut args: Value,
        request: u64,
    ) -> Result<(), String> {
        if self.page.load(Ordering::Acquire) != request {
            return Ok(());
        }
        // Match the reference navigation: account-only sidebar destinations
        // lead to Settings until the user connects a session.
        let action = if matches!(action, "library" | "liked") {
            let account = self.api.session_generation();
            let connected = self.api.authenticated().await;
            if self.page.load(Ordering::Acquire) != request
                || self.api.session_generation() != account
            {
                return Ok(());
            }
            if connected {
                action
            } else {
                args = json!({});
                "settings"
            }
        } else {
            action
        };
        let action = if action == "details" {
            let key = args["key"].as_str().unwrap_or_default();
            if key == "current"
                && args["generation"] != self.owner.playback_generation().to_string()
            {
                return Ok(());
            }
            let mut item = self.item_for_key(key).ok_or("Список обновился")?;
            if let Some(index) = args["artist"].as_u64() {
                let credit = item
                    .artist_links
                    .get(index as usize)
                    .ok_or("У артиста пока нет страницы")?;
                item = credit_item(credit, "artist").ok_or("У артиста пока нет страницы")?;
            } else if args["album"] == true {
                item = credit_item(
                    item.album_link.as_ref().ok_or("У трека пока нет альбома")?,
                    "album",
                )
                .ok_or("У трека пока нет альбома")?;
            }
            let target = if item.kind == "song" {
                "track"
            } else {
                "browse"
            };
            args = json!({"entry":item});
            target
        } else {
            action
        };
        if action == "browse" && args.get("entry").is_none() {
            let item = self
                .catalog
                .lock()
                .unwrap()
                .get(args["key"].as_str().unwrap_or_default())
                .cloned()
                .ok_or("Подборка уже обновилась")?;
            args = json!({"entry":item});
        }
        let target = {
            let mut navigation = self.navigation.lock().unwrap();
            let account = self.api.session_generation();
            navigation.entries.retain(|t| t.account == account);
            navigation.cursor = navigation
                .cursor
                .min(navigation.entries.len().saturating_sub(1));
            if self.page.load(Ordering::Acquire) != request {
                return Ok(());
            }
            if action == "back" {
                navigation.cursor = navigation.cursor.saturating_sub(1);
            } else if action == "forward" {
                navigation.cursor =
                    (navigation.cursor + 1).min(navigation.entries.len().saturating_sub(1));
            } else if action != "refresh" {
                let cursor = navigation.cursor;
                navigation.entries.truncate(cursor + 1);
                let same = navigation
                    .entries
                    .last()
                    .is_some_and(|t| t.action == action && (t.args == args || action == "local"));
                if same {
                    navigation.entries.pop();
                }
                navigation.entries.push(Target {
                    key: request,
                    action: action.into(),
                    args,
                    account,
                });
                if navigation.entries.len() > 40 {
                    navigation.entries.remove(0);
                }
                navigation.cursor = navigation.entries.len() - 1;
            }
            let target = navigation
                .entries
                .get(navigation.cursor)
                .cloned()
                .unwrap_or(Target {
                    key: request,
                    action: "home".into(),
                    args: json!({}),
                    account,
                });
            if action == "refresh" {
                if target.action == "home" {
                    navigation.home_turn = navigation.home_turn.wrapping_add(1);
                }
                if let Some(key) = Tabs::key(&target.action, &target.args) {
                    navigation.tabs.entries.remove(&key);
                }
            }
            self.view_state(request,json!({"canGoBack":navigation.cursor>0,"canGoForward":navigation.cursor+1<navigation.entries.len()}));
            target
        };
        self.view_state(request,json!({"playlistBusy":false,"collectionBusy":false,"playlistError":"","navigationKey":target.key.to_string(),"navigationRequest":request.to_string(),"navigationRestore":matches!(action,"back"|"forward"),"navigationUsesFeed":!matches!(target.action.as_str(),"local"|"settings"|"history")}));
        self.local_active
            .store(target.action == "local", Ordering::Release);
        self.settings_active
            .store(target.action == "settings", Ordering::Release);
        if target.action == "settings" {
            self.view_state(request,json!({"page":"settings","title":"Настройки","loading":false,"status":"","sections":[],"hasMore":false}));
            return self.settings_state().await;
        }
        if target.action == "local" {
            self.local_command("local", &target.args, request).await
        } else {
            self.load_feed(&target.action, target.args, request).await
        }
    }
    async fn track_page(&self, mut item: Item, account: u64) -> Result<Feed, String> {
        if item.artist_links.is_empty() && item.source.as_deref() != Some("local") {
            // Metadata only: opening a page never starts audio or reports a play.
            if let Ok(data) = self.api.request_for_track_page(&item.id, account).await {
                if let Some(mut found) = neisora_core::model::queue(&data, &item.endpoint)
                    .and_then(|q| q.items.into_iter().find(|i| i.id == item.id))
                {
                    if found.image.is_empty() {
                        found.image = item.image.clone()
                    }
                    item = found;
                }
            }
        }
        if self.api.session_generation() != account {
            return Err("Сессия изменилась".into());
        }
        let mut sections = vec![neisora_core::model::Section {
            title: "Трек".into(),
            subtitle: String::new(),
            items: vec![item.clone()],
        }];
        if let Some(album) = item
            .album_link
            .as_ref()
            .and_then(|c| credit_item(c, "album"))
        {
            sections.push(neisora_core::model::Section {
                title: "Альбом".into(),
                subtitle: String::new(),
                items: vec![album],
            });
        }
        let artists: Vec<_> = item
            .artist_links
            .iter()
            .filter_map(|c| credit_item(c, "artist"))
            .collect();
        if !artists.is_empty() {
            sections.push(neisora_core::model::Section {
                title: "Артисты".into(),
                subtitle: String::new(),
                items: artists,
            })
        }
        Ok(Feed {
            title: item.title,
            collection: None,
            sections,
            continuation: None,
            authenticated: self.api.authenticated().await,
        })
    }
    async fn home_feed(&self, account: u64, authenticated: bool) -> Result<Feed, String> {
        let turn = self.navigation.lock().unwrap().home_turn;
        let home = self.api.browse(json!({"browseId":"FEmusic_home"}));
        if !authenticated {
            return home.await;
        }
        let recent =
            tokio::time::timeout(Duration::from_millis(2500), self.api.recent_music(account));
        let (home, recent) = tokio::join!(home, recent);
        let mut home = home?;
        if self.api.session_generation() != account {
            return Err("Сессия изменилась".into());
        }
        add_again(&mut home, recent.ok().and_then(Result::ok), turn, |i| {
            self.blocked(i)
        });
        Ok(home)
    }

    pub(super) async fn load_feed(
        self: Arc<Self>,
        action: &str,
        args: Value,
        request: u64,
    ) -> Result<(), String> {
        if self.page.load(Ordering::Acquire) != request {
            return Ok(());
        }
        let account = self.api.session_generation();
        self.view_state(request, json!({"feedError":false}));
        if matches!(action, "library" | "liked") && !self.api.authenticated().await {
            self.view_state(request,json!({"page":action,"libraryCategory":args["category"],"title":if action=="liked"{"Мне нравится"}else{"Медиатека"},"loading":false,"status":"Подключи YouTube в настройках, чтобы открыть свою медиатеку.","sections":[],"collection":null,"hasMore":false,"authenticated":false}));
            return Ok(());
        }
        let key = Tabs::key(action, &args);
        let english = self.api.english();
        let authenticated = self.api.authenticated().await;
        if self.page.load(Ordering::Acquire) != request || self.api.session_generation() != account
        {
            return Ok(());
        }
        let (revision, cached) = {
            let mut nav = self.navigation.lock().unwrap();
            (
                nav.tabs.revision,
                key.as_ref()
                    .and_then(|k| nav.tabs.get(k, account, english, authenticated)),
            )
        };
        let mut history_times = Vec::new();
        // Rebuild row keys and continuation ownership for each visit. Never reuse
        // UI commands or a previous view generation, even on a memory hit.
        let (page, heading, feed) = if let Some(feed) = cached {
            let heading = match action {
                "mixes" => "Твои миксы",
                "library" => "Медиатека",
                "liked" => "Мне нравится",
                "overview" => "Открывай новое",
                _ => "Для тебя",
            };
            (action, heading.to_owned(), feed)
        } else {
            let (page, heading, result) = match action {
                "mixes" => {
                    self.view_state(request,json!({"page":"mixes","title":"Твои миксы","loading":true,"status":"Загружаем музыку…","sections":[]}));
                    (
                        "mixes",
                        "Твои миксы".into(),
                        self.api
                            .browse(json!({"browseId":"FEmusic_mixed_for_you"}))
                            .await,
                    )
                }
                "library" => {
                    let category = args["category"].as_str().unwrap_or("playlists");
                    let title = "Медиатека";
                    self.view_state(request,json!({"page":"library","libraryCategory":category,"title":title,"loading":true,"status":"Загружаем медиатеку…","sections":[]}));
                    (
                        "library",
                        title.into(),
                        self.api.library(category.into()).await,
                    )
                }
                "liked" => {
                    self.view_state(request,json!({"page":"liked","title":"Мне нравится","loading":true,"status":"Загружаем музыку…","sections":[]}));
                    (
                        "liked",
                        "Мне нравится".into(),
                        self.api.browse(json!({"browseId":"VLLM"})).await,
                    )
                }
                "history" => {
                    let entries = self.history.list().await;
                    history_times = entries.iter().map(|entry| entry.played_at).collect();
                    (
                        "history",
                        "История".into(),
                        Ok(Feed {
                            collection: None,
                            title: "История".into(),
                            sections: vec![neisora_core::model::Section {
                                title: "Недавно прослушано".into(),
                                subtitle: String::new(),
                                items: entries.into_iter().map(|e| e.item).collect(),
                            }],
                            continuation: None,
                            authenticated: self.api.authenticated().await,
                        }),
                    )
                }
                "search" => {
                    let query = args["query"].as_str().unwrap_or_default().trim().to_owned();
                    if query.is_empty() || query.len() > 512 {
                        return Err("Некорректный запрос".into());
                    }
                    let link = neisora_core::sharing::parse_link(&query);
                    let page =
                        if matches!(link, Ok(Some(neisora_core::sharing::Link::Collection(_)))) {
                            "collection"
                        } else {
                            "search"
                        };
                    let mut heading = if matches!(link, Ok(None)) {
                        format!("Поиск: {query}")
                    } else {
                        "YouTube Music".to_owned()
                    };
                    self.view_state(request,json!({"page":page,"title":heading,"loading":true,"status":"Ищем музыку…","sections":[]}));
                    let filter = serde_json::from_value(args["filter"].clone()).unwrap_or_default();
                    self.view_state(request, json!({"searchQuery":query,"searchFilter":filter}));
                    let result = self.api.search_filtered(query, filter).await;
                    if page == "collection" {
                        if let Ok(feed) = &result {
                            if !feed.title.is_empty() {
                                heading = feed.title.clone()
                            }
                        }
                    }
                    (page, heading, result)
                }
                "track" => {
                    let item: Item = serde_json::from_value(args["entry"].clone())
                        .map_err(|_| "Трек уже обновился")?;
                    let title = item.title.clone();
                    self.view_state(request,json!({"page":"track","title":title,"loading":true,"status":"Открываем трек…","sections":[]}));
                    ("track", title, self.track_page(item, account).await)
                }
                "browse" => {
                    let item: Item = serde_json::from_value(args["entry"].clone())
                        .map_err(|_| "Подборка уже обновилась")?;
                    self.view_state(request,
                    json!({"page":"collection","title":item.title,"loading":true,"status":"Открываем подборку…","sections":[]}),
                );
                    (
                        "collection",
                        item.title.clone(),
                        self.api.browse(item.endpoint).await,
                    )
                }
                "overview" => {
                    self.view_state(request,
                    json!({"page":"overview","title":"Открывай новое","loading":true,"status":"Загружаем музыку…","sections":[]}),
                );
                    (
                        "overview",
                        "Открывай новое".into(),
                        self.api.browse(json!({"browseId":"FEmusic_explore"})).await,
                    )
                }
                _ => {
                    self.view_state(request,
                    json!({"page":"home","title":"Для тебя","loading":true,"status":"Загружаем музыку…","sections":[]}),
                );
                    (
                        "home",
                        "Для тебя".into(),
                        self.home_feed(account, authenticated)
                            .await
                            .map(|mut feed| {
                                music_home(&mut feed);
                                feed
                            }),
                    )
                }
            };
            if self.page.load(Ordering::Acquire) != request {
                return Ok(());
            }
            if self.api.session_generation() != account {
                return Ok(());
            }
            let stage = if action == "search" {
                neisora_core::diagnostics::Stage::Search
            } else {
                neisora_core::diagnostics::Stage::Browse
            };
            self.player.diagnostics.record(
                stage,
                if result.is_ok() {
                    neisora_core::diagnostics::Outcome::Ready
                } else {
                    neisora_core::diagnostics::Outcome::Failed
                },
                result.as_ref().err().map(String::as_str),
            );
            let feed = match result {
                Ok(feed) => Arc::new(feed),
                Err(error) => {
                    let authenticated = self.api.authenticated().await;
                    if self.api.session_generation() != account {
                        return Ok(());
                    }
                    // This loader also runs after login, outside the ordinary feed
                    // dispatcher. Finish its error state here for every caller.
                    self.view_state(request,json!({
                    "authenticated":authenticated,"loading":false,"feedError":true,
                    "hasMore":false,"moreLoading":false,
                    "status":if error=="Некорректная ссылка YouTube"{"Некорректная ссылка YouTube"}else{"Музыка пока не загрузилась. Проверь подключение и попробуй обновить страницу."}
                }));
                    return Ok(());
                }
            };
            if let Some(key) = key {
                let mut nav = self.navigation.lock().unwrap();
                if self.page.load(Ordering::Acquire) == request
                    && self.api.session_generation() == account
                    && self.api.english() == english
                {
                    nav.tabs.insert(
                        revision,
                        key,
                        CachedTab {
                            account,
                            english,
                            loaded: Instant::now(),
                            feed: feed.clone(),
                        },
                    );
                }
            }
            (page, heading, feed)
        };
        {
            let mut active = self.feed_state.lock().unwrap();
            if self.page.load(Ordering::Acquire) != request {
                return Ok(());
            }
            *active = Some(FeedState {
                home: page == "home",
                request,
                account,
                continuation: feed.continuation.clone(),
                collection: feed.collection.clone(),
                sections: feed.sections.len(),
                busy: false,
                row_keys: feed
                    .sections
                    .iter()
                    .enumerate()
                    .flat_map(|(section, s)| {
                        s.items
                            .iter()
                            .enumerate()
                            .filter(|(_, i)| i.kind == "song")
                            .map(move |(index, _)| format!("{request}:{section}:{index}"))
                    })
                    .collect(),
            });
        }
        let mut sections = Vec::new();
        let mut catalog = Catalog::default();
        for (section_index, section) in feed.sections.iter().enumerate() {
            let mut items = Vec::new();
            for (index, item) in section.items.iter().enumerate() {
                let key = format!("{request}:{section_index}:{index}");
                catalog.insert(key.clone(), item.clone());
                let mut shown = present(item, &key);
                shown["rowNumber"] = json!(index + 1);
                if action == "history" {
                    shown["playedAt"] =
                        json!(history_times.get(index).copied().unwrap_or_default());
                }
                items.push(shown);
            }
            if !items.is_empty() {
                sections.push(json!({"again":page=="home" && section.title==AGAIN,"title":section.title,"subtitle":section.subtitle,"cards":section.items.iter().any(|i|i.kind != "song"),"items":items}));
            }
        }
        if self.page.load(Ordering::Acquire) != request {
            return Ok(());
        }
        {
            let mut active = self.catalog.lock().unwrap();
            if self.page.load(Ordering::Acquire) != request {
                return Ok(());
            }
            *active = catalog;
        }
        self.view_state(request,
            json!({"page":page,"libraryCategory":args["category"],"title":heading,"authenticated":feed.authenticated,"hasMore":feed.continuation.is_some(),"moreLoading":false,"collection":feed.collection,"sections":sections,"loading":false,"status":if sections.is_empty(){"Ничего не найдено"}else{""}}),
        );
        for item in feed
            .sections
            .iter()
            .take(3)
            .flat_map(|s| s.items.iter().take(8))
        {
            self.image(item);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_filters_video_sections_and_keeps_mixed_recommendations() {
        let row = |name: &str| json!({"musicResponsiveListItemRenderer":{"title":name,"playlistItemData":{"videoId":"abcdefghijk"}}});
        let shelf = |title: &str, items: Vec<Value>| json!({"musicShelfRenderer":{"title":title,"contents":items}});
        let video = row("A (Official Music Video)");
        let song = row("B");
        let mut page = neisora_core::model::feed(
            &json!({"contents":[
              shelf("Новые видеоклипы",vec![song.clone()]),shelf("Recommended music videos",vec![song.clone()]),
              shelf("Trending",vec![video.clone()]),shelf("Mix",vec![video,song])
            ]}),
            true,
        );
        music_home(&mut page);
        assert_eq!(page.sections.len(), 1);
        assert_eq!(page.sections[0].items.len(), 2);
    }
    #[test]
    fn again_rotates_history_without_duplicates_or_banned_tracks() {
        let feed = |title: &str, ids: Vec<usize>| {
            let items = ids
                .into_iter()
                .map(|n| {
                    json!({"musicResponsiveListItemRenderer":{
                        "title":{"simpleText":format!("Song {n}")},
                        "playlistItemData":{"videoId":format!("{n:011}")}
                    }})
                })
                .collect::<Vec<_>>();
            neisora_core::model::feed(
                &json!({"contents":[{"musicShelfRenderer":{
                    "title":{"simpleText":title},"contents":items
                }}]}),
                true,
            )
        };
        let build = |turn| {
            let mut home = feed("Listen again", vec![0, 1, 2]);
            add_again(
                &mut home,
                Some(feed("Today", (0..40).collect())),
                turn,
                |i| i.title == "Song 6",
            );
            assert_eq!(home.sections.len(), 1);
            let section = home.sections.remove(0);
            assert_eq!(section.title, AGAIN);
            assert_eq!(section.items.len(), 27);
            let ids = section
                .items
                .into_iter()
                .map(|i| i.title)
                .collect::<Vec<_>>();
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 27);
            assert!(!ids.iter().any(|i| i == "Song 6"));
            ids
        };
        let first = build(0);
        let next = build(1);
        assert_eq!(first[..3], next[..3]);
        assert_ne!(first[..9], next[..9]);
        let mut guest = feed("Other", vec![1]);
        guest.authenticated = false;
        add_again(&mut guest, Some(feed("Today", vec![2])), 1, |_| false);
        assert_eq!(guest.sections[0].title, "Other");
    }

    #[test]
    fn tab_cache_obeys_session_language_ttl_and_mutations() {
        let mut nav = Navigation::default();
        let key = |category| Tabs::key("library", &json!({"category":category})).unwrap();
        assert_ne!(key("albums"), key("playlists"));
        assert!(Tabs::key("history", &json!({})).is_none());
        let tab = || CachedTab {
            account: 1,
            english: false,
            loaded: Instant::now(),
            feed: Arc::new(Feed {
                collection: None,
                title: "Test".into(),
                sections: vec![neisora_core::model::Section {
                    title: "Test".into(),
                    subtitle: String::new(),
                    items: vec![],
                }],
                continuation: Some(json!({"token":"test"})),
                authenticated: true,
            }),
        };
        for (account, english, auth) in [(2, false, true), (1, true, true), (1, false, false)] {
            nav.tabs.insert(0, "home".into(), tab());
            assert!(nav
                .tabs
                .get("home", 1, false, true)
                .unwrap()
                .continuation
                .is_some());
            assert!(nav.tabs.get("home", account, english, auth).is_none());
        }
        let mut expired = tab();
        expired.loaded -= TAB_TTL;
        nav.tabs.insert(0, "home".into(), expired);
        assert!(nav.tabs.get("home", 1, false, true).is_none());
        nav.invalidate_tabs();
        nav.tabs.insert(0, "home".into(), tab());
        assert!(nav.tabs.entries.is_empty());
    }

    #[test]
    fn collection_save_keeps_loaded_page_and_rejects_another_owner() {
        let mut feed = FeedState {
            home: false,
            request: 7,
            account: 3,
            continuation: Some(json!({"continuation":"next-page"})),
            collection: Some(neisora_core::library::Collection {
                browse_id: "VLPLfixture".into(),
                playlist_id: "PLfixture".into(),
                saved: Some(false),
                editable: true,
                description: "unchanged".into(),
                privacy: "PRIVATE".into(),
            }),
            sections: 2,
            busy: true,
            row_keys: vec!["7:0:0".into(), "7:1:0".into()],
        };
        for (request, account, id) in [
            (6, 3, "VLPLfixture"),
            (7, 2, "VLPLfixture"),
            (7, 3, "VLPLother"),
        ] {
            assert!(feed.save_collection(request, account, id, true).is_none());
            assert_eq!(feed.collection.as_ref().unwrap().saved, Some(false));
        }
        let updated = feed.save_collection(7, 3, "VLPLfixture", true).unwrap();
        assert_eq!(updated.saved, Some(true));
        assert_eq!(updated.description, "unchanged");
        assert!(updated.editable);
        assert_eq!(feed.request, 7);
        assert_eq!(feed.account, 3);
        assert_eq!(feed.sections, 2);
        assert!(feed.busy);
        assert_eq!(feed.continuation, Some(json!({"continuation":"next-page"})));
        assert_eq!(feed.row_keys, ["7:0:0", "7:1:0"]);
        assert_eq!(
            feed.save_collection(7, 3, "VLPLfixture", false)
                .unwrap()
                .saved,
            Some(false)
        );
    }
}

#[test]
fn credit_navigation_uses_only_provider_browse_ids() {
    let credit = neisora_core::model::Credit {
        id: "UCsynthetic".into(),
        name: "Synthetic artist".into(),
    };
    let artist = credit_item(&credit, "artist").unwrap();
    assert_eq!(artist.id, credit.id);
    assert_eq!(artist.kind, "artist");
    assert!(neisora_core::model::watch_payload(&artist.endpoint).is_none());
}
