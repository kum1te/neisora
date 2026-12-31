use super::*;
impl Backend {
    pub(super) fn current_presentation(&self, item: &Item) -> Value {
        let mut shown = present(item, "current");
        if let Some(value) = self.likes.lock().unwrap().get(&format!(
            "{}:{}",
            self.api.session_generation(),
            item.id
        )) {
            shown["liked"] = json!(value);
        }
        shown
    }
    fn cache_like(&self, account: u64, id: &str, value: bool) {
        let mut likes = self.likes.lock().unwrap();
        if likes.len() >= 1000 {
            if let Some(key) = likes.keys().next().cloned() {
                likes.remove(&key);
            }
        }
        likes.insert(format!("{account}:{id}"), value);
    }
    pub(super) fn load_like(self: &Arc<Self>, item: &Item) {
        if item.source.as_deref() == Some("local") || item.liked.is_some() {
            return;
        }
        let account = self.api.session_generation();
        if self
            .likes
            .lock()
            .unwrap()
            .contains_key(&format!("{account}:{}", item.id))
        {
            return;
        }
        let revision = self.like_revision.load(Ordering::Acquire);
        let generation = self.owner.playback_generation();
        let item = item.clone();
        let backend = self.clone();
        self.runtime.spawn(async move {
            if !backend.api.authenticated().await {
                return;
            }
            if let Ok(Some(value)) = backend.api.track_like(item.id.clone()).await {
                if backend.api.session_generation() != account
                    || backend.like_revision.load(Ordering::Acquire) != revision
                {
                    return;
                }
                backend.cache_like(account, &item.id, value);
                let snapshot = backend.owner.shared_snapshot();
                if snapshot.playback_generation == generation
                    && snapshot
                        .queue
                        .as_ref()
                        .and_then(|q| q.items.get(snapshot.index))
                        .is_some_and(|i| i.id == item.id)
                {
                    backend.play_state(
                        generation,
                        json!({"current":backend.current_presentation(&item)}),
                    );
                }
            }
        });
    }
    fn share_entry(&self, args: &Value) -> Result<(String, String), String> {
        let key = args["key"].as_str().ok_or("Выбери запись")?;
        let item = if key == "current" {
            let snapshot = self.owner.shared_snapshot();
            if args["generation"].as_str()
                != Some(snapshot.playback_generation.to_string().as_str())
            {
                return Err("Трек уже изменился".into());
            }
            snapshot
                .queue
                .and_then(|q| q.items.get(snapshot.index).cloned())
                .ok_or("Выбери трек")?
        } else {
            self.item_for_key(key).ok_or("Список уже обновился")?
        };
        if item.source.as_deref() == Some("local") {
            return Err("У локального файла нет ссылки YouTube Music".into());
        }
        let kind = match item.kind.as_str() {
            "song" => "song",
            "playlist" => "playlist",
            "album" => "album",
            _ => return Err("Для этого объекта нет ссылки".into()),
        };
        let target = serde_json::from_value(
            json!({"kind":kind,"id":if kind=="playlist" {item.id.strip_prefix("VL").unwrap_or(&item.id)} else {&item.id}}),
        )
        .map_err(|_| "Нет ссылки для записи")?;
        Ok((neisora_core::sharing::url(target)?, item.title))
    }
    pub(super) async fn actions_command(&self, action: &str, args: &Value) -> Result<(), String> {
        match action {
            "like" => {
                let snapshot = self.owner.shared_snapshot();
                let account = self.api.session_generation();
                if args["generation"].as_str()
                    != Some(snapshot.playback_generation.to_string().as_str())
                {
                    return Ok(());
                }
                let item = snapshot
                    .queue
                    .as_ref()
                    .and_then(|q| q.items.get(snapshot.index))
                    .filter(|i| Some(i.id.as_str()) == args["id"].as_str())
                    .ok_or("Трек уже изменился")?;
                let revision = self.like_revision.fetch_add(1, Ordering::AcqRel) + 1;
                self.play_state(snapshot.playback_generation, json!({"likeBusy":true}));
                let _guard = self.account_gate.lock().await;
                if self.api.session_generation() != account
                    || self.owner.playback_generation() != snapshot.playback_generation
                {
                    return Ok(());
                }
                let liked = args["liked"].as_bool().ok_or("Не выбрана отметка")?;
                let result = self.api.like(item.id.clone(), liked).await;
                if result.is_ok() {
                    self.navigation.lock().unwrap().invalidate_tabs();
                }
                if self.api.session_generation() == account {
                    if result.is_ok() {
                        self.cache_like(account, &item.id, liked);
                    }
                    if self.owner.playback_generation() == snapshot.playback_generation
                        && self.like_revision.load(Ordering::Acquire) == revision
                    {
                        self.play_state(snapshot.playback_generation,
                            json!({"likeBusy":false,"authenticated":self.api.authenticated().await}),
                        );
                        if result.is_ok() {
                            self.play_state(snapshot.playback_generation,
                                json!({"current":self.current_presentation(item),"notice":if liked{"Добавлено в понравившиеся"}else{"Отметка удалена"}}),
                            );
                        } else {
                            self.play_state(snapshot.playback_generation,
                                json!({"notice":"YouTube не подтвердил отметку. Проверь подключение аккаунта."}),
                            );
                        }
                    }
                }
            }
            "share" => {
                let (url, title) = self.share_entry(args)?;
                *self.share_target.lock().unwrap() = Some(url.clone());
                publish(
                    json!({"type":"state","accountGeneration":args["_account"],"state":{"shareUrl":url,"shareTitle":title,"shareCopied":false,"shareBusy":false,"shareError":""}}),
                );
                publish(
                    json!({"type":"window","accountGeneration":args["_account"],"action":"share"}),
                );
            }
            "copy-share" => {
                publish(
                    json!({"type":"clipboard","accountGeneration":args["_account"],"stateField":"shareCopied","text":self.share_target.lock().unwrap().clone().ok_or("Сначала открой окно ссылки")?}),
                );
            }
            "open-share" => {
                let url = url::Url::parse(
                    &self
                        .share_target
                        .lock()
                        .unwrap()
                        .clone()
                        .ok_or("Сначала открой окно ссылки")?,
                )
                .map_err(|_| "Нет ссылки для трека")?;
                #[cfg(not(target_os = "linux"))]
                publish(
                    json!({"type":"open-share","accountGeneration":args["_account"],"url":url.as_str()}),
                );
                #[cfg(target_os = "linux")]
                {
                    publish(
                        json!({"type":"state","accountGeneration":args["_account"],"state":{"shareBusy":true,"shareError":""}}),
                    );
                    let result = ashpd::desktop::open_uri::OpenFileRequest::default()
                        .send_uri(&url)
                        .await
                        .and_then(|request| request.response())
                        .map_err(|_| ());
                    if self.api.session_generation().to_string()
                        == args["_account"].as_str().unwrap_or_default()
                        && self.share_target.lock().unwrap().as_deref() == Some(url.as_str())
                    {
                        publish(
                            json!({"type":"state","accountGeneration":args["_account"],"state":{"shareBusy":false,"shareError":if result.is_err(){"Не удалось открыть ссылку. Попробуй ещё раз."}else{""}}}),
                        );
                        if result.is_ok() {
                            publish(
                                json!({"type":"window","accountGeneration":args["_account"],"action":"share-opened","url":url.as_str()}),
                            );
                        }
                    }
                }
            }
            "diagnostics" | "export-diagnostics" | "copy-diagnostics" | "export-logs"
            | "clear-diagnostics" => {
                if action == "clear-diagnostics" {
                    self.player.diagnostics.clear();
                    self.multi.trace.clear();
                    self.logs.clear();
                }
                let player = self.player.snapshot().await;
                let events = self.player.diagnostics.snapshot();
                let view = self.owner.shared_snapshot();
                let report = serde_json::to_string_pretty(&json!({
                    "schema":3,"runtimeLog":{"saved":self.logs.saved(),"previousRun":self.logs.previous()},
                    "version":env!("CARGO_PKG_VERSION"),
                    "platform":std::env::consts::OS, "architecture":std::env::consts::ARCH,
                    "shell":"qt-quick", "audioEngine":"embedded-libmpv", "extractor":"native-rust",
                    "listening":self.player.listening.status(),
                    "multiListening":self.multi.diagnostics(),
                    "authenticated":self.api.authenticated().await,
                    "queue":{
                        "count":view.queue.as_ref().map_or(0,|q|q.items.len()),
                        "index":view.index, "radio":view.queue.as_ref().is_some_and(|q|q.dynamic),
                        "generation":view.playback_generation
                    },
                    "player":{"active":player.active,"paused":player.paused,"buffering":player.buffering},
                    "events":events
                })).map_err(|_|"Не удалось подготовить отчёт")?;
                self.logs.flush(events.clone(), self.multi.trace.snapshot());
                if action == "export-logs" {
                    let saved = dirs::download_dir().is_some_and(|dir| {
                        self.logs
                            .export(events.clone(), self.multi.trace.snapshot())
                            .ok()
                            .is_some_and(|bytes| {
                                let stamp = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_nanos();
                                neisora_core::api::private_write(
                                    &dir.join(format!("neisora-logs-{stamp}.jsonl")),
                                    &bytes,
                                )
                                .is_ok()
                            })
                    });
                    state(
                        json!({"notice":if saved {"Полный журнал сохранён в Загрузки"}else{"Не удалось сохранить файл. Скопируй отчёт."}}),
                    );
                }
                if action == "export-diagnostics" {
                    if args["_account"] != self.api.session_generation().to_string() {
                        return Ok(());
                    }
                    let saved = dirs::download_dir()
                        .is_some_and(|dir| export_report(&dir, &report).is_ok());
                    state(
                        json!({"notice":if saved{"Отчёт сохранён в Загрузки"}else{"Не удалось сохранить файл. Скопируй отчёт."}}),
                    );
                }
                state(
                    json!({"diagnostics":report,"diagnosticsCopied":false,"diagnosticEvents":events}),
                );
                if action == "copy-diagnostics" {
                    publish(
                        json!({"type":"clipboard","accountGeneration":args["_account"],"stateField":"diagnosticsCopied","text":report}),
                    );
                }
            }
            "dismiss-notice" => state(json!({"notice":"","playerStatus":""})),
            _ => return Err("Неизвестное действие".into()),
        }
        Ok(())
    }
}

pub(super) fn service_link(current: &str, youtube: bool) -> Option<String> {
    let path = current
        .strip_prefix("https://music.youtube.com/")
        .or_else(|| current.strip_prefix("https://www.youtube.com/"))?;
    if youtube && !(path.starts_with("watch?v=") || path.starts_with("playlist?list=")) {
        return None;
    }
    let host = if youtube { "www" } else { "music" };
    Some(format!("https://{host}.youtube.com/{path}"))
}

#[test]
fn switch_share_service_keeps_the_video() {
    let music = "https://music.youtube.com/watch?v=VL123456789";
    let regular = service_link(music, true).unwrap();
    assert_eq!(regular, "https://www.youtube.com/watch?v=VL123456789");
    assert_eq!(service_link(&regular, false).as_deref(), Some(music));
    assert!(service_link("https://example.com/watch?v=VL123456789", true).is_none());
}

fn export_report(dir: &std::path::Path, report: &str) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_nanos();
    let path = dir.join(format!("neisora-{stamp}.json"));
    neisora_core::api::private_write(&path, report.as_bytes())
}

#[test]
fn export_writes_only_the_supplied_report() {
    let dir = std::env::temp_dir().join(format!("neisora-report-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    export_report(&dir, "{}").unwrap();
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(file.extension().unwrap(), "json");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
