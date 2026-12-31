use super::*;

fn remote_failure_message(error: &str, fallback: &'static str) -> &'static str {
    match error {
        "native_extractor:session_verification_required" => {
            "YouTube требует подтверждения сессии. Попробуй подключить аккаунт в настройках."
        }
        "native_extractor:login_required" => "Для этой записи YouTube требует входа в аккаунт.",
        "native_extractor:rate_limited" => "YouTube временно ограничил запросы.",
        "native_extractor:offline" => "Трансляция сейчас не идёт.",
        "native_extractor:unplayable"
        | "native_extractor:player_error"
        | "native_extractor:missing_audio_formats" => {
            "YouTube не вернул аудиопоток после повторных запросов."
        }
        "native_extractor:response_mismatch" => {
            "YouTube вернул другую запись. Загрузка остановлена."
        }
        _ => fallback,
    }
}

fn delayed_retry(error: &str, failures: usize) -> bool {
    failures == 3
        && (error.starts_with("media:")
            || matches!(
                error,
                "native_extractor:network_or_http"
                    | "native_extractor:http_403"
                    | "native_extractor:http_400"
                    | "YouTube не отдал рабочий аудиопоток"
                    | "Аудиосервер не ответил вовремя"
            ))
}

fn may_advance(error: &str) -> bool {
    error == "native_extractor:offline" || neisora_player::player::retryable_stream_error(error)
}

impl Backend {
    fn retry_progress(&self, generation: u64, intent: u64, attempt: usize) {
        if self.playback.load(Ordering::Acquire) == intent
            && self.owner.playback_generation() == generation
        {
            let message = if attempt == 2 {
                "Повторная загрузка трека · 2 из 3"
            } else {
                "Повторная загрузка трека · 3 из 3"
            };
            self.play_state(
                generation,
                json!({"playerStatus":message,"resolving":true,"notice":""}),
            );
        }
    }

    fn failure_action(
        &self,
        generation: u64,
        intent: u64,
        account: u64,
        error: &str,
        failures: usize,
    ) -> QueueAction {
        if self.multi.is_guest()
            || self.playback.load(Ordering::Acquire) != intent
            || self.api.session_generation() != account
            || !may_advance(error)
            || failures >= 3
        {
            return QueueAction::Finished;
        }
        let action =
            self.owner
                .advance_if_current(generation, AdvanceReason::Unavailable, RepeatMode::Off);
        if !matches!(action, QueueAction::Finished) {
            let reason = match error {
                "native_extractor:offline" => "Трансляция не идёт. Пробуем следующий трек.",
                "native_extractor:unplayable"
                | "native_extractor:player_error"
                | "native_extractor:missing_audio_formats" => {
                    "YouTube не вернул аудиопоток. Пробуем следующий трек."
                }
                _ => "Не удалось открыть поток. Пробуем следующий трек.",
            };
            state(json!({"notice":reason}));
        }
        action
    }

    pub(super) async fn recover_stream(
        self: Arc<Self>,
        error: neisora_player::player_events::StreamFailure,
    ) {
        let intent = self.playback.load(Ordering::Acquire);
        // A short-lived mpv entry can fail while execute_at is still binding it.
        // Wait for that transition without holding the gate during network recovery.
        drop(self.transitions.lock().await);
        let snapshot = self.owner.shared_snapshot();
        let generation = snapshot.playback_generation;
        let player_generation = error.generation;
        let account = self.api.session_generation();
        let current = || {
            let view = self.owner.shared_snapshot();
            self.playback.load(Ordering::Acquire) == intent
                && self.api.session_generation() == account
                && view.playback_generation == generation
                && view.player_generation == Some(player_generation)
                && self.player.generation() == player_generation
        };
        if !current() {
            return;
        }
        self.play_state(
            generation,
            json!({"resolving":true,"buffering":true,"notice":"","playerStatus":"Восстанавливаем воспроизведение…"}),
        );
        let result = self
            .player
            .recover_with_progress(error.id, player_generation, error.position, |attempt| {
                self.retry_progress(generation, intent, attempt)
            })
            .await;
        if !current() {
            return;
        }
        match result {
            Ok(()) => self.play_state(
                generation,
                json!({"resolving":false,"buffering":false,"playerStatus":""}),
            ),
            Err(error) => {
                self.play_state(
                generation,
                json!({"resolving":false,"buffering":false,"active":false,"notice":"","playerStatus":remote_failure_message(&error,"Не удалось восстановить поток. Попробуй запустить трек ещё раз.")}),
            );
                let action = self.failure_action(generation, intent, account, &error, 1);
                if let Err(e) = self.execute(action, intent).await {
                    self.player.diagnostics.record(
                        neisora_core::diagnostics::Stage::Recovery,
                        neisora_core::diagnostics::Outcome::Failed,
                        Some(&e),
                    );
                }
            }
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
        let queue = self.next_with_retry(endpoint, intent, account).await?;
        Ok(valid().then_some(queue))
    }

    async fn next_with_retry(
        &self,
        endpoint: Value,
        intent: u64,
        account: u64,
    ) -> Result<Queue, String> {
        let valid = || {
            self.playback.load(Ordering::Acquire) == intent
                && self.api.session_generation() == account
        };
        match self.api.next(endpoint.clone()).await {
            Ok(queue) => Ok(queue),
            Err(error) => {
                use neisora_core::diagnostics::{Outcome, Stage};
                self.player
                    .diagnostics
                    .record(Stage::Queue, Outcome::Failed, Some(&error));
                if !valid()
                    || error.contains("429")
                    || error.contains("401")
                    || error.contains("403")
                {
                    return Err(error);
                }
                tokio::time::sleep(std::time::Duration::from_millis(450)).await;
                if !valid() {
                    return Err(error);
                }
                self.player
                    .diagnostics
                    .failure(Stage::Queue, self.api.next(endpoint).await)
            }
        }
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
        mut position: f64,
    ) -> Result<(), String> {
        // EOF and a new explicit selection can overlap while sharing the latest
        // UI intent. The newer owner request must also release an older load.
        if matches!(&action, QueueAction::Play(request) if self.owner.playback_generation() == request.generation)
            && self.playback.load(Ordering::Acquire) == intent
        {
            self.playback_changed.notify_waiters();
        }
        let _transition = self.transitions.lock().await;
        let account = self.api.session_generation();
        let mut failures = 0;
        let mut pages = 0;
        for _ in 0..512 {
            if self.api.session_generation() != account {
                return Ok(());
            }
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
                    let mut request = request;
                    if let Some(signal) = request.radio_skip.take() {
                        let this = self.clone();
                        self.runtime.spawn(async move {
                            let _guard = this.radio.lock().await; let current = this.owner.shared_snapshot();
                            if this.api.session_generation()!=account || current.radio_generation != radio_generation || !current.queue.as_ref().is_some_and(|q|q.dynamic) { return; }
                            let context = current.queue.map(|q|q.context.clone()).unwrap_or(signal.context);
                            let signals = json!({"videoInteraction":[{"videoId":signal.video_id,"queueIndex":signal.queue_position,"playbackSkip":{}}]});
                            if let Ok(Some(updated)) = this.api.refresh_queue(context,signal.endpoint,signals).await {
                                if this.owner.apply_radio_reply(radio_generation,playback_generation,&updated) {this.queue();}
                            }
                        });
                    }
                    if self.blocked(&request.item) {
                        if self.player.snapshot().await.active {
                            self.player.control("stop".into(), None).await?;
                        }
                        if self.playback.load(Ordering::Acquire) != intent {
                            return Ok(());
                        }
                        position = 0.;
                        action = self.owner.advance_if_current(
                            request.generation,
                            AdvanceReason::Unavailable,
                            RepeatMode::Off,
                        );
                        if matches!(action, QueueAction::Finished) {
                            self.queue();
                            self.now(&request.item, request.generation);
                            self.play_state(request.generation,json!({"active":false,"paused":true,"buffering":false,"resolving":false,"playerStatus":"Трек в банлисте"}));
                        }
                        continue;
                    }
                    self.queue();
                    self.now(&request.item, request.generation);
                    let changed = self.playback_changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    if self.playback.load(Ordering::Acquire) != intent {
                        return Ok(());
                    }
                    let local = request.item.source.as_deref() == Some("local");
                    let id = request.item.id.clone();
                    let automatic = request.automatic;
                    let requested_generation = request.generation;
                    let play = async move {
                        #[cfg(any(debug_assertions, feature = "ui-fixtures"))]
                        if let Some(path) = &self.multi_fixture {
                            if id.starts_with("aaaaaaaaaa") {
                                return self
                                    .player
                                    .play_local(
                                        format!(
                                            "local:{:040}",
                                            id.as_bytes().last().copied().unwrap_or(0)
                                        ),
                                        path.clone(),
                                        position,
                                        automatic,
                                    )
                                    .await;
                            }
                        }
                        if local {
                            let path = self.local_music.resolve(&id)?;
                            self.player.play_local(id, path, position, automatic).await
                        } else {
                            self.player
                                .play_with_progress(id, position, automatic, |attempt| {
                                    self.retry_progress(requested_generation, intent, attempt)
                                })
                                .await
                        }
                    };
                    tokio::pin!(play);
                    let result = tokio::select! {
                        biased;
                        _=&mut changed=>{
                            // A not-yet-polled play is safe to drop. Once native
                            // initialization began, invalidate resolution and
                            // await cleanup instead of abandoning the engine.
                            if self.player.interrupt_pending() {let _=play.await;}
                            return Ok(());
                        }
                        result=&mut play=>result,
                    };
                    if let Err(error) = result {
                        if self.playback.load(Ordering::Acquire) != intent
                            || self.api.session_generation() != account
                            || self.owner.playback_generation() != requested_generation
                        {
                            return Ok(());
                        }
                        failures += 1;
                        if !local && delayed_retry(&error, failures) {
                            self.play_state(requested_generation, json!({"active":false,"buffering":false,"resolving":true,"notice":"","playerStatus":"Сбой загрузки. Повторим этот трек через 8 секунд."}));
                            tokio::select! {
                                _ = &mut changed => return Ok(()),
                                _ = self.api.session_changed(account) => return Ok(()),
                                _ = tokio::time::sleep(std::time::Duration::from_secs(8)) => {}
                            }
                            action = QueueAction::Play(request);
                            continue;
                        }
                        let message = if local {
                            let _ = self.player.control("stop".into(), None).await;
                            "Файл недоступен. Проверь, что папка с музыкой подключена."
                        } else if failures >= 3 && may_advance(&error) {
                            "Три трека подряд не загрузились. Проверь подключение и нажми воспроизведение."
                        } else {
                            remote_failure_message(&error,"Не удалось загрузить трек. Проверь подключение и попробуй ещё раз.")
                        };
                        self.play_state(requested_generation,json!({"buffering":false,"resolving":false,"active":false,"playerStatus":message,"notice":""}));
                        if !local {
                            action = self.failure_action(
                                requested_generation,
                                intent,
                                account,
                                &error,
                                failures,
                            );
                            if !matches!(action, QueueAction::Finished) {
                                position = 0.;
                                continue;
                            }
                        }
                        return Err(format!("qt_player:{error}"));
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
                    pages += 1;
                    if pages > 3 {
                        return Err("Нет доступных треков в продолжении очереди".into());
                    }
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
                            page = self.next_with_retry(token.endpoint.clone(),intent,account) => match page{
                                Ok(page)=>page,
                                Err(e)=>{
                                    self.play_state(token.playback_generation,json!({"notice":"Не удалось догрузить очередь. Нажми «Далее», чтобы повторить.","buffering":false,"resolving":false}));
                                    return Err(format!("qt_player:{e}"))
                                }
                            },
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

#[test]
fn retry_and_skip_decisions_distinguish_track_and_session_failures() {
    for code in [
        "native_extractor:network_or_http",
        "media:403",
        "media:timeout",
    ] {
        assert!(delayed_retry(code, 3));
        assert!(!delayed_retry(code, 4));
    }
    assert!(!delayed_retry("native_extractor:rate_limited", 3));
    for reason in [
        "unplayable",
        "player_error",
        "missing_audio_formats",
        "network_or_http",
    ] {
        let error = format!("native_extractor:{reason}");
        assert!(may_advance(&error));
        assert!(neisora_player::player::retryable_stream_error(&error));
    }
    for reason in [
        "login_required",
        "session_verification_required",
        "rate_limited",
        "session_changed",
        "response_mismatch",
    ] {
        assert!(!may_advance(&format!("native_extractor:{reason}")));
    }
    assert!(may_advance("native_extractor:offline"));
    assert!(!neisora_player::player::retryable_stream_error(
        "native_extractor:offline"
    ));
}
