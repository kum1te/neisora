//! Account changes are serialized with playback invalidation. An ephemeral
//! helper is permitted only for an explicitly requested Google sign-in.
use super::*;
// Only known local errors may enter presentation. Never display arbitrary
// provider responses, SQL errors, profile paths or cookie material.
fn login_error_message(error: &str) -> &str {
    if error == "Хранилище cookies Firefox занято" {
        return "Хранилище Firefox занято. Полностью закрой Firefox и повтори подключение.";
    }
    match error {
        "Не удалось открыть вход Google. Установи компонент neisora-login."
        | "Не найден каталог приложения"
        | "Не удалось запустить вход Google"
        | "Не удалось создать канал входа"
        | "Вход отменён или не завершён"
        | "Ответ окна входа слишком большой"
        | "Не удалось получить сессию"
        | "Некорректный ответ окна входа"
        | "Несовместимая версия окна входа"
        | "В ответе нет сессии YouTube"
        | "Время ожидания входа Google истекло"
        | "Не найден профиль Firefox. Войди в YouTube Music в Firefox и повтори импорт."
        | "В профилях Firefox нет действующего входа YouTube Music. Сначала войди в music.youtube.com в Firefox."
        | "В Firefox несколько профилей с входом YouTube. Используй отдельное окно Google, чтобы выбрать аккаунт."
        | "Не удалось открыть хранилище cookies Firefox"
        | "Не удалось проверить формат данных Firefox. Попробуй вход через Google."
        | "Не удалось прочитать cookies Firefox"
        | "В сессии нет входа в YouTube. Сначала войди в music.youtube.com в выбранном браузере." => error,
        _ => "Не удалось подключить YouTube. Проверь вход в выбранном браузере или попробуй отдельное окно Google.",
    }
}
struct Reset<'a>(&'a AtomicBool);
impl<'a> Reset<'a> {
    fn new(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Release);
        Self(flag)
    }
}
impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
impl Backend {
    async fn invalidate_account(self: &Arc<Self>) -> Result<(), String> {
        self.clone().leave_multi().await;
        self.history_check.fetch_add(1, Ordering::AcqRel);
        *self.history_head.lock().unwrap() = None;
        self.player.diagnostics.clear();
        state(json!({"diagnostics":"","diagnosticEvents":[],"diagnosticsCopied":false}));
        self.page.fetch_add(1, Ordering::AcqRel);
        self.playback.fetch_add(1, Ordering::AcqRel);
        self.playback_changed.notify_waiters();
        self.local_active.store(false, Ordering::Release);
        self.catalog.lock().unwrap().clear();
        self.ban_request.fetch_add(1, Ordering::AcqRel);
        *self.ban_search.lock().unwrap() = bans::Search::default();
        self.feed_state.lock().unwrap().take();
        *self.navigation.lock().unwrap() = Default::default();
        self.owner.clear();
        self.discord.clear();
        self.stats.control("reset", 7);
        self.queue_undo.lock().unwrap().take();
        *self.prefetch.lock().unwrap() = Default::default();
        self.restored.lock().unwrap().take();
        let _ = self.player.control("stop".into(), None).await;
        self.player.clear().await;
        self.visualizer_revision.fetch_add(1, Ordering::AcqRel);
        {
            let _guard = self.visualizer_gate.lock().await;
            let _ = self.player.set_visualizer(false).await;
        }
        self.share_target.lock().unwrap().take();
        self.like_revision.fetch_add(1, Ordering::AcqRel);
        self.likes.lock().unwrap().clear();
        self.contents_request.fetch_add(1, Ordering::AcqRel);
        self.contents_context.store(0, Ordering::Release);
        self.contents.lock().unwrap().take();
        publish(json!({"type":"choices","items":[],"append":false}));
        // Reset fields and account/playback generations in the same event, so a
        // previously queued response cannot leave part of the old view behind.
        self.queue_empty();
        publish(json!({"type":"window","action":"close-private"}));
        let _guard = self.checkpoint_gate.lock().await;
        self.session.save(None).await
    }
    fn queue_empty(&self) {
        let _delivery = self.queue_delivery.lock().unwrap();
        #[cfg(target_os = "linux")]
        let snapshot = self.media_queue();
        #[cfg(not(target_os = "linux"))]
        let snapshot = self.owner.shared_snapshot();
        let mut empty = queue::presentation(&snapshot, false);
        for patch in [
            json!({
                "accountGeneration":self.api.session_generation().to_string(),
                "lyrics":null,"lyricsLoading":false,"lyricsStatus":"","lyricsOffset":0,
                "lyricVersions":[],"lyricVersionsLoading":false,"lyricVersionsStatus":"",
                "lyricVersionsError":"","lyricPreview":null,"lyricPreviewing":null,
                "lyricChoiceBusy":false,"lyricSelected":null,"likeBusy":false,
                "choicesContext":"0","choicesMode":"","choicesTitle":"","choicesLoading":false,
                "choicesBusy":false,"choicesError":"","choicesAdded":[],"choicesMore":false,
                "choicesSearched":false,"playlistBusy":false,"collectionBusy":false,"playlistError":"",
                "banResults":[],"banSearchLoading":false,"banSearchDone":false,"banSearchError":"",
                "collection":null,"hasMore":false,"moreLoading":false,"feedError":false,
                "shareUrl":"","shareTitle":"","shareCopied":false,"shareBusy":false,"shareError":"",
                "resolving":false,"playerStatus":""
            }),
            json!({
                "playbackGeneration":snapshot.playback_generation.to_string(),
                "pageGeneration":self.page.load(Ordering::Acquire).to_string(),
                "historyChecking":false,"historyCheck":"","current":{},"queueLoading":false,"pendingKey":"",
                "active":false,"paused":true,"buffering":false,"position":0,"duration":0,"sections":[],
                "page":if self.settings_active.load(Ordering::Acquire){"settings"}else{"home"},
                "title":if self.settings_active.load(Ordering::Acquire){"Настройки"}else{"Для тебя"},
                "loading":false,"notice":""
            }),
        ] {
            for (key, value) in patch.as_object().unwrap() {
                empty[key] = value.clone();
            }
        }
        publish(
            json!({"type":"queue","accountGeneration":self.api.session_generation().to_string(),"playIntent":self.playback.load(Ordering::Acquire).to_string(),"playbackGeneration":snapshot.playback_generation.to_string(),"viewGeneration":self.page.load(Ordering::Acquire).to_string(),"items":[],"state":empty}),
        );
    }
    pub(super) async fn account_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
    ) -> Result<(), String> {
        if action == "cancel-login" {
            self.login_cancel.send_replace(true);
            return Ok(());
        }
        if action == "logout" {
            self.login_cancel.send_replace(true);
            let _guard = self.account_gate.lock().await;
            let _reset = Reset::new(&self.account_reset);
            self.api.logout().await?;
            self.invalidate_account().await?;
            state(
                json!({"authenticated":false,"accountBusy":false,"accountStatus":"Ты вышел из аккаунта","status":"Подключи YouTube в настройках или найди музыку через поиск."}),
            );
            return Ok(());
        }
        let Ok(_guard) = self.account_gate.try_lock() else {
            return Ok(());
        };
        self.login_cancel.send_replace(false);
        let cancelled = self.login_cancel.subscribe();
        let generation = self.api.session_generation();
        let browser = args["browser"]
            .as_str()
            .ok_or("Не выбран способ входа")?
            .to_owned();
        state(
            json!({"accountBusy":true,"accountStatus":if browser=="native-login"{"Заверши вход в отдельном окне Google"}else{"Импортируем сессию выбранного браузера…"}}),
        );
        let result = async {
            let raw = if browser == "native-login" {
                neisora_core::native_login::localized_session(cancelled.clone(), self.api.english())
                    .await?
            } else {
                #[cfg(not(target_os = "linux"))]
                return Err("Импорт браузера доступен только в Linux".to_owned());
                #[cfg(target_os = "linux")]
                {
                    let home = dirs::home_dir().ok_or("Не найден домашний каталог")?;
                    if browser == "firefox" {
                        tokio::task::spawn_blocking(move || {
                            neisora_core::auth::read_firefox_youtube_cookies(&home)
                        })
                        .await
                        .map_err(|_| "Не удалось прочитать Firefox")??
                    } else {
                        neisora_core::auth::read_chromium_youtube_cookies(&home, &browser).await?
                    }
                }
            };
            if *cancelled.borrow() {
                return Err("Вход отменён".into());
            }
            let _reset = Reset::new(&self.account_reset);
            self.api.save_cookies_if_current(&raw, generation).await?;
            self.invalidate_account().await?;
            Ok::<_, String>(())
        }
        .await;
        // Provider cookie values and browser paths never enter presentation/logs.
        self.player.diagnostics.record(
            neisora_core::diagnostics::Stage::Login,
            if result.is_ok() {
                neisora_core::diagnostics::Outcome::Ready
            } else {
                neisora_core::diagnostics::Outcome::Failed
            },
            result.as_ref().err().map(String::as_str),
        );
        let message = if result.is_ok() {
            "YouTube Music подключён"
        } else if *cancelled.borrow() {
            "Вход отменён"
        } else {
            login_error_message(result.as_ref().unwrap_err())
        };
        state(
            json!({"accountBusy":false,"accountStatus":message,"authenticated":self.api.authenticated().await}),
        );
        if result.is_ok() && !self.settings_active.load(Ordering::Acquire) {
            let request = self.page.fetch_add(1, Ordering::AcqRel) + 1;
            self.clone().feed("home", json!({}), request).await?;
        }
        Ok(())
    }
}

#[test]
fn busy_firefox_suggests_quitting_browser() {
    let message = login_error_message("Хранилище cookies Firefox занято");
    assert!(message.contains("Полностью закрой Firefox"));
    assert!(message.contains("повтори подключение"));
}
