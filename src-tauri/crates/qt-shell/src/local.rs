//! Qt presentation of the existing authorized-folder index. Paths are accepted
//! only when adding a folder; playback/artwork use opaque indexed IDs.
use super::*;

#[derive(Clone, Default)]
pub(super) struct LocalView {
    pub request: u64,
    pub query: String,
    pub artist: String,
    pub album: String,
    pub loaded: usize,
}
impl Backend {
    pub(super) fn local_status(&self) {
        let status = self.local_music.status();
        state(
            json!({"localFolders":status.folders,"localTotal":status.total,"localScanning":status.scanning,"localWarning":status.warning}),
        );
    }
    pub(super) fn view_state(&self, request: u64, mut value: Value) {
        value["pageGeneration"] = json!(request.to_string());
        if value["loading"] == true {
            value["collection"] = Value::Null;
            value["hasMore"] = json!(false);
            value["moreLoading"] = json!(false);
            value["playlistBusy"] = json!(false);
            value["collectionBusy"] = json!(false);
            value["playlistError"] = json!("");
        }
        if self.page.load(Ordering::Acquire) == request {
            publish(json!({"type":"state","viewGeneration":request.to_string(),"state":value}));
        }
    }
    pub(super) fn render_local(self: &Arc<Self>, request: u64) {
        // Scan notifications and pagination can arrive on different workers.
        // Keep their bounded snapshot chunks together until the model commit.
        let mut rendered = self.local_render.lock().unwrap();
        if !self.local_active.load(Ordering::Acquire)
            || self.page.load(Ordering::Acquire) != request
        {
            return;
        }
        let view = self.local_view.lock().unwrap().clone();
        if view.request != request {
            return;
        }
        let previous = rendered.filter(|(id, _, _)| *id == request);
        let (revision, start, first) = self.local_music.window(
            &view.query,
            &view.artist,
            &view.album,
            previous.map_or(0, |v| v.2),
            view.loaded.max(100),
            previous.map(|v| v.1),
        );
        let loaded = start + first.items.len();
        {
            let mut active = self.catalog.lock().unwrap();
            if self.page.load(Ordering::Acquire) != request {
                return;
            }
            if start == 0 {
                active.clear();
            }
            for item in &first.items {
                active.insert(format!("{request}:{}", item.id), item.clone());
            }
        }
        publish(
            json!({"type":"library-start","viewGeneration":request.to_string(),"append":start>0}),
        );
        for (chunk, items) in first.items.chunks(100).enumerate() {
            if self.page.load(Ordering::Acquire) != request {
                return;
            }
            let shown: Vec<_> = items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let mut row = present(item, &format!("{request}:{}", item.id));
                    row["rowNumber"] = json!(start + chunk * 100 + index + 1);
                    row
                })
                .collect();
            publish(
                json!({"type":"library-chunk","viewGeneration":request.to_string(),"items":shown}),
            );
        }
        publish(json!({"type":"library-end","viewGeneration":request.to_string()}));
        *rendered = Some((request, revision, loaded));
        let status = if first.status.scanning {
            "Индексируем музыку…"
        } else if first.total == 0 && first.status.folders.is_empty() {
            "Добавь папку с музыкой, чтобы слушать локальные файлы."
        } else if first.total == 0 {
            "Ничего не найдено"
        } else {
            ""
        };
        let mut patch = json!({"page":"local","title":"На устройстве","loading":false,"status":status,"sections":[],
            "localQuery":view.query,"localArtist":view.artist,"localAlbum":view.album,"localTotal":first.total,"localLoaded":loaded.min(first.total),"localScanning":first.status.scanning,
            "localFolders":first.status.folders,"localWarning":first.status.warning});
        if start == 0 {
            patch["localArtists"] = json!(first.artists);
            patch["localAlbums"] = json!(first.albums);
        } else {
            patch.as_object_mut().unwrap().remove("sections");
        }
        self.view_state(request, patch);
    }
    pub(super) fn local_queue(&self, offset: usize) -> Queue {
        let view = self.local_view.lock().unwrap().clone();
        let (_, _, page) = self.local_music.window(
            &view.query,
            &view.artist,
            &view.album,
            offset,
            view.loaded.max(100),
            None,
        );
        let next = offset + page.items.len();
        Queue { title:"На устройстве".into(),items:page.items,selected:0,dynamic:false,shuffled:false,excluded:vec![],update_section:None,
            context:json!({"localLibrary":true}),continuation:(next<page.total).then(||json!({"localLibrary":true,"query":view.query,"artist":view.artist,"album":view.album,"offset":next})) }
    }
    pub(super) fn local_continuation(
        &self,
        endpoint: &Value,
        limit: usize,
    ) -> Result<Queue, String> {
        let offset = endpoint["offset"]
            .as_u64()
            .filter(|v| *v <= 50_000)
            .ok_or("Некорректная страница локальной очереди")? as usize;
        let query = endpoint["query"].as_str().unwrap_or_default().to_owned();
        let artist = endpoint["artist"].as_str().unwrap_or_default().to_owned();
        let album = endpoint["album"].as_str().unwrap_or_default().to_owned();
        if [&query, &artist, &album].iter().any(|v| v.len() > 512) {
            return Err("Некорректные фильтры".into());
        }
        let (_, _, page) = self.local_music.window(
            &query,
            &artist,
            &album,
            offset,
            offset.saturating_add(limit),
            None,
        );
        let next = offset + page.items.len();
        Ok(Queue { title:"На устройстве".into(),items:page.items,selected:0,dynamic:false,shuffled:false,excluded:vec![],update_section:None,
            context:json!({"localLibrary":true}),continuation:(next<page.total).then(||json!({"localLibrary":true,"query":query,"artist":artist,"album":album,"offset":next})) })
    }
    pub(super) async fn local_command(
        self: Arc<Self>,
        action: &str,
        args: &Value,
        request: u64,
    ) -> Result<(), String> {
        match action {
            "local" => {
                *self.local_view.lock().unwrap() = LocalView {
                    request,
                    query: args["query"].as_str().unwrap_or_default().into(),
                    artist: args["artist"].as_str().unwrap_or_default().into(),
                    album: args["album"].as_str().unwrap_or_default().into(),
                    loaded: 100,
                };
            }
            "add-folder" => {
                let path = url::Url::parse(args["url"].as_str().ok_or("Не выбрана папка")?)
                    .map_err(|_| "Некорректный адрес папки")?
                    .to_file_path()
                    .map_err(|_| "Нужна локальная папка")?;
                let library = self.local_music.clone();
                tokio::task::spawn_blocking(move || library.add_folder(path))
                    .await
                    .map_err(|_| "Не удалось подключить папку")??;
            }
            "remove-folder" => {
                let id = args["id"].as_str().ok_or("Не выбрана папка")?.to_owned();
                let library = self.local_music.clone();
                tokio::task::spawn_blocking(move || library.remove_folder(&id))
                    .await
                    .map_err(|_| "Не удалось отключить папку")??;
            }
            "scan-local" => self.local_music.request_scan(),
            "more-local" => {
                let mut view = self.local_view.lock().unwrap();
                view.loaded = view.loaded.saturating_add(100).min(50_000);
            }
            _ => return Err("Неизвестная команда локальной коллекции".into()),
        }
        self.render_local(request);
        if self.settings_active.load(Ordering::Acquire) {
            self.local_status();
        }
        Ok(())
    }
}
