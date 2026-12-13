use super::*;

fn remote_failure_message(error: &str, fallback: &'static str) -> &'static str {
    if error.contains("session_verification_required") {
        "YouTube требует подтверждения сессии. Попробуй подключить аккаунт в настройках."
    } else if error.contains("login_required") {
        "Для этой записи YouTube требует входа в аккаунт."
    } else if error.contains("playability_rejected") {
        "YouTube ограничил доступ к этому треку. Попробуй другую запись."
    } else {
        fallback
    }
}

impl Backend {
    pub(super) async fn recover_stream(
        self: Arc<Self>,
        error: neisora_player::player_events::StreamFailure,
    ) {
        let snapshot = self.owner.shared_snapshot();
        let generation = snapshot.playback_generation;
        let player_generation = error.generation;
        let account = self.api.session_generation();
        let current = || {
            let view = self.owner.shared_snapshot();
            self.api.session_generation() == account
                && view.playback_generation == generation
                && view.player_generation == Some(player_generation)
                && self.player.generation() == player_generation
        };
        if !current() {
            return;
        }
        self.play_state(
            generation,
            json!({"resolving":true,"buffering":true,"playerStatus":"Восстанавливаем воспроизведение…"}),
        );
        let result = self
            .player
            .recover(error.id, player_generation, error.position)
            .await;
        if !current() {
            return;
        }
        match result {
            Ok(()) => self.play_state(
                generation,
                json!({"resolving":false,"buffering":false,"playerStatus":""}),
            ),
            Err(error) => self.play_state(
                generation,
                json!({"resolving":false,"buffering":false,"active":false,"playerStatus":remote_failure_message(&error,"Не удалось восстановить поток. Попробуй запустить трек ещё раз.")}),
            ),
        }
    }

    pub(super) fn single_queue(&self, mut item: Item, manual: bool) -> Queue {
        if manual {
            item.manual = true;
            item.queue_key = Some(format!(
                "qt-manual-{}",
                self.manual.fetch_add(1, Ordering::AcqRel)
            ));
        }
        Queue {
            title: if manual {
                "Твоя очередь"
            } else {
                "На устройстве"
            }
            .into(),
            items: vec![item],
            selected: 0,
            dynamic: false,
            shuffled: false,
            excluded: vec![],
            update_section: None,
            continuation: None,
            context: json!({"manual":manual}),
        }
    }
    pub(super) async fn queue_for_item(
        &self,
        item: &Item,
        intent: u64,
    ) -> Result<Option<Queue>, String> {
        let account = self.api.session_generation();
        let valid = || {
            self.playback.load(Ordering::Acquire) == intent
                && self.api.session_generation() == account
        };
        let mut endpoint = item.play.clone().unwrap_or_else(|| item.endpoint.clone());
        if neisora_core::model::watch_payload(&endpoint).is_none() {
            let feed = self.api.browse(item.endpoint.clone()).await?;
            if !valid() {
                return Ok(None);
            }
            endpoint = feed
                .sections
                .into_iter()
                .flat_map(|s| s.items)
                .map(|i| i.play.unwrap_or(i.endpoint))
                .find(|e| neisora_core::model::watch_payload(e).is_some())
                .ok_or("YouTube не вернул треки этой подборки")?;
        }
        if !valid() {
            return Ok(None);
        }
        let queue = self.api.next(endpoint).await?;
        Ok(valid().then_some(queue))
    }

    pub(super) async fn execute(
        self: &Arc<Self>,
        action: QueueAction,
        intent: u64,
    ) -> Result<(), String> {
        self.execute_at(action, intent, 0.0).await
    }
    pub(super) async fn execute_at(
        self: &Arc<Self>,
        mut action: QueueAction,
        intent: u64,
        position: f64,
    ) -> Result<(), String> {
        // EOF and a new explicit selection can overlap while sharing the latest
        // UI intent. The newer owner request must also release an older load.
        if matches!(&action, QueueAction::Play(request) if self.owner.playback_generation() == request.generation)
            && self.playback.load(Ordering::Acquire) == intent
        {
            self.playback_changed.notify_waiters();
        }
        let _transition = self.transitions.lock().await;
        for _ in 0..32 {
            if self.playback.load(Ordering::Acquire) != intent {
                return Ok(());
            }
            match action {
                QueueAction::Play(request) => {
                    let view = self.owner.shared_snapshot();
                    let radio_generation = view.radio_generation;
                    let playback_generation = view.playback_generation;
                    drop(view);
                    if playback_generation != request.generation {
                        return Ok(());
                    }
                    self.queue();
                    self.now(&request.item, request.generation);
                    if let Some(signal) = request.radio_skip {
                        let this = self.clone();
                        self.runtime.spawn(async move {
                            let _guard = this.radio.lock().await; let current = this.owner.shared_snapshot();
                            if current.radio_generation != radio_generation || !current.queue.as_ref().is_some_and(|q|q.dynamic) { return; }
                            let context = current.queue.map(|q|q.context.clone()).unwrap_or(signal.context);
                            let signals = json!({"videoInteraction":[{"videoId":signal.video_id,"queueIndex":signal.queue_position,"playbackSkip":{}}]});
                            if let Ok(Some(updated)) = this.api.refresh_queue(context,signal.endpoint,signals).await {
                                if this.owner.apply_radio_reply(radio_generation,playback_generation,&updated) {this.queue();}
                            }
                        });
                    }
                    let changed = self.playback_changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    if self.playback.load(Ordering::Acquire) != intent {
                        return Ok(());
                    }
                    let local = request.item.source.as_deref() == Some("local");
                    let id = request.item.id;
                    let automatic = request.automatic;
                    let requested_generation = request.generation;
                    let play = async {
                        if local {
                            let path = self.local_music.resolve(&id)?;
                            self.player.play_local(id, path, position, automatic).await
                        } else {
                            self.player.play(id, position, automatic).await
                        }
                    };
                    tokio::pin!(play);
                    tokio::select! {
                        biased;
                        _=changed=>{
                            // A not-yet-polled play is safe to drop. Once native
                            // initialization began, invalidate resolution and
                            // await cleanup instead of abandoning the engine.
                            if self.player.interrupt_pending() {let _=play.await;}
                            return Ok(());
                        }
                        result=&mut play=>if let Err(error)=result {
                            if local && self.playback.load(Ordering::Acquire)==intent {let _=self.player.control("stop".into(),None).await;}
                            let message=if local {"Файл недоступен. Проверь, что папка с музыкой подключена."}else {remote_failure_message(&error,"Не удалось загрузить трек. Проверь подключение и попробуй ещё раз.")};
                            self.play_state(requested_generation,json!({"buffering":false,"resolving":false,"active":false,"playerStatus":message}));
                            return Err(format!("qt_player:{error}"));
                        },
                    }
                    if self.playback.load(Ordering::Acquire) == intent
                        && self.owner.playback_generation() == requested_generation
                    {
                        self.owner
                            .bind_player_generation(requested_generation, self.player.generation());
                        self.warm_next(&self.owner.shared_snapshot());
                        self.play_state(
                            requested_generation,
                            json!({"playerStatus":"","resolving":false}),
                        );
                        self.save_checkpoint().await?;
                    }
                    return Ok(());
                }
                QueueAction::LoadContinuation(token) => {
                    // More/shuffle may already have supplied the page while EOF
                    // waited. Serialize the fetch, then retry from the same
                    // playback generation instead of stopping on its stale token.
                    let _pages = self.queue_pages.lock().await;
                    let changed = self.playback_changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    if self.playback.load(Ordering::Acquire) != intent {
                        return Ok(());
                    }
                    let current = self.owner.shared_snapshot();
                    if current.playback_generation != token.playback_generation {
                        return Ok(());
                    }
                    let changed_queue = current.queue_generation != token.queue_generation;
                    drop(current);
                    if changed_queue {
                        action = self.owner.advance_if_current(
                            token.playback_generation,
                            token.reason,
                            token.repeat,
                        );
                        continue;
                    }
                    let page = if token.endpoint["localLibrary"].as_bool() == Some(true) {
                        self.local_continuation(&token.endpoint, 100)?
                    } else {
                        tokio::select! {
                            biased;
                            _ = changed => return Ok(()),
                            page = self.api.next(token.endpoint.clone()) => page?,
                        }
                    };
                    if !self.owner.apply_continuation(token.clone(), page) {
                        action = self.owner.advance_if_current(
                            token.playback_generation,
                            token.reason,
                            token.repeat,
                        );
                        continue;
                    }
                    self.queue();
                    action = self.owner.advance_after_continuation(&token);
                }
                QueueAction::Finished => return Ok(()),
            }
        }
        Err("Не удалось продолжить очередь".into())
    }
}
