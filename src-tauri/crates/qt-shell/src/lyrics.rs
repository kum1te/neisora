use super::*;
impl Backend {
    pub(super) async fn lyrics_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
        request: u64,
    ) -> Result<(), String> {
        let snapshot = self.owner.playback_view();
        let Some(item) = snapshot.item else {
            return Ok(());
        };
        let account = self.api.session_generation();
        let version_request = action == "lyric-versions" || action == "lyric-preview";
        let valid = || {
            (if version_request {
                self.lyric_versions_request.load(Ordering::Acquire)
            } else {
                self.lyrics_request.load(Ordering::Acquire)
            }) == request
                && self.api.session_generation() == account
                && self.owner.playback_generation() == snapshot.playback_generation
        };
        if !valid() {
            return Ok(());
        }
        let choice_action = matches!(action, "lyric-select" | "lyric-reset");
        let _choice_guard = if choice_action {
            Some(self.lyric_choice_gate.lock().await)
        } else {
            None
        };
        if !valid() {
            return Ok(());
        }
        if choice_action {
            self.play_state(
                snapshot.playback_generation,
                json!({"lyricChoiceBusy":true,"lyricVersionsError":""}),
            );
        }
        let local = item.source.as_deref() == Some("local");
        if local && action != "lyrics" && action != "lyric-offset" {
            self.play_state(
                snapshot.playback_generation,
                json!({"lyricChoiceBusy":false}),
            );
            return Ok(());
        }
        if action == "lyric-versions" {
            self.play_state(snapshot.playback_generation,json!({"lyricVersions":[],"lyricPreview":null,"lyricPreviewing":null,"lyricVersionsLoading":true,"lyricVersionsStatus":"","lyricVersionsError":""}));
        } else if action == "lyric-preview" {
            self.play_state(snapshot.playback_generation,json!({"lyricPreview":null,"lyricPreviewing":args["id"],"lyricVersionsLoading":false,"lyricVersionsStatus":"","lyricVersionsError":""}));
        }
        if action == "lyrics" || action == "lyric-select" || action == "lyric-reset" {
            self.play_state(snapshot.playback_generation,
            json!({"lyricsLoading":action=="lyrics" || action=="lyric-select" || action=="lyric-reset","lyricsStatus":""}),
        );
        }
        let result=async {
            match action {
                "lyric-versions"=>{
                    let versions=self.lyrics.versions(&self.api,item.title.clone(),item.subtitle.clone(),args["query"].as_str().unwrap_or_default().into()).await?;
                    if valid(){self.play_state(snapshot.playback_generation,json!({"lyricVersions":versions,"lyricVersionsStatus":if versions.is_empty(){"Версии не найдены. Попробуй другое название или исполнителя."}else{""}}));}
                    return Ok::<_,String>(());
                }
                "lyric-preview"=>{
                    let selection=self.lyrics.version(&self.api,args["id"].as_u64().unwrap_or_default()).await?;
                    if valid(){self.play_state(snapshot.playback_generation,json!({"lyricPreview":selection}));}
                    return Ok(());
                }
                "lyric-select"=>{
                    let selection=self.lyrics.version(&self.api,args["id"].as_u64().unwrap_or_default()).await?;
                    if !valid(){return Ok(());}
                    self.lyric_choices.set(item.id.clone(),Some(selection)).await?;
                    if !valid(){return Ok(());}
                    self.lyrics.invalidate(&item.id).await;
                }
                "lyric-reset"=>{
                    if !valid(){return Ok(());}
                    self.lyric_choices.set(item.id.clone(),None).await?;
                    self.lyrics.invalidate(&item.id).await;
                    self.karaoke.invalidate(&item.id).await;
                }
                "lyric-offset"=>{
                    let selection=if local {None}else{self.lyric_choices.get(&item.id).await?};
                    if !valid(){return Ok(());}
                    let offset=self.lyric_choices.shift_offset(&item.id,selection.map(|s|s.record.id),args["delta"].as_f64()).await?;
                    if valid(){self.play_state(snapshot.playback_generation,json!({"lyricsOffset":offset}));}
                    return Ok(());
                }
                _=>{}
            }
            drop(_choice_guard);
            if choice_action && valid() {
                self.play_state(snapshot.playback_generation,json!({"lyricChoiceBusy":false}));
                publish(json!({"type":"window","playbackGeneration":snapshot.playback_generation.to_string(),"accountGeneration":account.to_string(),"action":"lyric-choice-saved"}));
            }
            if args["refresh"].as_bool()==Some(true){self.lyrics.invalidate(&item.id).await;self.karaoke.invalidate(&item.id).await;}
            let (lyrics,offset,version)=if local {
                let music=self.local_music.clone();let id=item.id.clone();
                (tokio::task::spawn_blocking(move||music.lyrics(&id)).await.map_err(|_|"Не удалось прочитать текст")??,self.lyric_choices.offset(&item.id).await?,None)
            } else {
                let offset=self.lyric_choices.offset(&item.id).await?;
                let selection=self.lyric_choices.get(&item.id).await?;
                let version=selection.as_ref().map(|s|s.record.id);
                let lyrics=if let Some(selection)=selection {
                    if let Some(lyrics)=selection.lyrics {lyrics}
                    else {
                        let loaded=self.lyrics.version(&self.api,selection.record.id).await?;
                        if valid(){let _=self.lyric_choices.cache_if_current(&item.id,loaded.clone()).await;}
                        loaded.lyrics.ok_or("Не удалось загрузить выбранный текст")?
                    }
                } else {
                    let player=self.player.snapshot().await;
                    let duration=if player.duration>0.0 {player.duration}else{item.duration.split(':').try_fold(0.0,|t,v|v.parse::<u32>().ok().map(|v|t*60.0+v as f64)).unwrap_or_default()};
                    let credit=neisora_core::lyrics::performer(&item.subtitle).to_owned();
                    let recording=tokio::time::timeout(std::time::Duration::from_secs(4),self.recordings.get(&self.api,&item.title,&credit,duration,item.is_music_video)).await.ok().flatten();
                    if !valid(){return Ok(());}
                    let (title,artist,duration)=recording.as_ref().map(|r|(r.title.clone(),r.artist.clone(),r.duration)).unwrap_or_else(||(item.title.clone(),credit.clone(),duration));
                    self.load_word_lyrics(item.id.clone(),title,artist,duration,snapshot.playback_generation,account,request);
                    self.lyrics.get_with_recording(&self.api,item.id.clone(),item.title.clone(),credit,duration,recording).await?
                };
                (lyrics,offset,version)
            };
            let offset=if local {offset}else{self.lyric_choices.offset(&item.id).await?};
            if valid() && self.lyric_words_request.load(Ordering::Acquire)!=request {self.play_state(snapshot.playback_generation,json!({"lyrics":lyrics,"lyricsOffset":offset,"lyricSelected":version,"lyricsStatus":if lyrics.lines.is_empty() && lyrics.plain.trim().is_empty(){"Текст пока не найден"}else{""}}));}
            Ok(())
        }.await;
        if valid() && choice_action {
            self.play_state(snapshot.playback_generation,json!({"lyricChoiceBusy":false,"lyricVersionsError":if result.is_err(){"Не удалось сохранить выбор текста. Попробуй ещё раз."}else{""}}));
        }
        if valid() && version_request {
            self.play_state(snapshot.playback_generation,json!({"lyricVersionsLoading":false,"lyricPreviewing":null,"lyricVersionsError":if result.is_err(){"Не удалось загрузить версии текста. Попробуй ещё раз."}else{""}}));
        }
        if valid() && !version_request && action != "lyric-offset" {
            self.play_state(snapshot.playback_generation, json!({"lyricsLoading":false}));
            if result.is_err() && self.lyric_words_request.load(Ordering::Acquire) != request {
                self.play_state(
                    snapshot.playback_generation,
                    json!({"lyricsStatus":"Не удалось загрузить текст. Попробуй ещё раз."}),
                );
            }
        }
        Ok(())
    }
    fn load_word_lyrics(
        self: &Arc<Self>,
        id: String,
        title: String,
        artist: String,
        duration: f64,
        generation: u64,
        account: u64,
        request: u64,
    ) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let Some(lyrics)=this.karaoke.get(&this.api,id.clone(),title,artist,duration).await else{return;};
            if !lyrics.lines.iter().any(|line|!line.words.is_empty()){return;}
            let offset=this.lyric_choices.offset(&id).await.unwrap_or_default();
            if this.lyrics_request.load(Ordering::Acquire)!=request || this.api.session_generation()!=account || this.owner.playback_generation()!=generation {return;}
            this.lyric_words_request.store(request,Ordering::Release);
            this.play_state(generation,json!({"lyrics":lyrics,"lyricsOffset":offset,"lyricSelected":null,"lyricsLoading":false,"lyricsStatus":""}));
        });
    }
}
