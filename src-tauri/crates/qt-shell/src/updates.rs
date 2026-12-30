use super::*;
use neisora_core::updates::{
    self as core,
    install::{self, Pending, Target},
    Available, Preferences,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
struct Inner {
    preferences: Preferences,
    available: Option<Available>,
    stage: &'static str,
    error: String,
    outcome: &'static str,
    downloaded: u64,
    total: u64,
    revision: u64,
    cancellation: Option<tokio::sync::watch::Sender<bool>>,
    pending: Option<Pending>,
}
pub(super) struct Updates {
    directory: PathBuf,
    target: Option<Target>,
    inner: Mutex<Inner>,
    wake: tokio::sync::Notify,
}
impl Updates {
    pub fn new(directory: PathBuf) -> Arc<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        let outcome = std::fs::File::open(directory.join("update-result.json"))
            .ok()
            .and_then(|f| f.take(1025).read_to_end(&mut bytes).ok())
            .filter(|size| *size <= 1024)
            .map(|_| bytes)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| match v["state"].as_str() {
                Some("updated") => "",
                Some("rolled_back") => "Новая версия не запустилась. Восстановлена предыдущая.",
                Some("failed") => "Не удалось установить обновление. Попробуй ещё раз.",
                _ => "",
            })
            .unwrap_or("");
        let _ = std::fs::remove_file(directory.join("update-result.json"));
        let target = install::detect();
        let preferences = Preferences::read(&directory);
        let package = target
            .as_ref()
            .map(|t| t.package)
            .unwrap_or_else(install::preferred);
        let available = core::cached(
            &directory,
            env!("CARGO_PKG_VERSION"),
            package,
            preferences.previews,
        );
        let stage = if available.is_some() {
            "available"
        } else {
            "idle"
        };
        Arc::new(Self {
            target,
            inner: Mutex::new(Inner {
                preferences,
                available,
                stage,
                error: String::new(),
                outcome,
                downloaded: 0,
                total: 0,
                revision: 0,
                cancellation: None,
                pending: None,
            }),
            directory,
            wake: tokio::sync::Notify::new(),
        })
    }
    pub fn publish(&self) {
        let s = self.inner.lock().unwrap();
        state(json!({"updates":{
            "preferences":s.preferences,"available":s.available,"stage":s.stage,"error":s.error,"outcome":s.outcome,
            "downloaded":s.downloaded,"total":s.total,"supported":self.target.is_some(),
            "show":s.available.as_ref().is_some_and(|a|s.preferences.show(&a.version,now())),
        }}));
    }
    pub fn worker(self: &Arc<Self>, runtime: &tokio::runtime::Handle, enabled: bool) {
        self.publish();
        let outcome = self.inner.lock().unwrap().outcome;
        if !outcome.is_empty() {
            state(json!({"notice":outcome}));
        }
        if !enabled {
            return;
        }
        let weak = Arc::downgrade(self);
        runtime.spawn(async move{
            loop{
                let Some(this)=weak.upgrade() else{return};
                let delay={
                    let s=this.inner.lock().unwrap();
                    if !s.preferences.automatic {None}
                    else if s.preferences.last_check==0 {Some(15)}
                    else {Some(s.preferences.last_check.saturating_add(86400).saturating_sub(now()).clamp(1,86400))}
                };
                let delay={
                    let s=this.inner.lock().unwrap();
                    let reminder=s.preferences.remind_after.saturating_sub(now());
                    if reminder>0 && s.preferences.notifications && s.available.is_some(){
                        Some(delay.unwrap_or(86400).min(reminder))
                    }else{delay}
                };
                match delay{
                    None=>this.wake.notified().await,
                    Some(seconds)=>{
                        tokio::select!{
                            _=tokio::time::sleep(Duration::from_secs(seconds))=>{this.check(false).await;this.publish();},
                            _=this.wake.notified()=>{},
                        }
                    }
                }
            }
        });
    }
    pub async fn check(self: &Arc<Self>, manual: bool) {
        let (revision, previews) = {
            let mut s = self.inner.lock().unwrap();
            if matches!(s.stage, "checking" | "downloading" | "installing")
                || !s.preferences.due(now(), manual)
            {
                return;
            }
            s.preferences.last_check = now();
            let saved = s.preferences.save(&self.directory);
            if saved.is_err() {
                s.error = "Не удалось сохранить настройки обновлений".into();
                drop(s);
                self.publish();
                return;
            }
            s.revision = s.revision.wrapping_add(1);
            s.stage = "checking";
            s.available = None;
            s.error.clear();
            (s.revision, s.preferences.previews)
        };
        self.publish();
        let package = self
            .target
            .as_ref()
            .map(|t| t.package)
            .unwrap_or_else(install::preferred);
        let result = core::check(env!("CARGO_PKG_VERSION"), package, previews).await;
        {
            let mut s = self.inner.lock().unwrap();
            if s.revision != revision {
                return;
            }
            match result {
                Ok(available) => {
                    s.available = available;
                    s.stage = if s.available.is_some() {
                        "available"
                    } else {
                        "current"
                    };
                }
                Err(_) => {
                    s.stage = "failed";
                    if manual {
                        s.error = "Не удалось проверить обновления. Попробуй позже.".into();
                    }
                }
            }
            if core::save_cached(&self.directory, s.available.as_ref()).is_err() && manual {
                s.error = "Не удалось сохранить настройки обновлений".into();
            }
        }
        self.publish();
    }
    pub fn preferences(&self, args: &Value) -> Result<(), String> {
        let mut s = self.inner.lock().unwrap();
        if s.stage == "installing" {
            return Err("Установка обновления уже началась".into());
        }
        let mut next = s.preferences.clone();
        next.automatic = args["automatic"] == true;
        next.notifications = args["notifications"] == true;
        next.previews = args["previews"] == true;
        let channel_changed = next.previews != s.preferences.previews;
        if channel_changed {
            next.last_check = 0;
        }
        next.save(&self.directory)?;
        s.preferences = next;
        if channel_changed {
            s.revision = s.revision.wrapping_add(1);
            if let Some(cancel) = s.cancellation.take() {
                cancel.send_replace(true);
            }
            s.available = None;
            core::save_cached(&self.directory, None)?;
            s.pending = None;
            s.stage = "idle";
            s.error.clear();
        }
        drop(s);
        self.publish();
        self.wake.notify_one();
        Ok(())
    }
    pub fn dismiss(&self, operation: &str) -> Result<(), String> {
        let mut s = self.inner.lock().unwrap();
        let mut next = s.preferences.clone();
        match operation {
            "later" => next.remind_tomorrow(now()),
            "skip" => {
                next.skipped_version = s.available.as_ref().map(|a| a.version.clone());
            }
            "mute" => next.notifications = false,
            _ => return Err("Неизвестная настройка обновлений".into()),
        }
        next.save(&self.directory)?;
        s.preferences = next;
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn cancel(&self) {
        if let Some(cancel) = self.inner.lock().unwrap().cancellation.as_ref() {
            cancel.send_replace(true);
        }
    }
    pub async fn prepare(self: &Arc<Self>, version: &str) -> Result<bool, String> {
        let Some(target) = self.target.clone() else {
            return Err("Для этой сборки нужно обновление вручную".into());
        };
        let (available, revision, mut cancel) = {
            let mut s = self.inner.lock().unwrap();
            if matches!(s.stage, "checking" | "downloading" | "installing") {
                return Ok(false);
            }
            let available = s
                .available
                .as_ref()
                .filter(|a| a.version == version)
                .cloned()
                .ok_or("Список обновлений изменился. Проверь ещё раз.")?;
            let (sender, receiver) = tokio::sync::watch::channel(false);
            s.cancellation = Some(sender);
            s.revision = s.revision.wrapping_add(1);
            s.stage = "downloading";
            s.error.clear();
            s.downloaded = 0;
            s.total = available.size;
            (available, s.revision, receiver)
        };
        self.publish();
        let directory = match install::staging(&self.directory) {
            Ok(dir) => dir,
            Err(error) => {
                self.prepare_error(revision, &error);
                return Ok(false);
            }
        };
        let this = self.clone();
        let progress = move |downloaded, total| {
            {
                let mut s = this.inner.lock().unwrap();
                if s.revision != revision {
                    return;
                }
                s.downloaded = downloaded;
                s.total = total;
            }
            this.publish();
        };
        let result = tokio::select! {
            value=core::download::fetch(&available,directory.path(),progress)=>value,
            _=cancel.changed()=>Err("Загрузка обновления отменена".into()),
        };
        if let Err(error) = result {
            self.prepare_error(revision, &error);
            return Ok(false);
        }
        let pending =
            tokio::task::spawn_blocking(move || Pending::new(directory, target, available))
                .await
                .map_err(|_| "Не удалось подготовить обновление")?;
        match pending {
            Ok(pending) => {
                let mut s = self.inner.lock().unwrap();
                if s.revision != revision {
                    return Ok(false);
                }
                if *cancel.borrow() {
                    drop(s);
                    self.prepare_error(revision, "Загрузка обновления отменена");
                    return Ok(false);
                }
                s.pending = Some(pending);
                s.cancellation = None;
                s.stage = "installing";
                drop(s);
                self.publish();
                Ok(true)
            }
            Err(error) => {
                self.prepare_error(revision, &error);
                Ok(false)
            }
        }
    }
    fn prepare_error(&self, revision: u64, error: &str) {
        let mut s = self.inner.lock().unwrap();
        if s.revision != revision {
            return;
        }
        s.stage = "available";
        s.error = error.into();
        s.cancellation = None;
        drop(s);
        self.publish();
    }
    pub fn abort_install(&self) {
        let mut s = self.inner.lock().unwrap();
        s.pending = None;
        s.stage = "available";
        s.error = "Не удалось сохранить очередь. Обновление отложено.".into();
        drop(s);
        self.publish();
    }
    pub fn take_pending(&self) -> Option<Pending> {
        self.inner.lock().unwrap().pending.take()
    }
}
impl Backend {
    pub(super) async fn update_command(
        self: &Arc<Self>,
        action: &str,
        args: &Value,
    ) -> Result<(), String> {
        match action {
            "update-check" => self.updates.check(true).await,
            "update-preferences" => self.updates.preferences(args)?,
            "update-dismiss" => self
                .updates
                .dismiss(args["operation"].as_str().unwrap_or_default())?,
            "update-cancel" => self.updates.cancel(),
            "update-install" => {
                if self
                    .updates
                    .prepare(args["version"].as_str().unwrap_or_default())
                    .await?
                {
                    if self.save_checkpoint().await.is_err() {
                        self.updates.abort_install();
                        return Ok(());
                    }
                    publish(json!({"type":"window","action":"quit"}));
                }
            }
            _ => {}
        }
        Ok(())
    }
}
