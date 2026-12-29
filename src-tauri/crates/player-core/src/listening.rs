//! Account-bound listening reports. Never infer listening from loading a URL.
use crate::{api::Api, player::PlayerState};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot, Notify};

#[derive(Serialize, Deserialize)]
struct Saved {
    enabled: bool,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub state: &'static str,
}
#[derive(Clone)]
struct Identity {
    id: String,
    generation: u64,
    account: u64,
    preference: u64,
    cpn: String,
}
struct Session {
    identity: Identity,
    began: Option<Instant>,
    last: Option<(Instant, f64, bool)>,
    spans: Vec<(f64, f64)>,
    heard: f64,
    pending: f64,
    started: bool,
    position: f64,
}
struct Report {
    identity: Identity,
    spans: Vec<(f64, f64)>,
    final_report: bool,
    elapsed: f64,
    position: f64,
}
enum Message {
    Report(Report),
    Flush(oneshot::Sender<()>),
}
struct Endpoints {
    playback: Url,
    watchtime: Option<Url>,
    version: String,
    client_name: &'static str,
    registered: bool,
    cpn: String,
    account: u64,
    preference: u64,
}

pub struct Listening {
    pub(crate) diagnostics: Arc<crate::diagnostics::Diagnostics>,
    events: crate::player_events::PlayerEvents,
    api: Api,
    path: PathBuf,
    enabled: AtomicBool,
    preference: AtomicU64,
    changed: Notify,
    state: AtomicU8,
    session: Mutex<Option<Session>>,
    tx: mpsc::Sender<Message>,
    rx: std::sync::Mutex<Option<mpsc::Receiver<Message>>>,
    started: AtomicBool,
    save_gate: tokio::sync::Mutex<()>,
}
fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}
fn nonce() -> String {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    // A per-play correlation ID, not a credential or a persistent device ID.
    let raw = format!(
        "{}:{}:{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&Sha1::digest(raw.as_bytes())[..12])
}
impl Session {
    fn new(identity: Identity) -> Self {
        Self {
            identity,
            began: None,
            last: None,
            spans: vec![],
            heard: 0.,
            pending: 0.,
            started: false,
            position: 0.,
        }
    }
    fn observe(&mut self, now: Instant, state: &PlayerState) {
        let position = state.position;
        let playing = state.active && !state.paused && !state.buffering;
        if playing && self.began.is_none() {
            self.began = Some(now);
        }
        if !position.is_finite() || !(0.0..=604800.0).contains(&position) {
            self.last = None;
            return;
        }
        self.position = position;
        if let Some((last, from, was_playing)) = self.last {
            let elapsed = now.saturating_duration_since(last).as_secs_f64();
            let advance = position - from;
            // Volume and device notifications carry the previous time-pos.
            // They cannot shorten the interval between consecutive audio samples.
            if playing && was_playing && advance == 0. && elapsed <= 2.5 {
                return;
            }
            // Native seek events also clear last. The bound rejects missed seek
            // events, backwards jumps and long observer gaps rather than guessing.
            if playing
                && was_playing
                && elapsed <= 2.5
                && advance > 0.
                && advance <= elapsed * 1.25 + 0.1
            {
                if let Some(span) = self
                    .spans
                    .last_mut()
                    .filter(|span| (span.1 - from).abs() < 0.05)
                {
                    span.1 = position;
                } else if self.spans.len() < 32 {
                    self.spans.push((from, position));
                } else {
                    self.last = Some((now, position, playing));
                    return;
                }
                self.heard += advance;
                self.pending += advance;
            }
        }
        self.last = Some((now, position, playing));
    }
    fn take(&mut self, final_report: bool) -> Option<Report> {
        if self.heard < 1. || (self.spans.is_empty() && !(final_report && self.started)) {
            return None;
        }
        if !final_report && self.started && self.pending < 10. && self.spans.len() < 32 {
            return None;
        }
        let report = Report {
            identity: self.identity.clone(),
            spans: std::mem::take(&mut self.spans),
            final_report,
            elapsed: self
                .began
                .map(|t| Instant::now().saturating_duration_since(t).as_secs_f64())
                .unwrap_or(0.),
            position: self.position,
        };
        self.pending = 0.;
        self.started = true;
        Some(report)
    }
}

/// Validate provider-supplied stats endpoints before any credentials are attached.
fn endpoint(raw: &str, path: &str, id: &str) -> Result<Url, String> {
    if raw.len() > 16384 {
        return Err("Неожиданный адрес статистики YouTube".into());
    }
    let mut url = Url::parse(raw).map_err(|_| "Некорректный адрес статистики YouTube")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || url.fragment().is_some()
        || !matches!(
            url.host_str(),
            Some("s.youtube.com" | "www.youtube.com" | "music.youtube.com" | "youtube.com")
        )
        || url.path() != path
        || url.query_pairs().any(|(k, v)| k == "docid" && v != id)
    {
        return Err("Неожиданный адрес статистики YouTube".into());
    }
    url.set_host(Some("music.youtube.com"))
        .map_err(|_| "Некорректный адрес статистики YouTube")?;
    Ok(url)
}
fn stats_url(base: &Url, report: &Report, version: &str, client_name: &str, playback: bool) -> Url {
    let mut url = base.clone();
    const OWNED: &[&str] = &[
        "ver", "c", "cver", "cbrver", "cpn", "st", "et", "cmt", "final", "rt", "rtn",
    ];
    let retained: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !OWNED.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    url.set_query(None);
    let mut q = url.query_pairs_mut();
    q.extend_pairs(retained);
    q.append_pair("ver", "2")
        .append_pair("c", client_name)
        .append_pair("cver", version)
        .append_pair("cbrver", version)
        .append_pair("cpn", &report.identity.cpn)
        .append_pair("rt", &format!("{:.3}", report.elapsed));
    if playback {
        q.append_pair("rtn", "0");
    } else {
        let starts = report
            .spans
            .iter()
            .map(|s| format!("{:.3}", s.0))
            .collect::<Vec<_>>()
            .join(",");
        let ends = report
            .spans
            .iter()
            .map(|s| format!("{:.3}", s.1))
            .collect::<Vec<_>>()
            .join(",");
        let starts = if starts.is_empty() {
            format!("{:.3}", report.position)
        } else {
            starts
        };
        let ends = if ends.is_empty() {
            format!("{:.3}", report.position)
        } else {
            ends
        };
        q.append_pair("st", &starts)
            .append_pair("et", &ends)
            .append_pair("cmt", &format!("{:.3}", report.position))
            .append_pair("final", if report.final_report { "1" } else { "0" });
    }
    drop(q);
    url
}
impl Listening {
    pub fn new(api: Api, events: crate::player_events::PlayerEvents) -> Arc<Self> {
        let path = api.directory.join("listening-sync.json");
        let enabled = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= 8192)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|v| serde_json::from_slice::<Saved>(&v).ok())
            .map(|s| s.enabled)
            .unwrap_or(true);
        let (tx, rx) = mpsc::channel(16);
        Arc::new(Self {
            diagnostics: Arc::default(),
            events,
            api,
            path,
            enabled: AtomicBool::new(enabled),
            preference: AtomicU64::new(0),
            changed: Notify::new(),
            state: AtomicU8::new(0),
            session: Mutex::new(None),
            tx,
            rx: std::sync::Mutex::new(Some(rx)),
            started: AtomicBool::new(false),
            save_gate: tokio::sync::Mutex::new(()),
        })
    }
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let rx = self
            .rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(rx) = rx else { return };
        let worker = Arc::downgrade(self);
        tokio::spawn(async move {
            Self::run(worker, rx).await;
        });
    }
    fn set_state(&self, state: u8) {
        if self.state.swap(state, Ordering::SeqCst) != state {
            self.events
                .publish(crate::player_events::PlayerEvent::ListeningSync(
                    self.status(),
                ));
        }
    }
    pub fn reset_account(&self) {
        self.preference.fetch_add(1, Ordering::SeqCst);
        *self.session.lock().unwrap() = None;
        self.set_state(0);
        self.changed.notify_waiters();
    }
    pub fn status(&self) -> Status {
        Status {
            enabled: self.enabled.load(Ordering::SeqCst),
            state: match self.state.load(Ordering::SeqCst) {
                1 => "sent",
                2 => "failed",
                3 => "unavailable",
                4 => "login",
                5 => "rejected",
                6 => "limited",
                7 => "registered",
                8 => "unconfirmed",
                _ => "waiting",
            },
        }
    }
    pub async fn set_enabled(&self, enabled: bool) -> Result<Status, String> {
        let _guard = self.save_gate.lock().await;
        crate::api::private_write(
            &self.path,
            &serde_json::to_vec(&Saved { enabled })
                .map_err(|_| "Не удалось сохранить настройку")?,
        )
        .map_err(|_| "Не удалось сохранить настройку")?;
        self.preference.fetch_add(1, Ordering::SeqCst);
        self.enabled.store(enabled, Ordering::SeqCst);
        *self.session.lock().unwrap() = None;
        self.set_state(0);
        self.changed.notify_waiters();
        Ok(self.status())
    }
    fn current(&self, identity: &Identity) -> bool {
        self.enabled.load(Ordering::SeqCst)
            && self.preference.load(Ordering::SeqCst) == identity.preference
            && self.api.session_generation() == identity.account
    }
    fn queue(&self, report: Option<Report>) {
        if let Some(report) = report.filter(|r| self.current(&r.identity)) {
            if self.tx.try_send(Message::Report(report)).is_err() {
                self.set_state(2);
            }
        }
    }
    pub fn begin(&self, id: &str, generation: u64) {
        let mut guard = self.session.lock().unwrap();
        let previous = guard.as_mut().and_then(|s| s.take(true));
        *guard = if self.enabled.load(Ordering::SeqCst) && valid_id(id) {
            Some(Session::new(Identity {
                id: id.into(),
                generation,
                account: self.api.session_generation(),
                preference: self.preference.load(Ordering::SeqCst),
                cpn: nonce(),
            }))
        } else {
            None
        };
        self.set_state(0);
        drop(guard);
        self.queue(previous);
    }
    pub fn observe(&self, id: &str, generation: u64, state: &PlayerState) {
        if !self.enabled.load(Ordering::SeqCst) || !valid_id(id) {
            return;
        }
        let mut guard = self.session.lock().unwrap();
        if guard.as_ref().is_some_and(|s| !self.current(&s.identity)) {
            *guard = None;
        }
        if guard.is_none() {
            *guard = Some(Session::new(Identity {
                id: id.into(),
                generation,
                account: self.api.session_generation(),
                preference: self.preference.load(Ordering::SeqCst),
                cpn: nonce(),
            }));
        }
        let report = if let Some(session) = guard
            .as_mut()
            .filter(|s| s.identity.generation == generation && s.identity.id == id)
        {
            session.observe(Instant::now(), state);
            session.take(false)
        } else {
            None
        };
        drop(guard);
        self.queue(report);
    }
    pub fn gap(&self, generation: u64) {
        let mut guard = self.session.lock().unwrap();
        let report = guard
            .as_mut()
            .filter(|s| s.identity.generation == generation)
            .and_then(|s| {
                s.last = None;
                if s.spans.is_empty() {
                    return None;
                }
                s.take(true).map(|mut report| {
                    report.final_report = false;
                    report
                })
            });
        drop(guard);
        self.queue(report);
    }
    pub fn finish(&self, generation: Option<u64>) {
        let mut guard = self.session.lock().unwrap();
        if generation.is_some_and(|g| guard.as_ref().is_some_and(|s| s.identity.generation != g)) {
            return;
        }
        let report = guard.take().and_then(|mut s| s.take(true));
        drop(guard);
        self.queue(report);
    }
    pub async fn flush(&self) {
        self.finish(None);
        let (done, wait) = oneshot::channel();
        let _ = tokio::time::timeout(Duration::from_millis(750), async {
            if self.tx.send(Message::Flush(done)).await.is_ok() {
                let _ = wait.await;
            }
        })
        .await;
    }
    async fn preference_changed(&self, expected: u64) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.preference.load(Ordering::SeqCst) != expected {
                return;
            }
            changed.await;
        }
    }
    async fn run(weak: Weak<Self>, mut rx: mpsc::Receiver<Message>) {
        let Ok(client) = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(crate::api::UA)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .build()
        else {
            return;
        };
        let mut cache: VecDeque<Endpoints> = VecDeque::new();
        while let Some(message) = rx.recv().await {
            let report = match message {
                Message::Report(report) => report,
                Message::Flush(done) => {
                    let _ = done.send(());
                    continue;
                }
            };
            let Some(this) = weak.upgrade() else {
                break;
            };
            if !this.api.authenticated().await {
                this.set_state(0);
                continue;
            }
            cache.retain(|e| {
                e.account == this.api.session_generation()
                    && e.preference == this.preference.load(Ordering::SeqCst)
            });
            if !this.current(&report.identity) {
                continue;
            }
            let job = this.deliver(&client, &mut cache, &report);
            let result = tokio::select! {v=job=>Some(v),_=this.api.session_changed(report.identity.account)=>None,_=this.preference_changed(report.identity.preference)=>None};
            if let Some(result) = result {
                if this.current(&report.identity) {
                    use crate::diagnostics::{Outcome, Stage};
                    this.diagnostics.record(
                        Stage::Listening,
                        if result.is_ok() {
                            Outcome::Ready
                        } else {
                            Outcome::Failed
                        },
                        result.as_ref().err().map(String::as_str),
                    );
                    let active = this.session.lock().unwrap();
                    if active
                        .as_ref()
                        .is_some_and(|s| s.identity.cpn == report.identity.cpn)
                        && this.current(&report.identity)
                    {
                        this.set_state(match result.as_ref().err().map(String::as_str) {
                            None if cache
                                .iter()
                                .any(|e| e.cpn == report.identity.cpn && e.watchtime.is_none()) =>
                            {
                                7
                            }
                            None => 1,
                            Some("YouTube не вернул учёт прослушивания") => {
                                3
                            }
                            Some("Нужен повторный вход в YouTube") => 4,
                            Some("YouTube отклонил учёт прослушивания") => {
                                5
                            }
                            Some("Лимит запросов YouTube") => 6,
                            Some("YouTube не подтвердил отчёт") => 8,
                            _ => 2,
                        });
                    }
                }
            }
            if report.final_report {
                cache.retain(|e| e.cpn != report.identity.cpn);
            }
        }
    }
    async fn deliver(
        &self,
        client: &reqwest::Client,
        cache: &mut VecDeque<Endpoints>,
        report: &Report,
    ) -> Result<(), String> {
        let key = &report.identity;
        if !cache
            .iter()
            .any(|e| e.cpn == key.cpn && e.account == key.account && e.preference == key.preference)
        {
            let (value, version, client_name) =
                self.api.listening_player(&key.id, key.account).await?;
            let get = |name: &str, path: &str| {
                endpoint(
                    value["playbackTracking"][name]["baseUrl"]
                        .as_str()
                        .ok_or("YouTube не вернул учёт прослушивания")?,
                    path,
                    &key.id,
                )
            };
            let endpoints = Endpoints {
                playback: get("videostatsPlaybackUrl", "/api/stats/playback")?,
                watchtime: match value["playbackTracking"]["videostatsWatchtimeUrl"]["baseUrl"]
                    .as_str()
                {
                    None | Some("") => None,
                    Some(_) => Some(get("videostatsWatchtimeUrl", "/api/stats/watchtime")?),
                },
                version,
                client_name,
                registered: false,
                cpn: key.cpn.clone(),
                account: key.account,
                preference: key.preference,
            };
            if cache.len() >= 4 {
                cache.pop_front();
            }
            cache.push_back(endpoints);
        }
        let endpoints = cache
            .iter_mut()
            .find(|e| e.cpn == key.cpn)
            .ok_or("Нет текущей сессии прослушивания")?;
        if !self.current(key) {
            return Err("Сессия прослушивания изменилась".into());
        }
        if !endpoints.registered {
            self.api
                .listening_stats(
                    client,
                    stats_url(
                        &endpoints.playback,
                        report,
                        &endpoints.version,
                        endpoints.client_name,
                        true,
                    ),
                    key.account,
                )
                .await?;
            endpoints.registered = true;
        }
        if !self.current(key) {
            return Err("Сессия прослушивания изменилась".into());
        }
        let Some(watchtime) = &endpoints.watchtime else {
            return Ok(());
        };
        self.api
            .listening_stats(
                client,
                stats_url(
                    watchtime,
                    report,
                    &endpoints.version,
                    endpoints.client_name,
                    false,
                ),
                key.account,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn identity() -> Identity {
        Identity {
            id: "abcdefghijk".into(),
            generation: 1,
            account: 0,
            preference: 0,
            cpn: nonce(),
        }
    }
    fn state(position: f64) -> PlayerState {
        PlayerState {
            position,
            duration: 300.,
            paused: false,
            volume: 70.,
            buffering: false,
            active: true,
        }
    }
    fn sample(session: &mut Session, at: Instant, from: f64, to: f64) {
        session.observe(at, &state(from));
        session.observe(at + Duration::from_secs_f64(to - from), &state(to));
    }
    #[test]
    fn only_real_progress_counts_and_first_report_is_not_a_full_track() {
        let mut s = Session::new(identity());
        let t = Instant::now();
        s.observe(t, &state(0.));
        assert!(s.take(false).is_none());
        s.observe(t + Duration::from_secs(1), &state(1.));
        let report = s.take(false).unwrap();
        assert_eq!(report.spans, vec![(0., 1.)]);
        assert!(!report.final_report);
        assert_eq!(report.position, 1.);
        for second in 2..=10 {
            s.observe(t + Duration::from_secs(second), &state(second as f64));
            assert!(s.take(false).is_none());
        }
        s.observe(t + Duration::from_secs(11), &state(11.));
        assert_eq!(s.take(false).unwrap().spans, vec![(1., 11.)]);
        let final_report = s.take(true).unwrap();
        assert!(final_report.final_report && final_report.spans.is_empty());
    }
    #[test]
    fn unchanged_position_notifications_do_not_erase_progress() {
        let mut s = Session::new(identity());
        let t = Instant::now();
        s.observe(t, &state(0.));
        s.observe(t + Duration::from_millis(980), &state(0.));
        s.observe(t + Duration::from_secs(1), &state(1.));
        assert_eq!(s.take(false).unwrap().spans, vec![(0., 1.)]);
    }
    #[test]
    fn pause_buffering_idle_and_seek_do_not_invent_listening() {
        let mut s = Session::new(identity());
        let t = Instant::now();
        sample(&mut s, t, 0., 1.);
        s.take(false);
        let mut paused = state(20.);
        paused.paused = true;
        s.observe(t + Duration::from_secs(2), &paused);
        s.observe(t + Duration::from_secs(60), &paused);
        let mut buffering = state(40.);
        buffering.buffering = true;
        s.observe(t + Duration::from_secs(61), &buffering);
        s.observe(t + Duration::from_secs(62), &state(120.)); // seek across a gap
        s.observe(t + Duration::from_secs(63), &state(121.));
        s.observe(t + Duration::from_secs(64), &state(10.)); // seek backwards
        s.observe(t + Duration::from_secs(65), &state(11.));
        let mut idle = state(200.);
        idle.active = false;
        s.observe(t + Duration::from_secs(66), &idle);
        assert_eq!(s.take(true).unwrap().spans, vec![(120., 121.), (10., 11.)]);
    }
    #[test]
    fn restored_position_is_a_start_position_not_heard_time() {
        let mut s = Session::new(identity());
        let t = Instant::now();
        s.observe(t, &state(200.));
        assert!(s.take(true).is_none());
        s.observe(t + Duration::from_secs(1), &state(201.));
        assert_eq!(s.take(true).unwrap().spans, vec![(200., 201.)]);
    }
    #[test]
    fn endpoints_cannot_redirect_account_credentials_or_change_track() {
        for raw in [
            "http://music.youtube.com/api/stats/playback",
            "https://music.youtube.com.evil.org/api/stats/playback",
            "https://evil.org/api/stats/playback",
            "https://user:pass@music.youtube.com/api/stats/playback",
            "https://music.youtube.com:444/api/stats/playback",
            "https://music.youtube.com/api/stats/watchtime",
            "https://music.youtube.com/api/stats/playback#private",
            "https://music.youtube.com/api/stats/playback?docid=anotherSong",
        ] {
            assert!(
                endpoint(raw, "/api/stats/playback", "abcdefghijk").is_err(),
                "{raw}"
            );
        }
        let url = endpoint(
            "https://s.youtube.com/api/stats/playback?docid=abcdefghijk&ei=server-context",
            "/api/stats/playback",
            "abcdefghijk",
        )
        .unwrap();
        assert_eq!(url.host_str(), Some("music.youtube.com"));
        assert!(url.query().unwrap().contains("ei=server-context"));
    }
    #[test]
    fn report_uses_actual_intervals_same_nonce_and_zero_length_final_marker() {
        let base=endpoint("https://s.youtube.com/api/stats/watchtime?docid=abcdefghijk&ei=server&st=0&et=300&cpn=old","/api/stats/watchtime","abcdefghijk").unwrap();
        let mut report = Report {
            identity: identity(),
            spans: vec![(0., 2.), (100., 103.)],
            final_report: false,
            elapsed: 5.,
            position: 103.,
        };
        let pairs = stats_url(&base, &report, "1.20261020", "WEB_REMIX", false)
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(pairs["st"], "0.000,100.000");
        assert_eq!(pairs["et"], "2.000,103.000");
        assert_eq!(pairs["final"], "0");
        assert_eq!(pairs["cpn"], report.identity.cpn);
        assert_eq!(pairs["ei"], "server");
        report.spans.clear();
        report.final_report = true;
        let url = stats_url(&base, &report, "1.20261020", "WEB_REMIX", false);
        let pairs = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(pairs["st"], "103.000");
        assert_eq!(pairs["et"], "103.000");
        assert_eq!(pairs["final"], "1");
        assert_ne!(identity().cpn, report.identity.cpn);
    }
    #[tokio::test]
    async fn preference_privacy_account_changes_and_local_files_are_respected() {
        let directory =
            std::env::temp_dir().join(format!("neisora-listening-test-{}", std::process::id()));
        let api = Api::new(directory.clone()).unwrap();
        let sync = Listening::new(api.clone(), crate::player_events::PlayerEvents::new());
        sync.start();
        sync.begin("abcdefghijk", 1);
        let key = sync
            .session
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .identity
            .clone();
        assert!(sync.current(&key));
        sync.set_enabled(false).await.unwrap();
        assert!(!sync.current(&key));
        assert!(sync.session.lock().unwrap().is_none());
        let reloaded = Listening::new(api.clone(), crate::player_events::PlayerEvents::new());
        assert!(!reloaded.status().enabled);
        drop(reloaded);
        sync.set_enabled(true).await.unwrap();
        sync.begin("local:private-path", 2);
        assert!(sync.session.lock().unwrap().is_none());
        sync.begin("abcdefghijk", 3);
        let key = sync
            .session
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .identity
            .clone();
        api.logout().await.unwrap();
        assert!(!sync.current(&key));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(directory.join("listening-sync.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let weak = Arc::downgrade(&sync);
        drop(sync);
        assert!(
            weak.upgrade().is_none(),
            "network worker must not retain the service forever"
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "requires the isolated local TLS fixture: tools/listening_https_check.py"]
    async fn https_contract_uses_account_context_actual_intervals_and_no_redirects() {
        let directory = PathBuf::from(
            std::env::var("NEISORA_LISTENING_TLS_FIXTURE").expect("run the local HTTPS fixture"),
        );
        assert!(
            directory.starts_with("/tmp")
                && directory
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("neisora-listening-https-")
        );
        let port = std::env::var("NEISORA_LISTENING_TLS_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(3))
            .resolve("music.youtube.com", ([127, 0, 0, 1], port).into())
            .add_root_certificate(
                reqwest::Certificate::from_pem(&std::fs::read(directory.join("cert.pem")).unwrap())
                    .unwrap(),
            )
            .build()
            .unwrap();
        let mut api = Api::new(directory.join("profile")).unwrap();
        api.client = client.clone();
        api.save_cookies_if_current(
            ".youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tsynthetic-fixture-only\n",
            0,
        )
        .await
        .unwrap();
        let sync = Listening::new(api.clone(), crate::player_events::PlayerEvents::new());
        let mut key = identity();
        key.account = api.session_generation();
        let mut cache = VecDeque::new();
        let mut report = Report {
            identity: key.clone(),
            spans: vec![(0., 1.25)],
            final_report: false,
            elapsed: 5.,
            position: 1.25,
        };
        sync.deliver(&client, &mut cache, &report).await.unwrap();
        report.spans = vec![(100., 103.)];
        report.position = 103.;
        report.final_report = true;
        sync.deliver(&client, &mut cache, &report).await.unwrap();
        let history = api.recent_music(key.account).await.unwrap();
        let row = &history.sections[0].items[0];
        assert_eq!(row.id, "abcdefghijk");
        let catalog = neisora_core::catalog::Cache::default();
        for _ in 0..2 {
            let recording = catalog.preview(&api, row, key.account).await.unwrap();
            assert_eq!(
                recording.image,
                "https://lh3.googleusercontent.com/fixture=w800-h800"
            );
        }
        assert_eq!(
            api.listening_stats(
                &client,
                Url::parse("https://music.youtube.com/api/stats/playback?ambiguous=1").unwrap(),
                key.account
            )
            .await
            .unwrap_err(),
            "YouTube не подтвердил отчёт"
        );
        let records: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(directory.join("requests.json")).unwrap())
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|r| r["path"] == "/youtubei/v1/player")
                .count(),
            2
        );
        assert_eq!(
            records
                .iter()
                .filter(|r| r["path"] == "/api/stats/playback" && r["query"]["ambiguous"].is_null())
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|r| r["path"] == "/youtubei/v1/search")
                .count(),
            1
        );
        let times: Vec<_> = records
            .iter()
            .filter(|r| r["path"] == "/api/stats/watchtime")
            .collect();
        assert_eq!(times.len(), 2);
        assert_eq!(times[0]["query"]["c"][0], "ANDROID_MUSIC");
        assert_eq!(times[0]["query"]["st"][0], "0.000");
        assert_eq!(times[0]["query"]["et"][0], "1.250");
        assert_eq!(times[1]["query"]["st"][0], "100.000");
        assert_eq!(times[1]["query"]["et"][0], "103.000");
        assert_eq!(times[1]["query"]["cpn"][0], key.cpn);
        assert_eq!(times[1]["query"]["final"][0], "1");
        assert!(records
            .iter()
            .filter(|r| r["path"].as_str().unwrap().starts_with("/api/stats/"))
            .all(|r| r["authenticated"] == true));
        report.identity.id = "partial0001".into();
        report.identity.cpn = nonce();
        sync.deliver(&client, &mut cache, &report).await.unwrap();
        sync.deliver(&client, &mut cache, &report).await.unwrap();
        let partial: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(directory.join("requests.json")).unwrap())
                .unwrap();
        assert_eq!(partial.len(), records.len() + 2);
        assert_eq!(partial.last().unwrap()["path"], "/api/stats/playback");
        assert_eq!(partial.last().unwrap()["query"]["docid"][0], "partial0001");
        let redirect =
            Url::parse("https://music.youtube.com/api/stats/watchtime?test_redirect=1").unwrap();
        assert!(api
            .listening_stats(&client, redirect, key.account)
            .await
            .is_err());
        let before: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(directory.join("requests.json")).unwrap())
                .unwrap();
        assert_eq!(
            before.len(),
            partial.len() + 1,
            "redirect must not be followed"
        );
        api.logout().await.unwrap();
        assert!(!sync.current(&key));
        assert!(api
            .listening_stats(
                &client,
                Url::parse("https://music.youtube.com/api/stats/watchtime").unwrap(),
                key.account
            )
            .await
            .is_err());
        assert!(api
            .listening_stats(
                &client,
                Url::parse("https://example.invalid/api/stats/watchtime").unwrap(),
                key.account
            )
            .await
            .is_err());
        let after: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(directory.join("requests.json")).unwrap())
                .unwrap();
        assert_eq!(before, after);
        println!("Local HTTPS: authenticated player context, one start per listen, exact heard spans, redirect refusal and logout cancellation PASS");
    }
}
