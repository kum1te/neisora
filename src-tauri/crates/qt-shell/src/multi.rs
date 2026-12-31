use super::*;
use neisora_multilistening::{
    protocol::{Snapshot, Track, MAX_QUEUE},
    sync::{Follower, Sample},
    transport::{Guest, Host, Invitation, Network},
};
use neisora_player::{player::PlayerState, queue_owner::QueueSnapshot};
use std::time::{Duration, Instant};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Preferences {
    name: String,
    relays: String,
    allow_relays: bool,
}
impl Preferences {
    fn network(&self) -> Network {
        Network {
            allow_relays: self.allow_relays,
            relays: self
                .relays
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            ..Default::default()
        }
    }
    fn valid(&self) -> bool {
        neisora_multilistening::protocol::text_valid(&self.name, 32)
            && self.relays.len() <= 2048
            && self.network().validate().is_ok()
    }
    fn load(directory: &std::path::Path) -> Self {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(directory.join("multilistening.json"))
            .ok()
            .and_then(|f| f.take(8193).read_to_end(&mut bytes).ok())
            .filter(|_| bytes.len() <= 8192)
            .and_then(|_| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(Self::valid)
            .unwrap_or_default()
    }
    fn idle(&self) -> Value {
        json!({"role":"idle","members":[],"error":"","busy":false,"invite":"","name":self.name,"relays":self.relays,"allowRelays":self.allow_relays})
    }
}
enum Active {
    Host(Arc<Host>),
    Guest(Arc<Guest>),
}
struct Backup {
    queue: Option<Queue>,
    position: f64,
    duration: f64,
}
pub(super) struct Multi {
    pub trace: neisora_multilistening::trace::Trace,
    pub revision: AtomicU64,
    pub changed: tokio::sync::Notify,
    pub suspended: AtomicBool,
    preferences: Mutex<Preferences>,
    role: AtomicUsize,
    active: Mutex<Option<Active>>,
    backup: Mutex<Option<Backup>>,
    status: Mutex<Value>,
    gate: tokio::sync::Mutex<()>,
    apply: tokio::sync::Mutex<()>,
    latest: Mutex<Option<Sample>>,
    resync: AtomicU64,
    workers: Mutex<Vec<tokio::task::AbortHandle>>,
}
impl Multi {
    pub fn new(directory: &std::path::Path) -> Self {
        let preferences = Preferences::load(directory);
        let status = preferences.idle();
        Self {
            trace: Default::default(),
            revision: AtomicU64::new(0),
            changed: tokio::sync::Notify::new(),
            suspended: AtomicBool::new(false),
            role: AtomicUsize::new(0),
            active: Mutex::default(),
            backup: Mutex::default(),
            status: Mutex::new(status),
            preferences: Mutex::new(preferences),
            gate: tokio::sync::Mutex::new(()),
            apply: tokio::sync::Mutex::new(()),
            latest: Mutex::default(),
            resync: AtomicU64::new(0),
            workers: Mutex::default(),
        }
    }
    pub fn is_guest(&self) -> bool {
        self.role.load(Ordering::Acquire) == 2
    }
    pub fn diagnostics(&self) -> Value {
        let status = self.status.lock().unwrap();
        let role = match status["role"].as_str() {
            Some("host") => "host",
            Some("guest") => "guest",
            Some("creating") => "creating",
            Some("connecting") => "connecting",
            _ => "idle",
        };
        let route = match status["route"].as_str() {
            Some("direct") => "direct",
            Some("relay") => "relay",
            _ => "unknown",
        };
        let events = self.trace.snapshot();
        let last_failure = events
            .iter()
            .rev()
            .find(|e| e.outcome == neisora_multilistening::trace::Outcome::Failed)
            .cloned();
        let preferences = self.preferences.lock().unwrap();
        json!({"events":events,"lastFailure":last_failure,"role":role,"connected":status["connected"].as_bool().unwrap_or(false),
            "reconnecting":status["reconnecting"].as_bool().unwrap_or(false),
            "members":status["members"].as_array().map_or(0,|m|m.len().min(8)),
            "route":route,"latencyMs":status["latency"].as_u64().unwrap_or(0).min(30000),
            "suspended":self.suspended.load(Ordering::Acquire),
            "relaysAllowed":preferences.allow_relays,
            "customRelays":!preferences.relays.trim().is_empty()})
    }
    pub fn publish(&self) {
        state(json!({"multi":self.status.lock().unwrap().clone()}));
    }
    pub fn patch(&self, change: Value) {
        let mut status = self.status.lock().unwrap();
        let mut changed = false;
        if let (Some(target), Some(change)) = (status.as_object_mut(), change.as_object()) {
            for (key, value) in change {
                if target.get(key) != Some(value) {
                    target.insert(key.clone(), value.clone());
                    changed = true;
                }
            }
        }
        if changed {
            state(json!({"multi":status.clone()}));
        }
    }
    pub(super) fn host(&self) -> Option<Arc<Host>> {
        match self.active.lock().unwrap().as_ref() {
            Some(Active::Host(host)) => Some(host.clone()),
            _ => None,
        }
    }
    pub fn queue(&self, view: &QueueSnapshot<Arc<Queue>>) {
        if let Some(host) = self.host() {
            let tracks = view
                .queue
                .as_ref()
                .map(|q| {
                    q.items
                        .iter()
                        .skip(view.index + 1)
                        .filter_map(track)
                        .take(MAX_QUEUE)
                        .collect()
                })
                .unwrap_or_default();
            host.queue(view.queue_generation, tracks);
            if view.player_generation.is_none() {
                host.publish(host_sample(view, &PlayerState::default()));
            }
        }
    }
    pub fn sample(&self, view: &QueueSnapshot<Arc<Queue>>, player: &PlayerState) {
        if let Some(host) = self.host() {
            host.publish(host_sample(view, player));
        }
    }
}
pub(super) fn changes_playback(action: &str) -> bool {
    matches!(
        action,
        "play"
            | "select"
            | "next"
            | "previous"
            | "toggle"
            | "stop"
            | "seek"
            | "enqueue"
            | "shuffle"
            | "repeat"
            | "repeat-mode"
            | "remove-queued"
            | "move-queued"
            | "clear-following"
            | "undo-queue"
            | "smoke-play"
            | "smoke-remote"
            | "multi-fixture-play"
    )
}
fn track(item: &Item) -> Option<Track> {
    if item.source.as_deref() == Some("local") {
        return None;
    }
    let duration = item
        .duration
        .split(':')
        .try_fold(0f64, |sum, n| n.parse::<f64>().ok().map(|n| sum * 60. + n))
        .unwrap_or(0.);
    let clip = |s: &str| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect::<String>()
    };
    let track = Track {
        id: item.id.clone(),
        title: clip(&item.title),
        artist: clip(&item.subtitle),
        duration,
    };
    track.valid().then_some(track)
}
fn host_sample(view: &QueueSnapshot<Arc<Queue>>, player: &PlayerState) -> Snapshot {
    let current = view
        .queue
        .as_ref()
        .and_then(|q| q.items.get(view.index))
        .and_then(track);
    let bound = view.player_generation.is_some();
    Snapshot {
        sequence: 0,
        generation: view.playback_generation,
        active: bound && player.active && current.is_some(),
        track: current,
        position: if bound { player.position.max(0.) } else { 0. },
        paused: !bound || player.paused,
        buffering: !bound || player.buffering,
    }
}
fn item(track: &Track) -> Result<Item, String> {
    serde_json::from_value(
        json!({"id":track.id,"title":track.title,"subtitle":track.artist,
        "duration":format!("{}:{:02}",track.duration as u64/60,track.duration as u64%60),
        "image":format!("https://i.ytimg.com/vi/{}/hqdefault.jpg",track.id),"kind":"song",
        "endpoint":{"watchEndpoint":{"videoId":track.id}},"play":null,"selected":true}),
    )
    .map_err(|_| "Некорректный трек комнаты".into())
}
impl Backend {
    pub(super) async fn multi_command(
        self: Arc<Self>,
        action: &str,
        args: &Value,
    ) -> Result<(), String> {
        if action == "multi-copy" {
            if let Some(host) = self.multi.host() {
                publish(
                    json!({"type":"clipboard","accountGeneration":args["_account"],"stateField":"multiCopied","text":host.invitation().map_err(|e|e.message())?}),
                );
            }
            return Ok(());
        }
        if action == "multi-remove" {
            if let Some(host) = self.multi.host() {
                host.remove(args["id"].as_str().unwrap_or_default());
            }
            return Ok(());
        }
        if action == "multi-resync" {
            if let Some(Active::Guest(guest)) = self.multi.active.lock().unwrap().as_ref() {
                if !guest.state.borrow().connected {
                    guest.retry();
                }
            }
            self.multi.suspended.store(false, Ordering::Release);
            self.multi.resync.fetch_add(1, Ordering::AcqRel);
            self.multi.patch(json!({"suspended":false,"error":""}));
            return Ok(());
        }
        use neisora_multilistening::trace::{Fault, Outcome, Stage};
        let trace = self.multi.trace.session();
        trace.event(
            match action {
                "multi-host" => Stage::HostRequested,
                "multi-join" => Stage::JoinRequested,
                _ => Stage::Leave,
            },
            Outcome::Started,
        );
        let revision = args["_multi"].as_u64().unwrap_or_default();
        let _gate = self.multi.gate.lock().await;
        if self.multi.revision.load(Ordering::Acquire) != revision {
            return Ok(());
        }
        self.clone().leave_multi_inner().await;
        if self.multi.revision.load(Ordering::Acquire) != revision {
            return Ok(());
        }
        if action == "multi-leave" {
            return Ok(());
        }
        let name = args["name"]
            .as_str()
            .unwrap_or(if action == "multi-host" {
                "Ведущий"
            } else {
                "Слушатель"
            })
            .trim()
            .to_owned();
        if name.is_empty() || !neisora_multilistening::protocol::text_valid(&name, 32) {
            trace.fail(Stage::Settings, Fault::InvalidSettings);
            self.multi
                .patch(json!({"busy":false,"error":"Имя должно содержать от 1 до 32 символов."}));
            return Ok(());
        }
        let saved = self.multi.preferences.lock().unwrap().clone();
        let preferences = Preferences {
            name: name.clone(),
            relays: args["relays"].as_str().unwrap_or(&saved.relays).to_owned(),
            allow_relays: args["allowRelays"].as_bool().unwrap_or(saved.allow_relays),
        };
        if !preferences.valid() {
            trace.fail(Stage::Settings, Fault::InvalidSettings);
            self.multi.patch(json!({"error":"Укажи не больше четырёх HTTPS-адресов ретрансляторов без логина и параметров."}));
            return Ok(());
        }
        trace.event(Stage::Settings, Outcome::Started);
        neisora_core::api::private_write(
            &self.directory.join("multilistening.json"),
            &serde_json::to_vec(&preferences)
                .map_err(|_| "Не удалось сохранить настройки MultiListening")?,
        )
        .inspect_err(|_| trace.fail(Stage::Settings, Fault::Io))?;
        trace.event(Stage::Settings, Outcome::Ready);
        let network = Network {
            trace: trace.clone(),
            ..preferences.network()
        };
        #[cfg(feature = "ui-fixtures")]
        let network = if self.multi_fixture.is_some() {
            Network {
                loopback: true,
                ..network
            }
        } else {
            network
        };
        *self.multi.preferences.lock().unwrap() = preferences;
        self.multi.patch(json!({"busy":true,"error":"","allowRelays":network.allow_relays,"role":if action=="multi-host" {"creating"} else {"connecting"}}));
        if action == "multi-host" {
            let player = self.player.snapshot().await;
            let initial = host_sample(&self.owner.shared_snapshot(), &player);
            let cancelled = self.multi.changed.notified();
            tokio::pin!(cancelled);
            cancelled.as_mut().enable();
            if self.multi.revision.load(Ordering::Acquire) != revision {
                return Ok(());
            }
            let result = tokio::select! {
                biased;
                _=&mut cancelled=>return Ok(()),
                result=Host::create(&network,name,initial)=>result,
            };
            let host = match result {
                Ok(host) => Arc::new(host),
                Err(e) => {
                    self.multi
                        .patch(json!({"busy":false,"role":"idle","error":e.message()}));
                    return Ok(());
                }
            };
            if self.multi.revision.load(Ordering::Acquire) != revision {
                host.close().await;
                return Ok(());
            }
            let invite = host.invitation().map_err(|e| e.message())?;
            self.multi.role.store(1, Ordering::Release);
            *self.multi.active.lock().unwrap() = Some(Active::Host(host.clone()));
            self.multi
                .patch(json!({"role":"host","busy":false,"invite":invite,"members":[],"error":""}));
            self.multi.queue(&self.owner.shared_snapshot());
            let mut members = host.members();
            let weak = Arc::downgrade(&self);
            let task = self.runtime.spawn(async move {
                while members.changed().await.is_ok() {
                    let Some(this) = weak.upgrade() else { break };
                    if this.multi.revision.load(Ordering::Acquire) != revision {
                        break;
                    }
                    let members = members.borrow_and_update().clone();
                    this.multi.patch(json!({"members":members}));
                }
            });
            self.multi.workers.lock().unwrap().push(task.abort_handle());
        } else {
            let invite = match Invitation::parse_traced(
                args["invitation"].as_str().unwrap_or_default(),
                &trace,
            ) {
                Ok(i) => i,
                Err(e) => {
                    self.multi
                        .patch(json!({"busy":false,"role":"idle","error":e.message()}));
                    return Ok(());
                }
            };
            let cancelled = self.multi.changed.notified();
            tokio::pin!(cancelled);
            cancelled.as_mut().enable();
            if self.multi.revision.load(Ordering::Acquire) != revision {
                return Ok(());
            }
            let result = tokio::select! {
                biased;
                _=&mut cancelled=>return Ok(()),
                result=Guest::join(&network,invite,name)=>result,
            };
            let guest = match result {
                Ok(g) => Arc::new(g),
                Err(e) => {
                    self.multi
                        .patch(json!({"busy":false,"role":"idle","error":e.message()}));
                    return Ok(());
                }
            };
            if self.multi.revision.load(Ordering::Acquire) != revision {
                guest.close().await;
                return Ok(());
            }
            trace.event(Stage::LocalQueue, Outcome::Started);
            // Cancel an older load before waiting for its transition gate.
            self.playback.fetch_add(1, Ordering::AcqRel);
            self.playback_changed.notify_waiters();
            self.save_checkpoint().await?;
            // Wait out already queued checkpoint writes before protecting the
            // personal session from room selections.
            {
                let _checkpoint = self.checkpoint_gate.lock().await;
                let _transition = self.transitions.lock().await;
                if self.multi.revision.load(Ordering::Acquire) != revision {
                    trace.event(Stage::LocalQueue, Outcome::Cancelled);
                    guest.close().await;
                    return Ok(());
                }
                let snapshot = self.owner.shared_snapshot();
                let player = self.player.snapshot().await;
                let restored = self
                    .restored
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|r| (r.position, r.duration));
                let (position, duration) =
                    if snapshot.player_generation == Some(self.player.generation()) {
                        (player.position, player.duration)
                    } else {
                        restored.unwrap_or((0., 0.))
                    };
                let queue = snapshot.queue.map(|q| {
                    let mut q = (*q).clone();
                    q.selected = snapshot.index;
                    q
                });
                *self.multi.backup.lock().unwrap() = Some(Backup {
                    queue,
                    position,
                    duration,
                });
                self.multi.role.store(2, Ordering::Release);
                self.playback.fetch_add(1, Ordering::AcqRel);
                self.playback_changed.notify_waiters();
                trace.event(Stage::LocalStop, Outcome::Started);
                if player.active || player.buffering {
                    let result = self.player.control("stop".into(), None).await;
                    if result.is_err() {
                        trace.fail(Stage::LocalStop, Fault::Io);
                    } else {
                        trace.event(Stage::LocalStop, Outcome::Ready);
                    }
                } else {
                    trace.event(Stage::LocalStop, Outcome::Ready);
                }
                self.owner.clear();
                self.restored.lock().unwrap().take();
                self.play_state(self.owner.playback_generation(),json!({"current":{},"active":false,"paused":true,"position":0,"duration":0,"resolving":false,"buffering":false,"playerStatus":""}));
                self.queue();
            }
            trace.event(Stage::LocalQueue, Outcome::Ready);
            *self.multi.active.lock().unwrap() = Some(Active::Guest(guest.clone()));
            self.multi.patch(json!({"role":"guest","busy":true,"connected":false,"members":[],"invite":"","suspended":false}));
            let mut changes = guest.state.clone();
            let weak = Arc::downgrade(&self);
            let observer=self.runtime.spawn(async move {
                let mut remote_generation=None;
                let mut advancing=false;
                loop {
                    let status=changes.borrow_and_update().clone();
                    let had_error=status.error.is_some();
                    let Some(this)=weak.upgrade() else {break};
                    if this.multi.revision.load(Ordering::Acquire)!=revision {break}
                    if let Some(sample)=&status.sample {
                        if remote_generation!=Some(sample.state.generation) || (advancing && !sample.state.advancing()) {
                            remote_generation=Some(sample.state.generation);
                            this.playback.fetch_add(1,Ordering::AcqRel);
                            this.playback_changed.notify_waiters();
                        }
                    }
                    advancing=status.sample.as_ref().is_some_and(|s|s.state.advancing());
                    *this.multi.latest.lock().unwrap()=status.sample.clone();
                    this.multi.patch(json!({"connected":status.connected,"reconnecting":status.reconnecting,
                        "phase":status.phase,"attempt":status.attempt,"attemptLimit":2,
                        "busy":!status.connected && status.error.is_none(),"host":status.host,"members":status.members,
                        "error":status.error.map(|e|e.message()).unwrap_or(""),"latency":status.latency_ms,
                        "canRetry":matches!(status.error,Some(neisora_multilistening::transport::Error::Network|neisora_multilistening::transport::Error::Timeout|neisora_multilistening::transport::Error::Full)),
                        "route":if status.direct {"direct"} else {"relay"},"upcoming":status.queue}));
                    drop(this);
                    if changes.changed().await.is_err() {
                        if !had_error {
                            if let Some(this)=weak.upgrade() {
                                this.multi.trace.fail(Stage::Worker,Fault::WorkerStopped);
                                this.multi.patch(json!({"busy":false,"connected":false,"error":"Рабочий поток соединения остановился. Перезайди в комнату."}));
                            }
                        }
                        break
                    }
                }
            });
            let weak = Arc::downgrade(&self);
            let worker=self.runtime.spawn(async move {
                let mut timer=tokio::time::interval(Duration::from_millis(250));
                timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut follower=Follower::default();let mut loaded=None;let mut resync=0;
                loop {
                    timer.tick().await;
                    let Some(this)=weak.upgrade() else {break};
                    if this.multi.revision.load(Ordering::Acquire)!=revision {break}
                    let _apply=this.multi.apply.lock().await;
                    if this.multi.revision.load(Ordering::Acquire)!=revision {break}
                    let next=this.multi.resync.load(Ordering::Acquire);
                    if resync!=next {resync=next;loaded=None;}
                    let sample=this.multi.latest.lock().unwrap().clone();
                    if let Some(sample)=sample {follower.accept(sample);}
                    let local=this.player.snapshot().await;
                    if this.multi.suspended.load(Ordering::Acquire) || this.multi.latest.lock().unwrap().is_none() {
                        if local.active && !local.paused {let _=this.player.control("pause".into(),None).await;}
                        continue;
                    }
                    let decision=follower.decide(Instant::now(),loaded,local.position,local.buffering);
                    if decision.load {
                        let Some(sample)=follower.latest().cloned() else {continue};
                        loaded=Some(sample.state.generation);
                        let Some(remote)=sample.state.track.as_ref() else {continue};
                        let Ok(item)=item(remote) else {continue};
                        let intent=this.playback.fetch_add(1,Ordering::AcqRel)+1;
                        this.playback_changed.notify_waiters();
                        let queue=this.single_queue(item,false);
                        if let Some(request)=this.owner.replace(queue) {
                            let result=this.execute_at(QueueAction::Play(Box::new(request)),intent,sample.position(Instant::now())).await;
                            if this.multi.revision.load(Ordering::Acquire)!=revision {break}
                            if this.playback.load(Ordering::Acquire)!=intent {loaded=None;}
                            if result.is_err() {this.multi.patch(json!({"error":"Не удалось загрузить трек комнаты. Нажми «Синхронизировать» для повтора."}));}
                        }
                        continue;
                    }
                    if decision.pause && local.active && !local.paused {
                        let _=this.player.control("pause".into(),None).await;
                    } else if !decision.pause && local.active && local.paused {
                        if this.owner.playback_view().item.as_ref().is_some_and(|i|!this.blocked(i)) {
                            let _=this.player.control("toggle".into(),None).await;
                        }
                    }
                    if let Some(position)=decision.seek {
                        if local.active {let _=this.player.control("seek".into(),Some(position)).await;}
                    }
                }
            });
            // The playback worker exits cooperatively after its load is cancelled;
            // dropping a native initialization future midway is unsafe.
            self.multi
                .workers
                .lock()
                .unwrap()
                .push(observer.abort_handle());
            drop(worker);
        }
        Ok(())
    }
    pub(super) async fn leave_multi(self: Arc<Self>) {
        self.multi.revision.fetch_add(1, Ordering::AcqRel);
        self.multi.changed.notify_waiters();
        self.playback_changed.notify_waiters();
        let _gate = self.multi.gate.lock().await;
        self.clone().leave_multi_inner().await;
    }
    async fn leave_multi_inner(self: Arc<Self>) {
        use neisora_multilistening::trace::{Outcome, Stage};
        self.multi.trace.event(Stage::Closed, Outcome::Started);
        for worker in self.multi.workers.lock().unwrap().drain(..) {
            worker.abort();
        }
        let active = self.multi.active.lock().unwrap().take();
        if self.multi.is_guest() {
            self.playback.fetch_add(1, Ordering::AcqRel);
            self.playback_changed.notify_waiters();
        }
        let _apply = self.multi.apply.lock().await;
        match active {
            Some(Active::Host(host)) => host.close().await,
            Some(Active::Guest(guest)) => guest.close().await,
            None => {}
        }
        if self.multi.is_guest() {
            let _transition = self.transitions.lock().await;
            let _ = self.player.control("stop".into(), None).await;
            let backup = self.multi.backup.lock().unwrap().take();
            self.owner.clear();
            self.restored.lock().unwrap().take();
            self.play_state(self.owner.playback_generation(),json!({"current":{},"active":false,"paused":true,"position":0,"duration":0,"resolving":false,"buffering":false,"playerStatus":""}));
            if let Some(Backup {
                queue: Some(queue),
                position,
                duration,
            }) = backup
            {
                if let Some(request) = self.owner.replace(queue) {
                    let generation = request.generation;
                    *self.restored.lock().unwrap() = Some(storage::ResumePoint {
                        generation,
                        position,
                        duration,
                    });
                    self.now(&request.item, generation);
                    #[cfg(target_os = "linux")]
                    self.media_resume_point(generation, position, duration);
                    self.play_state(generation,json!({"active":false,"paused":true,"position":position,"duration":duration,"resolving":false,"buffering":false,"playerStatus":""}));
                }
            }
            self.queue();
        }
        self.multi.role.store(0, Ordering::Release);
        self.multi.suspended.store(false, Ordering::Release);
        *self.multi.latest.lock().unwrap() = None;
        *self.multi.status.lock().unwrap() = self.multi.preferences.lock().unwrap().idle();
        self.multi.publish();
        state(json!({"multiCopied":false}));
        self.multi.trace.event(Stage::Closed, Outcome::Ready);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_export_excludes_invitation_names_and_addresses() {
        let dir = std::env::temp_dir().join(format!(
            "neisora-multi-diagnostic-fixture-{}",
            std::process::id()
        ));
        let service = Multi::new(&dir);
        *service.status.lock().unwrap() = json!({"role":"guest","connected":true,"route":"direct","latency":42,
            "invite":"neisora://listen/private","host":"Private host","members":[{"id":"1","name":"Private member"}]});
        let diagnostic = service.diagnostics();
        assert_eq!(diagnostic["members"], 1);
        assert_eq!(diagnostic["latencyMs"], 42);
        let text = diagnostic.to_string();
        assert!(
            !text.contains("Private") && !text.contains("neisora://") && !text.contains("invite")
        );
    }
    #[test]
    fn connection_settings_reject_credentials_paths_and_unbounded_lists() {
        let legacy: Preferences =
            serde_json::from_str(r#"{"name":"Name","relays":"https://relay.example/"}"#).unwrap();
        assert!(
            !legacy.allow_relays,
            "old profiles must opt in explicitly too"
        );
        assert!(!legacy.network().allow_relays);
        let valid = Preferences {
            name: "Name".into(),
            relays: "https://relay.example/\nhttps://second.example/".into(),
            ..Default::default()
        };
        assert!(valid.valid());
        for relays in [
            "http://relay.example/",
            "https://user:password@relay.example/",
            "https://relay.example/?secret=1",
            "https://relay.example/path",
        ] {
            assert!(!Preferences {
                name: "Name".into(),
                relays: relays.into(),
                ..Default::default()
            }
            .valid());
        }
        assert!(!Preferences {
            name: "A".repeat(33),
            relays: String::new(),
            ..Default::default()
        }
        .valid());
        assert!(!Preferences {
            name: "Name".into(),
            relays: "https://relay.example/\n".repeat(5),
            ..Default::default()
        }
        .valid());
    }
    #[test]
    fn guest_commands_cover_all_playback_entry_points() {
        for action in [
            "play",
            "enqueue",
            "select",
            "previous",
            "next",
            "seek",
            "toggle",
            "stop",
            "shuffle",
            "repeat-mode",
            "remove-queued",
            "multi-fixture-play",
        ] {
            assert!(changes_playback(action), "{action}");
        }
        for action in [
            "volume",
            "equalizer",
            "home",
            "lyrics",
            "ban-artist",
            "multi-leave",
        ] {
            assert!(!changes_playback(action), "{action}");
        }
    }
}
