use super::*;
impl Backend {
    pub(super) async fn appearance_state(&self) {
        let appearance = self.appearance.state().await;
        let mut themes = neisora_core::appearance::presets();
        themes.extend(appearance.preferences.custom.clone());
        let selected = themes
            .iter()
            .find(|t| t.id == appearance.preferences.selected)
            .cloned()
            .unwrap_or_else(|| themes[0].clone());
        let wallpaper = self.wallpaper_theme.lock().unwrap().clone();
        let theme = if appearance.preferences.follow_wallpaper {
            wallpaper.clone().unwrap_or(selected)
        } else {
            selected
        };
        let mut appearance = appearance;
        appearance.preferences.interface_style = "classic".into();
        appearance.wallpaper = wallpaper;
        state(json!({"appearance":appearance,"themes":themes,"theme":theme}));
    }
    pub(super) async fn refresh_wallpaper(&self) {
        // Share the preference gate: a late decode cannot restore an older theme
        // after the user chose another palette. No desktop helper is launched.
        let _guard = self.settings_gate.lock().await;
        let theme = match neisora_core::wallpaper::current_path() {
            Ok(path) => self.appearance.wallpaper_theme(path).await.ok(),
            Err(_) => None,
        };
        *self.wallpaper_theme.lock().unwrap() = theme;
        self.appearance_state().await;
    }
    async fn update_audio(&self, device: Option<String>) {
        // Opening Settings and repeated clicks share one operation. Device
        // events still update the list, but cannot clear another action's busy
        // state or replace its inline error.
        if self
            .audio_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        state(json!({"audioBusy":true,"audioError":""}));
        let selecting = device.is_some();
        let result = if let Some(device) = device {
            self.player.set_audio_output(device).await
        } else {
            self.player.audio_outputs().await
        };
        match result {
            Ok(_) => state(json!({"audioBusy":false,"audioError":""})),
            Err(_) => state(json!({"audioBusy":false,"audioError":if selecting {
                "Не удалось переключить аудиовыход. Обнови устройства и попробуй ещё раз."
            } else {
                "Не удалось загрузить аудиоустройства. Попробуй обновить список."
            }})),
        }
        self.audio_busy.store(false, Ordering::Release);
    }
    pub(super) async fn settings_state(&self) -> Result<(), String> {
        self.updates.publish();
        self.appearance_state().await;
        self.local_status();
        state(json!({"bans":*self.bans.lock().unwrap()}));
        self.actions_command("diagnostics", &json!({})).await?;
        let player = self.player.snapshot().await;
        #[cfg(target_os = "linux")]
        {
            let view = self.owner.shared_snapshot();
            if view.player_generation == Some(self.player.generation()) {
                self.media_playback(view.playback_generation, &player);
            } else {
                // A paused checkpoint has its own clock; an idle engine must
                // not replace it when Settings enumerates audio devices.
                self.media_volume(player.volume);
            }
        }
        self.eq_profiles.lock().await.publish("");
        state(
            json!({"repeat":(["off","all","one"][self.repeat.load(Ordering::Acquire)]),"lyricsVisible":self.lyrics_visible.load(Ordering::Acquire)}),
        );
        state(
            json!({"version":env!("CARGO_PKG_VERSION"),"volume":player.volume,"listening":self.player.listening.status(),"sleep":self.sleep.snapshot().await}),
        );
        let account = self.api.session_generation();
        let authenticated = self.api.authenticated().await;
        if self.api.session_generation() == account {
            publish(
                json!({"type":"state","accountGeneration":account.to_string(),"state":{"authenticated":authenticated,"accountGeneration":account.to_string()}}),
            );
        }
        // Device enumeration initializes libmpv. Opening the application or
        // restoring a paused checkpoint must not start that engine eagerly.
        // Playback reconciles the saved device before opening audio itself.
        if self.settings_active.load(Ordering::Acquire) {
            self.update_audio(None).await;
        }
        Ok(())
    }
    async fn check_listening(&self, args: &Value) {
        let account = self.api.session_generation();
        let snapshot = self.owner.shared_snapshot();
        let generation = snapshot.playback_generation;
        if args["generation"] != generation.to_string() || args["_account"] != account.to_string() {
            return;
        }
        let Some(item) = snapshot
            .queue
            .as_ref()
            .and_then(|q| q.items.get(snapshot.index))
        else {
            return;
        };
        if item.source.as_deref() == Some("local") || item.id.is_empty() {
            return;
        }
        let request = self.history_check.fetch_add(1, Ordering::AcqRel) + 1;
        let show = |busy: bool, message: &str, count: usize| {
            publish(
                json!({"type":"state","accountGeneration":account.to_string(),
            "playbackGeneration":generation.to_string(),"state":{"historyChecking":busy,"historyCheck":message,"historyCount":count}}),
            )
        };
        show(true, "", 0);
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.api.recent_music(account),
        )
        .await;
        let mut last = self.history_head.lock().unwrap();
        if self.history_check.load(Ordering::Acquire) != request
            || self.api.session_generation() != account
            || self.owner.playback_generation() != generation
        {
            return;
        }
        let Ok(Ok(feed)) = result else {
            let message = match &result {
                Ok(Err(e))
                    if e.starts_with("YouTube Music показал")
                        || e.starts_with("Не удалось распознать формат") =>
                {
                    e.as_str()
                }
                _ => "Не удалось проверить историю YouTube Music.",
            };
            show(false, message, 0);
            return;
        };
        let message = history_result(&feed, &item.id, account, &mut last);
        show(
            false,
            message,
            feed.sections.iter().map(|s| s.items.len()).sum(),
        );
    }

    pub(super) async fn settings_command(
        &self,
        action: &str,
        args: &Value,
        revision: u64,
    ) -> Result<(), String> {
        match action {
            "lyrics-visibility" => {
                let _guard = self.settings_gate.lock().await;
                if self.settings_revision.load(Ordering::Acquire) != revision {
                    return Ok(());
                }
                let enabled = args["enabled"].as_bool().unwrap_or(true);
                neisora_core::api::private_write(
                    &self.directory.join("lyrics-visible.txt"),
                    if enabled { b"true" } else { b"false" },
                )?;
                self.lyrics_visible.store(enabled, Ordering::Release);
                state(json!({"lyricsVisible":enabled}));
            }
            "visualizer-preferences" => {
                let _guard = self.settings_gate.lock().await;
                if self.settings_revision.load(Ordering::Acquire) != revision {
                    return Ok(());
                }
                let mut preferences = self.appearance.state().await.preferences;
                preferences.visualizer = neisora_core::appearance::VisualizerPreferences {
                    mode: args["mode"].as_str().unwrap_or("off").into(),
                    sensitivity: args["sensitivity"]
                        .as_f64()
                        .unwrap_or(preferences.visualizer.sensitivity),
                    intensity: args["intensity"].as_f64().unwrap_or(0.55),
                    speed: args["speed"].as_f64().unwrap_or(1.0),
                };
                self.appearance.save(preferences).await?;
                self.appearance_state().await;
            }
            "settings" => self.settings_state().await?,
            "theme" | "theme-save" | "theme-delete" | "follow-wallpaper" => {
                let _guard = self.settings_gate.lock().await;
                if self.settings_revision.load(Ordering::Acquire) != revision {
                    return Ok(());
                }
                let mut preferences = self.appearance.state().await.preferences;
                if action == "theme-save" {
                    let theme: neisora_core::appearance::Theme =
                        serde_json::from_value(args["theme"].clone())
                            .map_err(|_| "Проверь цвета темы")?;
                    preferences.custom.retain(|t| t.id != theme.id);
                    if preferences.custom.len() >= 40 {
                        return Err("Можно сохранить до 40 своих тем".into());
                    }
                    preferences.selected = theme.id.clone();
                    preferences.follow_wallpaper = false;
                    preferences.custom.push(theme);
                } else if action == "theme-delete" {
                    let id = args["id"].as_str().ok_or("Не выбрана тема")?;
                    preferences.custom.retain(|t| t.id != id);
                    if preferences.selected == id {
                        preferences.selected = "violet".into();
                    }
                } else if action == "follow-wallpaper" {
                    let enabled = args["enabled"].as_bool() == Some(true);
                    if enabled {
                        let theme = self
                            .appearance
                            .wallpaper_theme(neisora_core::wallpaper::current_path()?)
                            .await?;
                        *self.wallpaper_theme.lock().unwrap() = Some(theme);
                    }
                    preferences.follow_wallpaper = enabled;
                } else if action == "theme" {
                    let id = args["id"].as_str().ok_or("Не выбрана тема")?;
                    if !neisora_core::appearance::presets()
                        .iter()
                        .chain(preferences.custom.iter())
                        .any(|t| t.id == id)
                    {
                        return Err("Тема не найдена".into());
                    }
                    preferences.selected = id.into();
                    preferences.follow_wallpaper = false;
                }
                self.appearance.save(preferences).await?;
                self.appearance_state().await;
            }
            "audio-output" => {
                self.update_audio(Some(args["id"].as_str().unwrap_or_default().into()))
                    .await;
            }
            "audio-refresh" => {
                self.update_audio(None).await;
            }
            "check-listening" => self.check_listening(args).await,
            "listening-sync" => {
                if self
                    .listening_busy
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    return Ok(());
                }
                state(json!({"listeningBusy":true,"listeningError":""}));
                let result = self
                    .player
                    .listening
                    .set_enabled(args["enabled"].as_bool().unwrap_or(false))
                    .await;
                state(json!({
                    "listening":self.player.listening.status(),
                    "listeningBusy":false,
                    "listeningError":if result.is_err(){"Не удалось сохранить настройку"}else{""}
                }));
                self.listening_busy.store(false, Ordering::Release);
            }
            "sleep" => {
                state(json!({"sleepBusy":true,"sleepError":""}));
                use neisora_player::sleep_timer::Request;
                let request = match args["mode"].as_str() {
                    Some("off") => Request::Off {},
                    Some("track") => Request::Track {},
                    Some("minutes") => Request::Minutes {
                        minutes: args["minutes"].as_u64().unwrap_or_default() as u32,
                    },
                    _ => return Err("Некорректный таймер".into()),
                };
                match self.sleep.set(request).await {
                    Ok(timer) => {
                        state(json!({"sleep":timer,"sleepBusy":false,"sleepError":""}));
                        publish(json!({"type":"window","action":"sleep-saved"}));
                    }
                    Err(_) => state(
                        json!({"sleepBusy":false,"sleepError":"Не удалось установить таймер. Попробуй ещё раз."}),
                    ),
                }
            }
            _ => return Err("Неизвестная настройка".into()),
        }
        Ok(())
    }
}

fn history_result(
    feed: &Feed,
    target: &str,
    account: u64,
    last: &mut Option<(u64, String)>,
) -> &'static str {
    let mut ids = feed
        .sections
        .iter()
        .flat_map(|s| s.items.iter())
        .filter(|i| i.kind == "song" && !i.id.is_empty())
        .map(|i| i.id.as_str());
    let Some(first) = ids.next() else {
        return "В истории YouTube Music нет доступных треков.";
    };
    let changed = last
        .as_ref()
        .is_some_and(|(a, id)| *a == account && id != first);
    let message = if first == target && changed {
        "С прошлой проверки этот трек вышел на первое место в истории YouTube Music."
    } else if first == target {
        "Этот трек первый в истории YouTube Music."
    } else if ids.any(|id| id == target) {
        "Трек есть в недавней истории. Это может быть прошлое прослушивание."
    } else {
        "Трека пока нет среди последних записей. Проверь позже или убедись, что история YouTube включена."
    };
    *last = Some((account, first.to_owned()));
    message
}
#[test]
fn history_requires_a_new_head_in_the_same_account_to_confirm_change() {
    let feed = neisora_core::model::feed(
        &json!({"musicShelfRenderer":{"contents":[
            {"musicResponsiveListItemRenderer":{"title":{"simpleText":"First"},"playlistItemData":{"videoId":"abcdefghijk"}}},
            {"musicResponsiveListItemRenderer":{"title":{"simpleText":"Old"},"playlistItemData":{"videoId":"12345678901"}}}
        ]}}),
        true,
    );
    let mut last = Some((1, "12345678901".to_string()));
    assert!(history_result(&feed, "abcdefghijk", 1, &mut last).starts_with("С прошлой"));
    assert!(history_result(&feed, "abcdefghijk", 1, &mut last).starts_with("Этот трек"));
    assert!(history_result(&feed, "12345678901", 1, &mut last).contains("прошлое"));
    assert!(history_result(&feed, "aaaaaaaaaaa", 1, &mut last).contains("пока нет"));
    last = Some((2, "12345678901".to_string()));
    assert!(history_result(&feed, "abcdefghijk", 1, &mut last).starts_with("Этот трек"));
}
