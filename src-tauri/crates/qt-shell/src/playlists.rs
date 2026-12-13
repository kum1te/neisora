use super::*;
use neisora_core::playlists::Change;
impl Backend {
    pub(super) async fn playlist_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
    ) -> Result<(), String> {
        if action == "save-collection" {
            return self.save_collection(args).await;
        }
        // Reject concurrent submits rather than enqueueing a second provider write.
        let Ok(write_guard) = self.playlist_gate.try_lock() else {
            return Ok(());
        };
        let account = self.api.session_generation();
        let request = self.page.load(Ordering::Acquire);
        if action != "playlist-create"
            && args["generation"].as_str() != Some(request.to_string().as_str())
        {
            return Ok(());
        }
        state(json!({"playlistBusy":true,"playlistError":""}));
        let result = async {
            let change = if action == "playlist-item" {
                let active = self.feed_state.lock().unwrap();
                let feed = active
                    .as_ref()
                    .filter(|f| f.request == request && f.account == account)
                    .ok_or("Плейлист уже обновился")?;
                let collection = feed
                    .collection
                    .as_ref()
                    .filter(|c| c.editable)
                    .ok_or("Этот плейлист нельзя изменять")?;
                let key = args["key"].as_str().ok_or("Не выбран трек")?;
                let index = feed
                    .row_keys
                    .iter()
                    .position(|k| k == key)
                    .ok_or("Трек уже обновился")?;
                let catalog = self.catalog.lock().unwrap();
                let item = catalog.get(key).ok_or("Трек уже обновился")?;
                let set_video_id = item
                    .set_video_id
                    .clone()
                    .filter(|id| !id.is_empty())
                    .ok_or("YouTube не вернул идентификатор записи")?;
                if args["operation"] == "remove" {
                    Change::Remove {
                        playlist_id: collection.playlist_id.clone(),
                        video_id: item.id.clone(),
                        set_video_id,
                    }
                } else {
                    let before_index = if args["operation"] == "up" {
                        index.checked_sub(1).ok_or("Трек уже первый")?
                    } else {
                        if index + 1 >= feed.row_keys.len() {
                            return Err("Сначала загрузи следующие треки".into());
                        }
                        index + 2
                    };
                    let before = if let Some(key) = feed.row_keys.get(before_index) {
                        Some(
                            catalog
                                .get(key)
                                .and_then(|i| i.set_video_id.clone())
                                .ok_or("YouTube не вернул идентификатор записи")?,
                        )
                    } else if feed.continuation.is_some() {
                        return Err("Сначала загрузи следующие треки".into());
                    } else {
                        None
                    };
                    Change::Move {
                        playlist_id: collection.playlist_id.clone(),
                        set_video_id,
                        before,
                    }
                }
            } else if action == "playlist-create" {
                let snapshot = self.owner.shared_snapshot();
                let source = args["source"].as_str().unwrap_or_default();
                if !source.is_empty()
                    && source != "choice"
                    && args["generation"].as_str()
                        != Some(snapshot.queue_generation.to_string().as_str())
                {
                    return Err("Очередь уже обновилась. Открой окно заново.".into());
                }
                if source == "current"
                    && snapshot
                        .queue
                        .as_ref()
                        .and_then(|q| q.items.get(snapshot.index))
                        .map(|i| i.id.as_str())
                        != args["trackId"].as_str()
                {
                    return Err("Трек уже изменился".into());
                }
                let video_id = if source == "choice" {
                    self.contents_track(
                        account,
                        request,
                        args["generation"]
                            .as_str()
                            .and_then(|v| v.parse::<u64>().ok()),
                    )
                } else if source == "current" {
                    snapshot
                        .queue
                        .as_ref()
                        .and_then(|q| q.items.get(snapshot.index))
                        .filter(|i| i.source.as_deref() != Some("local"))
                        .map(|i| i.id.clone())
                } else {
                    None
                };
                let video_ids = if source == "queue" {
                    let ids: Vec<_> = snapshot
                        .queue
                        .as_ref()
                        .map(|q| queue::export_ids(q).map(str::to_owned).collect())
                        .unwrap_or_default();
                    if ids.is_empty() {
                        return Err("В очереди нет треков YouTube Music".into());
                    }
                    Some(ids)
                } else {
                    None
                };
                if (source == "current" || source == "choice") && video_id.is_none() {
                    return Err("Выбери трек YouTube Music".into());
                }
                Change::Create {
                    title: args["title"].as_str().unwrap_or_default().into(),
                    description: args["description"].as_str().unwrap_or_default().into(),
                    privacy: args["privacy"].as_str().unwrap_or("PRIVATE").into(),
                    video_id,
                    video_ids,
                }
            } else {
                serde_json::from_value::<Change>(args["change"].clone())
                    .map_err(|_| "Некорректное изменение плейлиста")?
            };
            self.api
                .playlist_change_for_generation(change, account)
                .await
        }
        .await;
        if result.is_ok() {
            self.navigation.lock().unwrap().invalidate_tabs();
        }
        if self.api.session_generation() != account || self.page.load(Ordering::Acquire) != request
        {
            return Ok(());
        }
        // The API operation may finish after another picker replaced its source.
        // Release this command's busy flag, but keep the new dialog and its page.
        if action == "playlist-create" && args["source"] == "choice" && !self.contents_matches(args)
        {
            state(json!({"playlistBusy":false,"playlistError":""}));
            return Ok(());
        }
        match result {
            Ok(id) => {
                state(
                    json!({"playlistBusy":false,"playlistError":"","notice":"Изменения сохранены"}),
                );
                publish(json!({"type":"window","action":"playlist-saved"}));
                // Refresh the existing page. A late mutation never navigates a
                // newer selection, even when the provider returns a new ID.
                let deleted = action == "playlist-change" && args["change"]["action"] == "delete";
                let next = self.page.fetch_add(1, Ordering::AcqRel) + 1;
                drop(write_guard);
                if deleted {
                    self.clone()
                        .feed("library", json!({"category":"playlists"}), next)
                        .await?;
                } else if let Some(id) = id.filter(|id| {
                    id.starts_with("PL")
                        && id.len() <= 256
                        && id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                }) {
                    let item:Item=serde_json::from_value(json!({"id":format!("VL{id}"),"title":args["title"].as_str().unwrap_or("Новый плейлист"),"subtitle":"","image":"","kind":"playlist","endpoint":{"browseEndpoint":{"browseId":format!("VL{id}")}},"play":null,"duration":"","selected":false})).map_err(|_|"Не удалось открыть новый плейлист")?;
                    self.clone()
                        .feed("browse", json!({"entry":item}), next)
                        .await?;
                } else {
                    self.clone().feed("refresh", json!({}), next).await?;
                }
            }
            Err(_) => state(
                json!({"playlistBusy":false,"playlistError":"YouTube не подтвердил изменение. Проверь доступ к плейлисту и подключение."}),
            ),
        }
        Ok(())
    }

    async fn save_collection(self: &Arc<Self>, args: &Value) -> Result<(), String> {
        let Ok(_guard) = self.playlist_gate.try_lock() else {
            return Ok(());
        };
        let account = self.api.session_generation();
        let request = self.page.load(Ordering::Acquire);
        if args["generation"].as_str() != Some(request.to_string().as_str()) {
            return Ok(());
        }
        let collection = self
            .feed_state
            .lock()
            .unwrap()
            .as_ref()
            .filter(|feed| feed.request == request && feed.account == account)
            .and_then(|feed| feed.collection.clone())
            .ok_or("Подборка уже обновилась")?;
        let saved = args["saved"].as_bool().ok_or("Не выбрана отметка")?;
        self.view_state(request, json!({"collectionBusy":true}));
        let result = self
            .api
            .save_collection_for_generation(collection.browse_id.clone(), saved, account)
            .await;
        if result.is_ok() {
            self.navigation.lock().unwrap().invalidate_tabs();
        }
        if self.api.session_generation() != account || self.page.load(Ordering::Acquire) != request
        {
            return Ok(());
        }
        match result {
            Ok(()) => {
                let updated = self.feed_state.lock().unwrap().as_mut()
                    .and_then(|feed| feed.save_collection(request, account, &collection.browse_id, saved));
                if let Some(collection) = updated {
                    // This is a bookmark change, not a page or playlist-dialog
                    // completion. Keep loaded rows, continuation and scroll.
                    self.view_state(request, json!({"collection":collection,"collectionBusy":false,"notice":if saved {"Сохранено в медиатеку YouTube Music"} else {"Убрано из медиатеки"}}));
                }
            }
            Err(_) => self.view_state(request, json!({"collectionBusy":false,"notice":"YouTube не подтвердил изменение медиатеки. Проверь подключение и попробуй ещё раз."})),
        }
        Ok(())
    }
}
