use super::*;
use neisora_core::{library::Collection, playlists::Change};
fn eligible_choice(item: &Item, pick: bool, seen: &mut HashSet<String>) -> bool {
    if pick {
        item.kind == "playlist"
            && item
                .id
                .strip_prefix("VL")
                .unwrap_or(&item.id)
                .starts_with("PL")
    } else {
        item.kind == "song"
            && item.source.as_deref() != Some("local")
            && item.id.len() == 11
            && item
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            && seen.insert(item.id.clone())
    }
}
pub(super) struct Context {
    token: u64,
    request: u64,
    account: u64,
    page: u64,
    pick: bool,
    source: Option<Item>,
    target: Option<Collection>,
    continuation: Option<Value>,
    items: HashMap<String, Item>,
    added: HashSet<String>,
    busy: bool,
    modified: bool,
}
impl Backend {
    fn contents_state(&self, request: u64, page: u64, value: Value) {
        if self.contents_request.load(Ordering::Acquire) == request
            && self.page.load(Ordering::Acquire) == page
        {
            publish(
                json!({"type":"state","choicesGeneration":request.to_string(),"viewGeneration":page.to_string(),"state":value}),
            );
        }
    }
    pub(super) fn contents_busy(&self) -> bool {
        self.contents
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|c| c.busy)
    }
    pub(super) fn contents_matches(&self, args: &Value) -> bool {
        let token = args["generation"]
            .as_str()
            .and_then(|v| v.parse::<u64>().ok());
        self.contents.lock().unwrap().as_ref().is_some_and(|c| {
            token == Some(c.token)
                && c.token == self.contents_context.load(Ordering::Acquire)
                && c.account == self.api.session_generation()
        })
    }
    pub(super) fn contents_track(
        &self,
        account: u64,
        page: u64,
        token: Option<u64>,
    ) -> Option<String> {
        self.contents
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| {
                token == Some(c.token)
                    && c.token == self.contents_context.load(Ordering::Acquire)
                    && c.account == account
                    && c.page == page
                    && c.request == self.contents_request.load(Ordering::Acquire)
            })
            .and_then(|c| c.source.as_ref().map(|i| i.id.clone()))
    }

    pub(super) fn item_for_key(&self, key: &str) -> Option<Item> {
        if key == "current" {
            let snapshot = self.owner.shared_snapshot();
            return snapshot
                .queue
                .and_then(|q| q.items.get(snapshot.index).cloned());
        }
        if let Some(key) = key.strip_prefix("queued:") {
            let (generation, index) = key.split_once(':')?;
            let snapshot = self.owner.shared_snapshot();
            if generation != snapshot.queue_generation.to_string() {
                return None;
            }
            return snapshot
                .queue?
                .items
                .get(index.parse::<usize>().ok()?)
                .cloned();
        }
        if key.starts_with("ban:") {
            let search = self.ban_search.lock().unwrap();
            return (search.account == self.api.session_generation()
                && search.request == self.ban_request.load(Ordering::Acquire))
            .then(|| search.catalog.get(key).cloned())
            .flatten();
        }
        self.catalog.lock().unwrap().get(key).cloned()
    }
    pub(super) async fn contents_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
        request: u64,
    ) -> Result<(), String> {
        if action == "playlist-choose" {
            return self.choose_playlist_item(args).await;
        }
        if self.contents_request.load(Ordering::Acquire) != request {
            return Ok(());
        }
        if action == "playlist-reset-search" {
            let mut active = self.contents.lock().unwrap();
            if let Some(context) = active.as_mut().filter(|context| {
                !context.pick
                    && !context.busy
                    && context.account == self.api.session_generation()
                    && context.page == self.page.load(Ordering::Acquire)
            }) {
                context.request = request;
                context.items.clear();
                context.continuation = None;
                publish(
                    json!({"type":"choices","choicesGeneration":request.to_string(),"items":[],"append":false}),
                );
                self.contents_state(
                    request,
                    context.page,
                    json!({"choicesLoading":false,"choicesSearched":false,"choicesError":"","choicesMore":false}),
                );
            }
            return Ok(());
        }
        if action == "playlist-close" {
            let context = {
                let mut active = self.contents.lock().unwrap();
                if !active.as_ref().is_some_and(|c| {
                    args["generation"]
                        .as_str()
                        .and_then(|v| v.parse::<u64>().ok())
                        == Some(c.token)
                        && c.token == self.contents_context.load(Ordering::Acquire)
                        && c.account == self.api.session_generation()
                }) {
                    return Ok(());
                }
                active.take()
            };
            publish(
                json!({"type":"choices","choicesGeneration":request.to_string(),"items":[],"append":false}),
            );
            if let Some(context) = context.filter(|c| {
                c.modified
                    && self.navigation.lock().unwrap().refreshes_playlist_changes()
                    && c.page == self.page.load(Ordering::Acquire)
                    && c.account == self.api.session_generation()
            }) {
                let _ = context;
                let next = self.page.fetch_add(1, Ordering::AcqRel) + 1;
                self.clone().feed("refresh", json!({}), next).await?;
            }
            return Ok(());
        }
        if action == "playlist-pick" || action == "playlist-tracks" {
            let account = self.api.session_generation();
            let page = self.page.load(Ordering::Acquire);
            if !self.api.authenticated().await {
                return Err("Подключи YouTube в настройках".into());
            }
            if self.contents_request.load(Ordering::Acquire) != request
                || self.api.session_generation() != account
                || self.page.load(Ordering::Acquire) != page
            {
                return Ok(());
            }
            let pick = action == "playlist-pick";
            let source = if pick {
                Some(
                    self.item_for_key(args["key"].as_str().unwrap_or("current"))
                        .filter(|i| i.source.as_deref() != Some("local") && i.kind == "song")
                        .ok_or("Выбери трек YouTube Music")?,
                )
            } else {
                None
            };
            let target = if !pick {
                Some(
                    self.feed_state
                        .lock()
                        .unwrap()
                        .as_ref()
                        .filter(|f| f.request == page && f.account == account)
                        .and_then(|f| f.collection.clone())
                        .filter(|c| c.editable)
                        .ok_or("Выбери свой плейлист")?,
                )
            } else {
                None
            };
            let title = source.as_ref().map(|i| i.title.clone()).unwrap_or_default();
            *self.contents.lock().unwrap() = Some(Context {
                token: request,
                request,
                account,
                page,
                pick,
                source,
                target,
                continuation: None,
                items: HashMap::new(),
                added: HashSet::new(),
                busy: false,
                modified: false,
            });
            publish(
                json!({"type":"choices","choicesGeneration":request.to_string(),"viewGeneration":page.to_string(),"items":[],"append":false}),
            );
            self.contents_state(request,page,
                json!({"choicesContext":request.to_string(),"choicesMode":if pick{"pick"}else{"tracks"},"choicesTitle":title,"choicesLoading":false,"choicesSearched":false,"choicesBusy":false,"choicesError":"","choicesMore":false,"choicesAdded":[]}),
            );
            publish(
                json!({"type":"window","choicesGeneration":request.to_string(),"viewGeneration":page.to_string(),"action":"playlist-contents"}),
            );
            if !pick {
                return Ok(());
            }
        }
        self.load_playlist_choices(action, args, request).await
    }
    async fn load_playlist_choices(
        &self,
        action: &str,
        args: &Value,
        request: u64,
    ) -> Result<(), String> {
        let more = args["more"].as_bool().unwrap_or(false);
        let (account, page, endpoint, pick) = {
            let mut active = self.contents.lock().unwrap();
            let Some(context) = active.as_mut() else {
                return Ok(());
            };
            if context.busy
                || context.account != self.api.session_generation()
                || context.page != self.page.load(Ordering::Acquire)
            {
                return Ok(());
            }
            if self.contents_request.load(Ordering::Acquire) != request {
                return Ok(());
            }
            context.request = request;
            let endpoint = if more {
                let Some(endpoint) = context.continuation.clone() else {
                    return Ok(());
                };
                Some(endpoint)
            } else {
                None
            };
            if !more {
                context.items.clear();
                context.continuation = None;
            }
            (context.account, context.page, endpoint, context.pick)
        };
        if !more {
            publish(
                json!({"type":"choices","choicesGeneration":request.to_string(),"items":[],"append":false}),
            );
        }
        self.contents_state(
            request,
            page,
            json!({"choicesLoading":true,"choicesSearched":false,"choicesError":""}),
        );
        let result = if let Some(endpoint) = endpoint {
            self.api.browse(endpoint).await
        } else if action == "playlist-search" {
            self.api
                .search_filtered(
                    args["query"].as_str().unwrap_or_default().into(),
                    neisora_core::search::Filter::Songs,
                )
                .await
        } else {
            self.api.library("playlists".into()).await
        };
        let mut active = self.contents.lock().unwrap();
        let Some(context) = active.as_mut().filter(|c| c.request == request) else {
            return Ok(());
        };
        if self.contents_request.load(Ordering::Acquire) != request
            || self.api.session_generation() != account
            || self.page.load(Ordering::Acquire) != page
        {
            return Ok(());
        }
        match result {
            Ok(feed) => {
                let offset = context.items.len();
                let mut rows = Vec::new();
                let mut seen = HashSet::new();
                for (i, item) in feed
                    .sections
                    .into_iter()
                    .flat_map(|s| s.items)
                    .filter(|item| eligible_choice(item, pick, &mut seen))
                    .enumerate()
                {
                    let key = format!("choice:{request}:{}", offset + i);
                    rows.push(present(&item, &key));
                    context.items.insert(key, item);
                }
                context.continuation = if pick { feed.continuation } else { None };
                for page in rows.chunks(100) {
                    publish(json!({"type":"choices","choicesGeneration":request.to_string(),"viewGeneration":context.page.to_string(),"items":page,"append":true}));
                }
                self.contents_state(request,page,
                    json!({"choicesLoading":false,"choicesSearched":!pick,"choicesMore":context.continuation.is_some(),"choicesError":""}),
                );
            }
            Err(_) => self.contents_state(request,page,
                json!({"choicesLoading":false,"choicesSearched":false,"choicesError":"Не удалось загрузить список. Попробуй ещё раз."}),
            ),
        }
        Ok(())
    }
    async fn choose_playlist_item(&self, args: &Value) -> Result<(), String> {
        let (request, account, page, pick, chosen, change) = {
            let mut active = self.contents.lock().unwrap();
            let Some(context) = active.as_mut() else {
                return Ok(());
            };
            if context.busy
                || context.request != self.contents_request.load(Ordering::Acquire)
                || context.account != self.api.session_generation()
                || context.page != self.page.load(Ordering::Acquire)
            {
                return Ok(());
            }
            let chosen = context
                .items
                .get(args["key"].as_str().unwrap_or_default())
                .ok_or("Список уже обновился")?;
            if context.added.contains(&chosen.id) {
                return Ok(());
            }
            let (playlist_id, video_id) = if context.pick {
                (
                    chosen
                        .id
                        .strip_prefix("VL")
                        .unwrap_or(&chosen.id)
                        .to_owned(),
                    context.source.as_ref().ok_or("Не выбран трек")?.id.clone(),
                )
            } else {
                (
                    context
                        .target
                        .as_ref()
                        .ok_or("Не выбран плейлист")?
                        .playlist_id
                        .clone(),
                    chosen.id.clone(),
                )
            };
            context.busy = true;
            (
                context.request,
                context.account,
                context.page,
                context.pick,
                chosen.id.clone(),
                Change::Add {
                    playlist_id,
                    video_id,
                },
            )
        };
        self.contents_state(request, page, json!({"choicesBusy":true,"choicesError":""}));
        let result = self
            .api
            .playlist_change_for_generation(change, account)
            .await;
        if result.is_ok() {
            self.navigation.lock().unwrap().invalidate_tabs();
        }
        let mut active = self.contents.lock().unwrap();
        let Some(context) = active.as_mut().filter(|c| c.request == request) else {
            return Ok(());
        };
        if self.contents_request.load(Ordering::Acquire) != request
            || self.api.session_generation() != account
            || self.page.load(Ordering::Acquire) != page
        {
            return Ok(());
        }
        context.busy = false;
        if result.is_ok() {
            context.modified = true;
            context.added.insert(chosen);
            self.contents_state(request,page,
                json!({"choicesBusy":false,"choicesAdded":context.added,"notice":"Добавлено в плейлист"}),
            );
            if pick {
                publish(
                    json!({"type":"window","choicesGeneration":request.to_string(),"viewGeneration":page.to_string(),"action":"playlist-contents-saved"}),
                );
            }
        } else {
            self.contents_state(request,page,
                json!({"choicesBusy":false,"choicesError":"YouTube не подтвердил добавление. Проверь, что плейлист принадлежит тебе."}),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: &str, source: Option<&str>) -> Item {
        serde_json::from_value(json!({"id":id,"kind":kind,"source":source,"title":"Synthetic","subtitle":"","image":"","endpoint":{},"play":null,"duration":"","selected":false})).unwrap()
    }

    #[test]
    fn search_choices_exclude_duplicate_invalid_and_local_tracks() {
        let mut seen = HashSet::new();
        assert!(!eligible_choice(
            &item("testtrack00", "song", Some("local")),
            false,
            &mut seen
        ));
        assert!(eligible_choice(
            &item("testtrack00", "song", None),
            false,
            &mut seen
        ));
        assert!(!eligible_choice(
            &item("testtrack00", "song", None),
            false,
            &mut seen
        ));
        assert!(!eligible_choice(
            &item("invalid", "song", None),
            false,
            &mut seen
        ));
        assert!(!eligible_choice(
            &item("testtrack01", "artist", None),
            false,
            &mut seen
        ));
        assert!(eligible_choice(
            &item("testtrack01", "song", None),
            false,
            &mut seen
        ));
        assert!(eligible_choice(
            &item("VLPLfixture", "playlist", None),
            true,
            &mut seen
        ));
        assert!(!eligible_choice(
            &item("VLRDfixture", "playlist", None),
            true,
            &mut seen
        ));
    }
}
