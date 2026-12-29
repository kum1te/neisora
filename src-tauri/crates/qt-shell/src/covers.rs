use super::*;

// A pruned cache entry can be recreated at the same path. Give Qt a new cache
// key only when the file changes; MPRIS continues to receive the plain file URL.
fn ui_artwork_url(url: &url::Url, path: &std::path::Path) -> String {
    let mut versioned = url.clone();
    if let Some(modified) = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
    {
        versioned
            .query_pairs_mut()
            .append_pair("revision", &modified.as_nanos().to_string());
    }
    versioned.to_string()
}
impl Backend {
    pub(super) fn upgrade_cover(self: &Arc<Self>, duration: f64) {
        let native = self.player.generation();
        if self.cover_generation.swap(native, Ordering::AcqRel) == native {
            return;
        }
        let snapshot = self.owner.playback_view();
        let Some(item) = snapshot.item else {
            return;
        };
        if item.source.as_deref() == Some("local") {
            self.image_sized(&item, true);
            return;
        }
        // Match the source shell: video thumbnails can be replaced only by a
        // matching catalog recording; playback itself is never substituted.
        if !(item.image.contains("ytimg.com") || item.image.contains("yt3.")) {
            return;
        }
        let this = self.clone();
        let account = self.api.session_generation();
        self.runtime.spawn(async move {
            let Some(recording)=this.recordings.get(&this.api,&item.title,&item.subtitle,duration,item.is_music_video).await else{return;};
            if recording.image.is_empty(){return;}
            let Ok(path)=this.artwork.load_large(&recording.image).await else{return;};
            if this.api.session_generation()!=account || this.owner.playback_generation()!=snapshot.playback_generation{return;}
            if let Ok(url)=url::Url::from_file_path(&path) {
                this.discord.upgrade_cover(snapshot.playback_generation,&recording.image,|| {
                    this.api.session_generation()==account && this.owner.playback_generation()==snapshot.playback_generation
                });
                #[cfg(target_os="linux")]
                {let mut media=this.media_state.write().unwrap_or_else(std::sync::PoisonError::into_inner);if media.id==item.id{media.cover=url.to_string();}}
                publish(json!({"type":"artwork","key":item.image,"url":ui_artwork_url(&url,&path),"size":1024,"priority":2}));
            }
        });
    }
    pub(super) fn preview_cover(self: &Arc<Self>, item: &Item) {
        if item.source.as_deref() == Some("local")
            || !(item.kind == "song"
                || item.is_music_video
                || item.endpoint.pointer("/watchEndpoint/videoId").is_some())
            || !(item.image.contains("ytimg.com") || item.image.contains("yt3."))
            || item.subtitle.is_empty()
        {
            return;
        }
        let account = self.api.session_generation();
        let flight = format!("preview:{account}:{}", item.image);
        {
            let mut flights = self.images.lock().unwrap();
            if flights.iter().filter(|k| k.starts_with("preview:")).count() >= 48
                || !flights.insert(flight.clone())
            {
                return;
            }
        }
        let this = self.clone();
        let item = item.clone();
        self.runtime.spawn(async move{
            if let Some(recording)=this.recordings.preview(&this.api,&item,account).await {
                if this.api.session_generation()==account && !recording.image.is_empty(){
                    if let Ok(path)=this.artwork.load_large(&recording.image).await {
                        if let Ok(url)=url::Url::from_file_path(&path){
                            if this.api.session_generation()==account{
                                publish(json!({"type":"artwork","key":item.image,"url":ui_artwork_url(&url,&path),"size":1024,"priority":1}));
                            }
                        }
                    }
                }
            }
            this.images.lock().unwrap().remove(&flight);
        });
    }
    pub(super) fn image(self: &Arc<Self>, item: &Item) {
        // Video covers are resolved on demand by the visible Cover delegate.
        if !(item.image.contains("ytimg.com") || item.image.contains("yt3.")) {
            self.image_sized(item, false);
        }
    }
    pub(super) fn image_sized(self: &Arc<Self>, item: &Item, large: bool) {
        let local = item.source.as_deref() == Some("local");
        let key = image_key(item).into_owned();
        let flight = format!("{key}:{}", if large { 1024 } else { 256 });
        if key.is_empty() || !self.images.lock().unwrap().insert(flight.clone()) {
            return;
        }
        let this = self.clone();
        let id = item.id.clone();
        self.runtime.spawn(async move {
            let path = if local {
                this.local_music.artwork_file(id.clone(),large).await.ok().flatten()
            } else {
                if large {this.artwork.load_large(&key).await.ok()}else{this.artwork.load(&key).await.ok()}
            };
            if let Some(path) = path {
                if let Ok(url) = url::Url::from_file_path(&path) {
                    #[cfg(target_os = "linux")]
                    {
                        let mut media = this
                            .media_state
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if media.id == id && (large || media.cover.is_empty()) {
                            media.cover = url.to_string();
                        }
                    }
                    publish(json!({"type":"artwork","key":key,"url":ui_artwork_url(&url,&path),"size":if large {1024}else{256}}));
                }
            }
            this.images.lock().unwrap().remove(&flight);
        });
    }
}
