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
