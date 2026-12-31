use crate::{
    protocol::*,
    sync::Sample,
    trace::{Detail, Fault, Outcome, Stage, Trace},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use iroh::{
    endpoint::{presets, Connection, QuicTransportConfig, VarInt},
    Endpoint, EndpointAddr, RelayMode, RelayProtocolVersion, Watcher,
};
use n0_error::StackError;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
    task::{JoinHandle, JoinSet},
    time::timeout,
};

const ALPN: &[u8] = b"neisora/multilistening/1";
const INVITE_PREFIX: &str = "neisora://listen/";
const ENDED: u32 = 7;
const REMOVED: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Network,
    Relay,
    Timeout,
    Invitation,
    Protocol,
    Full,
    Removed,
    Ended,
}
impl Error {
    pub fn fault(self) -> Fault {
        match self {
            Self::Network => Fault::Connection,
            Self::Relay => Fault::NoRelay,
            Self::Timeout => Fault::Timeout,
            Self::Invitation => Fault::Authentication,
            Self::Protocol => Fault::Protocol,
            Self::Full => Fault::RoomFull,
            Self::Removed => Fault::Removed,
            Self::Ended => Fault::Closed,
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Relay => "Не удалось подключиться к ретранслятору. Комната не создана. Проверь журнал соединения.",
            Self::Network => "Не удалось подключиться к комнате. Проверь интернет и приглашение.",
            Self::Timeout => "Комната не ответила вовремя. Попробуй подключиться ещё раз.",
            Self::Invitation => "Приглашение недействительно или больше не работает.",
            Self::Protocol => {
                "Версии MultiListening несовместимы или получены некорректные данные."
            }
            Self::Full => "В комнате уже восемь слушателей.",
            Self::Removed => "Ведущий отключил тебя от комнаты.",
            Self::Ended => "Ведущий закрыл комнату.",
        }
    }
}
type Result<T> = std::result::Result<T, Error>;

/// No address discovery service is needed: the invitation carries the endpoint
/// key, relay addresses and direct candidates. Keys and capabilities are fresh
/// for every room and never saved to the application profile.
#[derive(Clone, Default)]
pub struct Network {
    pub trace: Trace,
    pub allow_relays: bool,
    pub relays: Vec<String>,
    #[cfg(any(test, feature = "test-utils"))]
    pub loopback: bool,
    #[cfg(any(test, feature = "test-utils"))]
    pub relay_only: bool,
}
impl Network {
    pub fn validate(&self) -> Result<()> {
        if self.relays.len() > 4 {
            return Err(Error::Protocol);
        }
        for relay in &self.relays {
            let url = url::Url::parse(relay).map_err(|_| Error::Protocol)?;
            if !relay_valid(&url) {
                return Err(Error::Protocol);
            }
        }
        Ok(())
    }
    async fn bind(&self) -> Result<Endpoint> {
        self.trace.event(Stage::Bind, Outcome::Started);
        self.validate()
            .inspect_err(|_| self.trace.fail(Stage::Settings, Fault::InvalidSettings))?;
        let mut b = Endpoint::builder(presets::Minimal)
            .alpns(vec![ALPN.to_vec()])
            .transport_config(
                QuicTransportConfig::builder()
                    .max_concurrent_bidi_streams(1u32.into())
                    .max_concurrent_uni_streams(0u32.into())
                    .stream_receive_window(VarInt::from_u32(MAX_FRAME as u32 * 2))
                    .receive_window(VarInt::from_u32(MAX_FRAME as u32 * 4))
                    .send_window(MAX_FRAME as u64 * 4)
                    .datagram_receive_buffer_size(None)
                    .max_idle_timeout(Some(VarInt::from_u32(12000).into()))
                    .build(),
            )
            .min_relay_protocol_version(RelayProtocolVersion::V3);
        #[cfg(any(test, feature = "test-utils"))]
        if self.loopback {
            return b
                .bind_addr("127.0.0.1:0")
                .map_err(|_| Error::Network)?
                .bind_addr("[::1]:0")
                .map_err(|_| Error::Network)?
                .bind()
                .await
                .map_err(|_| Error::Network);
        }
        let mode = if !self.allow_relays {
            RelayMode::Disabled
        } else if self.relays.is_empty() {
            RelayMode::Default
        } else {
            if self.relays.len() > 4 {
                return Err(Error::Protocol);
            }
            let urls: Vec<_> = self
                .relays
                .iter()
                .map(|s| {
                    let u = url::Url::parse(s).map_err(|_| Error::Protocol)?;
                    if !relay_valid(&u) {
                        return Err(Error::Protocol);
                    }
                    s.parse().map_err(|_| Error::Protocol)
                })
                .collect::<Result<_>>()?;
            RelayMode::custom(urls)
        };
        b = b.relay_mode(mode);
        #[cfg(any(test, feature = "test-utils"))]
        if self.relay_only && self.allow_relays {
            b = b.clear_ip_transports();
        }
        match timeout(Duration::from_secs(12), b.bind()).await {
            Err(_) => {
                self.trace.fail(Stage::Bind, Fault::Timeout);
                Err(Error::Timeout)
            }
            Ok(Err(error)) => {
                self.trace.error(Stage::Bind, &error);
                Err(Error::Network)
            }
            Ok(Ok(endpoint)) => {
                self.trace.event(Stage::Bind, Outcome::Ready);
                Ok(endpoint)
            }
        }
    }
}
fn relay_valid(u: &url::Url) -> bool {
    u.scheme() == "https"
        && u.host_str().is_some()
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none()
        && u.path() == "/"
        && u.as_str().len() <= 512
}
fn direct_address(address: EndpointAddr) -> EndpointAddr {
    let mut direct = EndpointAddr::new(address.id);
    for ip in address.ip_addrs() {
        direct = direct.with_ip_addr(*ip);
    }
    direct
}
fn relay_address(address: EndpointAddr) -> EndpointAddr {
    let mut relay = EndpointAddr::new(address.id);
    for url in address.relay_urls() {
        relay = relay.with_relay_url(url.clone());
    }
    relay
}
fn bounded_address(address: EndpointAddr) -> EndpointAddr {
    let mut out = EndpointAddr::new(address.id);
    for relay in address.relay_urls().take(4) {
        out = out.with_relay_url(relay.clone());
    }
    for ip in address
        .ip_addrs()
        .filter(|a| !a.ip().is_unspecified() && !a.ip().is_multicast() && a.port() != 0)
        .take(12)
    {
        out = out.with_ip_addr(*ip);
    }
    out
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    version: u16,
    address: EndpointAddr,
    token: String,
}
impl Invitation {
    pub fn parse(raw: &str) -> Result<Self> {
        Self::parse_traced(raw, &Trace::default())
    }
    pub fn parse_traced(raw: &str, trace: &Trace) -> Result<Self> {
        trace.record(
            Stage::Invitation,
            Outcome::Started,
            Detail {
                value: Some(raw.len() as u64),
                ..Default::default()
            },
        );
        let encoded = raw.trim().strip_prefix(INVITE_PREFIX).ok_or_else(|| {
            trace.fail(Stage::Invitation, Fault::InvitePrefix);
            Error::Invitation
        })?;
        if encoded.len() > 8192 {
            trace.fail(Stage::Invitation, Fault::InviteSize);
            return Err(Error::Invitation);
        }
        let bytes = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| {
            trace.fail(Stage::Invitation, Fault::InviteEncoding);
            Error::Invitation
        })?;
        let this: Self = serde_json::from_slice(&bytes).map_err(|_| {
            trace.fail(Stage::Invitation, Fault::InviteSchema);
            Error::Invitation
        })?;
        if this.version != VERSION {
            trace.fail(Stage::Invitation, Fault::InviteVersion);
            return Err(Error::Invitation);
        }
        if URL_SAFE_NO_PAD
            .decode(&this.token)
            .map_or(true, |t| t.len() != 32)
            || this.address.addrs.is_empty()
            || this.address.addrs.len() > 16
            || this.address.relay_urls().any(|u| !relay_valid(u))
            || this
                .address
                .ip_addrs()
                .any(|a| a.port() == 0 || a.ip().is_unspecified() || a.ip().is_multicast())
        {
            trace.fail(Stage::Invitation, Fault::InviteAddress);
            return Err(Error::Invitation);
        }
        trace.record(
            Stage::Invitation,
            Outcome::Ready,
            Detail {
                relay_count: Some(this.address.relay_urls().count() as u16),
                direct_addresses: Some(this.address.ip_addrs().count() as u16),
                ..Default::default()
            },
        );
        Ok(this)
    }
    pub fn encode(&self) -> Result<String> {
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Protocol)?;
        Ok(format!("{INVITE_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
    }
}
async fn write<W: AsyncWrite + Unpin, T: Serialize>(writer: &mut W, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Protocol)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(Error::Protocol);
    }
    timeout(Duration::from_secs(3), async {
        writer
            .write_u32(bytes.len() as u32)
            .await
            .map_err(|_| Error::Network)?;
        writer.write_all(&bytes).await.map_err(|_| Error::Network)?;
        writer.flush().await.map_err(|_| Error::Network)
    })
    .await
    .map_err(|_| Error::Timeout)?
}
#[cfg(test)]
async fn read<R: AsyncRead + Unpin, T: DeserializeOwned>(reader: &mut R) -> Result<T> {
    read_traced(reader, None).await
}
async fn read_traced<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    trace: Option<&Trace>,
) -> Result<T> {
    let size = reader.read_u32().await.map_err(|_| Error::Network)? as usize;
    if size == 0 || size > MAX_FRAME {
        if let Some(trace) = trace {
            trace.record(
                Stage::Frame,
                Outcome::Failed,
                Detail {
                    fault: Some(Fault::FrameSize),
                    value: Some(size as u64),
                    ..Default::default()
                },
            );
        }
        return Err(Error::Protocol);
    }
    let mut bytes = vec![0; size];
    reader
        .read_exact(&mut bytes)
        .await
        .map_err(|_| Error::Network)?;
    serde_json::from_slice(&bytes).map_err(|_| {
        if let Some(trace) = trace {
            trace.fail(Stage::Frame, Fault::Protocol);
        }
        Error::Protocol
    })
}
struct RelayMonitor(JoinHandle<()>);
impl Drop for RelayMonitor {
    fn drop(&mut self) {
        self.0.abort();
    }
}
fn relay_monitor(endpoint: Endpoint, trace: Trace) -> RelayMonitor {
    RelayMonitor(tokio::spawn(async move {
        let mut watcher = endpoint.home_relay_status();
        loop {
            let statuses = watcher.get();
            let connected = statuses.iter().filter(|s| s.is_connected()).count();
            trace.record(
                Stage::Relay,
                if connected > 0 {
                    Outcome::Ready
                } else {
                    Outcome::Waiting
                },
                Detail {
                    relay_count: Some(statuses.len() as u16),
                    connected_relays: Some(connected as u16),
                    ..Default::default()
                },
            );
            for (slot, status) in statuses.iter().enumerate() {
                let mut detail = if status.auth_denied_reason().is_some() {
                    Some(Detail::fault(Fault::RelayAuth))
                } else if status.is_protocol_incompatible() {
                    Some(Detail::fault(Fault::RelayProtocol))
                } else {
                    status
                        .last_error()
                        .map(|error| Detail::error(error.as_std()))
                };
                if let Some(detail) = detail.as_mut() {
                    detail.relay_slot = Some(slot.min(255) as u8);
                    trace.record(Stage::Relay, Outcome::Failed, detail.clone());
                }
            }
            tokio::select! {
                _=endpoint.closed()=>break,
                changed=watcher.updated()=>if changed.is_err(){break},
            }
        }
    }))
}
#[derive(Clone)]
struct Stamped {
    state: Snapshot,
    at: Instant,
}
struct HostData {
    trace: Trace,
    sample: watch::Sender<Stamped>,
    queue: watch::Sender<(u64, Vec<Track>)>,
    members: watch::Sender<Vec<Member>>,
    connections: Mutex<HashMap<String, Connection>>,
    sequence: AtomicU64,
    member_sequence: AtomicU64,
    token: String,
    name: String,
}
impl HostData {
    fn sync(&self, nonce: Option<u64>) -> ServerMessage {
        let sample = self.sample.borrow().clone();
        let age_ms = if sample.state.advancing() {
            sample.at.elapsed().as_millis().min(30000) as u64
        } else {
            0
        };
        let mut state = sample.state;
        state.sequence = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        ServerMessage::Sync {
            nonce,
            state,
            age_ms,
        }
    }
}
struct Presence {
    data: Arc<HostData>,
    id: String,
}
impl Drop for Presence {
    fn drop(&mut self) {
        self.data.connections.lock().unwrap().remove(&self.id);
        self.data
            .members
            .send_modify(|members| members.retain(|m| m.id != self.id));
    }
}
pub struct Host {
    _relay_monitor: Option<RelayMonitor>,
    endpoint: Endpoint,
    data: Arc<HostData>,
    invitation: Invitation,
    task: JoinHandle<()>,
}
impl Host {
    pub async fn create(network: &Network, name: String, initial: Snapshot) -> Result<Self> {
        if !text_valid(&name, 32) || name.trim().is_empty() || !initial.valid() {
            return Err(Error::Protocol);
        }
        let endpoint = network.bind().await?;
        let relay_monitor = network
            .allow_relays
            .then(|| relay_monitor(endpoint.clone(), network.trace.clone()));
        // Direct rooms must not depend on relay availability. Wait only for local
        // interface discovery; optional relays continue connecting in the background.
        let mut addresses = endpoint.watch_addr();
        let _ = timeout(Duration::from_secs(3), async {
            while addresses.get().ip_addrs().next().is_none() {
                addresses.updated().await.ok()?;
            }
            Some(())
        })
        .await;
        let mut token = [0; 32];
        getrandom::fill(&mut token).map_err(|_| Error::Network)?;
        let invitation = Invitation {
            version: VERSION,
            address: bounded_address(endpoint.addr()),
            token: URL_SAFE_NO_PAD.encode(token),
        };
        network.trace.record(
            Stage::InviteReady,
            Outcome::Ready,
            Detail {
                value: invitation.encode().ok().map(|s| s.len() as u64),
                relay_count: Some(invitation.address.relay_urls().count() as u16),
                direct_addresses: Some(invitation.address.ip_addrs().count() as u16),
                ..Default::default()
            },
        );
        let data = Arc::new(HostData {
            trace: network.trace.clone(),
            sample: watch::channel(Stamped {
                state: initial,
                at: Instant::now(),
            })
            .0,
            queue: watch::channel((0, vec![])).0,
            members: watch::channel(vec![]).0,
            connections: Mutex::default(),
            sequence: AtomicU64::new(0),
            member_sequence: AtomicU64::new(0),
            token: invitation.token.clone(),
            name,
        });
        let ep = endpoint.clone();
        let shared = data.clone();
        let task = tokio::spawn(async move {
            let permits = Arc::new(tokio::sync::Semaphore::new(MAX_GUESTS + 4));
            let mut tasks = JoinSet::new();
            loop {
                tokio::select! {
                    incoming=ep.accept()=> {
                        let Some(incoming)=incoming else {break};
                        let Ok(permit)=permits.clone().try_acquire_owned() else {incoming.refuse();continue};
                        let d=shared.clone();
                        tasks.spawn(async move {
                            let _permit=permit;
                            d.trace.event(Stage::Accept,Outcome::Started);
                            match timeout(Duration::from_secs(6),incoming).await {
                                Ok(Ok(conn))=>{
                                    d.trace.event(Stage::Accept,Outcome::Ready);
                                    let result=serve(conn.clone(),d.clone()).await;
                                    if let Err(error)=result {
                                        let graceful=matches!(conn.close_reason(),Some(iroh::endpoint::ConnectionError::LocallyClosed))
                                            || matches!(conn.close_reason(),Some(iroh::endpoint::ConnectionError::ApplicationClosed(ref reason)) if reason.error_code==0u32.into());
                                        if graceful {d.trace.event(Stage::Closed,Outcome::Ready);}
                                        else {d.trace.fail(Stage::Stream,error.fault());conn.close(1u32.into(),b"closed");}
                                    }
                                }
                                Ok(Err(error))=>d.trace.error(Stage::Accept,&error),
                                Err(_)=>d.trace.fail(Stage::Accept,Fault::Timeout),
                            }
                        });
                    }
                    result=tasks.join_next(),if !tasks.is_empty()=>{
                        if matches!(result,Some(Err(ref error)) if error.is_panic()) {shared.trace.fail(Stage::Worker,Fault::WorkerStopped);}
                    }
                }
            }
        });
        Ok(Self {
            _relay_monitor: relay_monitor,
            endpoint,
            data,
            invitation,
            task,
        })
    }
    pub fn invitation(&self) -> Result<String> {
        let mut invite = self.invitation.clone();
        invite.address = bounded_address(self.endpoint.addr());
        invite.encode()
    }
    pub fn has_relay(&self) -> bool {
        self.endpoint.addr().relay_urls().next().is_some()
    }
    pub fn members(&self) -> watch::Receiver<Vec<Member>> {
        self.data.members.subscribe()
    }
    pub fn publish(&self, state: Snapshot) {
        if state.valid() {
            self.data.sample.send_if_modified(|old| {
                if old.state == state {
                    false
                } else {
                    *old = Stamped {
                        state,
                        at: Instant::now(),
                    };
                    true
                }
            });
        }
    }
    pub fn queue(&self, revision: u64, tracks: Vec<Track>) {
        if tracks.len() <= MAX_QUEUE && tracks.iter().all(Track::valid) {
            self.data.queue.send_if_modified(|old| {
                if old.0 == revision && old.1 == tracks {
                    false
                } else {
                    *old = (revision, tracks);
                    true
                }
            });
        }
    }
    pub fn remove(&self, id: &str) {
        if let Some(conn) = self.data.connections.lock().unwrap().get(id) {
            conn.close(REMOVED.into(), b"removed");
        }
    }
    #[cfg(feature = "test-utils")]
    pub fn disconnect_fixture(&self) {
        for conn in self.data.connections.lock().unwrap().values() {
            conn.close(0u32.into(), b"fixture network loss");
        }
    }
    pub async fn close(&self) {
        for conn in self.data.connections.lock().unwrap().values() {
            conn.close(ENDED.into(), b"room ended");
        }
        self.endpoint.close().await;
        self.task.abort();
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(conn: Connection, data: Arc<HostData>) -> Result<()> {
    data.trace.event(Stage::Hello, Outcome::Started);
    let (mut send, mut recv) = timeout(Duration::from_secs(5), conn.accept_bi())
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Network)?;
    let hello: ClientMessage = timeout(
        Duration::from_secs(5),
        read_traced(&mut recv, Some(&data.trace)),
    )
    .await
    .map_err(|_| Error::Timeout)??;
    let (version, token, name) = match hello {
        ClientMessage::Hello {
            version,
            token,
            name,
        } => (version, token, name),
        _ => return Err(Error::Protocol),
    };
    let rejection = if version != VERSION {
        Some(Rejection::Version)
    } else if !bool::from(token.as_bytes().ct_eq(data.token.as_bytes()))
        || !text_valid(&name, 32)
        || name.trim().is_empty()
    {
        Some(Rejection::Invitation)
    } else {
        None
    };
    if let Some(reason) = rejection {
        data.trace.fail(Stage::Hello, rejected(reason).fault());
        write(&mut send, &ServerMessage::Rejected { reason }).await?;
        let _ = send.finish();
        let _ = timeout(Duration::from_secs(3), conn.closed()).await;
        return Ok(());
    }
    data.trace.event(Stage::Hello, Outcome::Ready);
    let id = (data.member_sequence.fetch_add(1, Ordering::Relaxed) + 1).to_string();
    let accepted = {
        let mut connections = data.connections.lock().unwrap();
        if connections.len() >= MAX_GUESTS {
            false
        } else {
            connections.insert(id.clone(), conn.clone());
            true
        }
    };
    if !accepted {
        write(
            &mut send,
            &ServerMessage::Rejected {
                reason: Rejection::Full,
            },
        )
        .await?;
        let _ = send.finish();
        let _ = timeout(Duration::from_secs(3), conn.closed()).await;
        return Ok(());
    }
    let _presence = Presence {
        data: data.clone(),
        id: id.clone(),
    };
    data.members
        .send_modify(|members| members.push(Member { id, name }));
    let members = data.members.borrow().clone();
    data.trace.event(Stage::Welcome, Outcome::Started);
    write(
        &mut send,
        &ServerMessage::Welcome {
            version: VERSION,
            host: data.name.clone(),
            members,
        },
    )
    .await?;
    let mut states = data.sample.subscribe();
    let mut queue = data.queue.subscribe();
    let mut members = data.members.subscribe();
    write(&mut send, &data.sync(None)).await?;
    let (revision, tracks) = queue.borrow().clone();
    write(&mut send, &ServerMessage::Queue { revision, tracks }).await?;
    let mut last_ping = Instant::now() - Duration::from_secs(1);
    loop {
        // Keep a partially read frame alive across watch notifications.
        let next = timeout(
            Duration::from_secs(8),
            read_traced::<_, ClientMessage>(&mut recv, Some(&data.trace)),
        );
        tokio::pin!(next);
        loop {
            tokio::select! {
                msg=&mut next=> {
                    match msg.map_err(|_|Error::Timeout)?? {
                        ClientMessage::Ping{nonce}=>{
                            if last_ping.elapsed()<Duration::from_millis(50) {return Err(Error::Protocol)}
                            last_ping=Instant::now();write(&mut send,&data.sync(Some(nonce))).await?;
                        }
                        ClientMessage::Leave=>return Ok(()),
                        _=>return Err(Error::Protocol),
                    }
                    break;
                }
                changed=states.changed()=>{
                    changed.map_err(|_|Error::Ended)?;
                    write(&mut send,&data.sync(None)).await?;
                }
                changed=queue.changed()=>{
                    changed.map_err(|_|Error::Ended)?;
                    let (revision,tracks)=queue.borrow_and_update().clone();
                    write(&mut send,&ServerMessage::Queue{revision,tracks}).await?;
                }
                changed=members.changed()=>{
                    changed.map_err(|_|Error::Ended)?;
                    let members=members.borrow_and_update().clone();
                    write(&mut send,&ServerMessage::Members{members}).await?;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct GuestState {
    pub phase: Stage,
    pub attempt: u8,
    pub connected: bool,
    pub reconnecting: bool,
    pub error: Option<Error>,
    pub host: String,
    pub members: Vec<Member>,
    pub queue: Vec<Track>,
    pub sample: Option<Sample>,
    pub latency_ms: u64,
    pub direct: bool,
}
impl Default for GuestState {
    fn default() -> Self {
        Self {
            phase: Stage::Connect,
            attempt: 0,
            connected: false,
            reconnecting: false,
            error: None,
            host: String::new(),
            members: vec![],
            queue: vec![],
            sample: None,
            latency_ms: 0,
            direct: false,
        }
    }
}
pub struct Guest {
    endpoint: Arc<Mutex<Endpoint>>,
    pub state: watch::Receiver<GuestState>,
    retry: watch::Sender<u64>,
    task: JoinHandle<()>,
}
impl Guest {
    pub async fn join(network: &Network, invitation: Invitation, name: String) -> Result<Self> {
        if name.trim().is_empty() || !text_valid(&name, 32) {
            return Err(Error::Protocol);
        }
        // Even when fallback is permitted, start without any relay transport.
        let direct_network = Network {
            allow_relays: false,
            ..network.clone()
        };
        let endpoint = direct_network.bind().await?;
        let trace = network.trace.clone();
        let (sender, state) = watch::channel(GuestState::default());
        let mut ep = endpoint.clone();
        let endpoint = Arc::new(Mutex::new(endpoint));
        let endpoint_slot = endpoint.clone();
        let network = network.clone();
        let (retry, mut retries) = watch::channel(0u64);
        let task = tokio::spawn(async move {
            let mut attempt = 0;
            let mut relay_enabled = false;
            let mut _relay_monitor_guard = None;
            let mut deadline = Instant::now() + Duration::from_secs(35);
            loop {
                let started = Instant::now();
                sender.send_modify(|s| {
                    s.phase = Stage::Connect;
                    s.attempt = attempt + 1;
                });
                trace.record(
                    Stage::Connect,
                    Outcome::Started,
                    Detail {
                        attempt: Some(attempt + 1),
                        limit: Some(2),
                        ..Default::default()
                    },
                );
                let mut candidate = invitation.clone();
                if !relay_enabled {
                    candidate.address = direct_address(candidate.address);
                } else {
                    // This is the fallback after the direct candidates failed.
                    // Do not race the same unreachable addresses against the
                    // relay again during the second handshake.
                    candidate.address = relay_address(candidate.address);
                }
                let direct_deadline = if !relay_enabled && network.allow_relays {
                    deadline.min(Instant::now() + Duration::from_secs(6))
                } else {
                    deadline
                };
                let result =
                    guest_connection(&ep, &candidate, &name, &sender, &trace, direct_deadline)
                        .await;
                // A completed session starts a new recovery incident. Counting
                // its disconnect against the preceding dial attempts exhausts
                // the budget immediately after a relay fallback or quick reset.
                // Welcome alone is insufficient: require an authoritative state.
                let established = {
                    let state = sender.borrow();
                    state.connected && state.sample.is_some()
                };
                if established {
                    deadline = Instant::now() + Duration::from_secs(35);
                    attempt = 0;
                }
                let error = result.err().unwrap_or(Error::Ended);
                let terminal = matches!(
                    error,
                    Error::Removed
                        | Error::Ended
                        | Error::Invitation
                        | Error::Full
                        | Error::Protocol
                );
                if !terminal
                    && !relay_enabled
                    && network.allow_relays
                    && invitation.address.relay_urls().next().is_some()
                {
                    trace.event(Stage::RelayReady, Outcome::Started);
                    sender.send_modify(|s| {
                        s.phase = Stage::RelayReady;
                        s.connected = false;
                        s.reconnecting = true;
                    });
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if let Ok(Ok(fallback)) = timeout(remaining, network.bind()).await {
                        *endpoint_slot.lock().unwrap() = fallback.clone();
                        ep.close().await;
                        ep = fallback;
                        _relay_monitor_guard = Some(relay_monitor(ep.clone(), trace.clone()));
                        relay_enabled = true;
                    }
                }
                attempt += 1;
                let mut detail = trace.recent_failure().unwrap_or_default();
                if error == Error::Ended {
                    detail = Detail::default();
                } else if detail.fault.is_none() {
                    detail.fault = Some(error.fault());
                }
                detail.attempt = Some(attempt);
                detail.limit = Some(2);
                detail.duration_ms = Some(started.elapsed().as_millis() as u64);
                trace.record(
                    if error == Error::Ended {
                        Stage::Closed
                    } else {
                        Stage::Connect
                    },
                    if error == Error::Ended {
                        Outcome::Ready
                    } else {
                        Outcome::Failed
                    },
                    detail,
                );
                if terminal || attempt >= 2 || Instant::now() >= deadline {
                    sender.send_modify(|s| {
                        s.connected = false;
                        s.reconnecting = false;
                        s.error = Some(error);
                        s.sample = None;
                    });
                    if matches!(error, Error::Network | Error::Timeout | Error::Full)
                        && retries.changed().await.is_ok()
                    {
                        attempt = 0;
                        deadline = Instant::now() + Duration::from_secs(35);
                        trace.event(Stage::Retry, Outcome::Started);
                        sender.send_modify(|s| {
                            s.error = None;
                            s.reconnecting = true;
                        });
                        continue;
                    }
                    break;
                }
                sender.send_modify(|s| {
                    s.connected = false;
                    s.reconnecting = true;
                    s.sample = None;
                });
                trace.record(
                    Stage::Retry,
                    Outcome::Waiting,
                    Detail {
                        attempt: Some(attempt + 1),
                        limit: Some(2),
                        ..Default::default()
                    },
                );
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        Ok(Self {
            endpoint,
            state,
            retry,
            task,
        })
    }
    pub fn retry(&self) {
        self.retry.send_modify(|r| *r = r.wrapping_add(1));
    }
    pub async fn close(&self) {
        self.task.abort();
        let endpoint = self.endpoint.lock().unwrap().clone();
        endpoint.close().await;
    }
}
impl Drop for Guest {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn guest_connection(
    ep: &Endpoint,
    invite: &Invitation,
    name: &str,
    sender: &watch::Sender<GuestState>,
    trace: &Trace,
    deadline: Instant,
) -> Result<()> {
    if invite.address.addrs.is_empty() {
        trace.fail(Stage::Connect, Fault::NoAddress);
        return Err(Error::Network);
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    let conn = timeout(
        remaining.min(Duration::from_secs(15)),
        ep.connect(invite.address.clone(), ALPN),
    )
    .await
    .map_err(|_| {
        trace.fail(Stage::Connect, Fault::Timeout);
        Error::Timeout
    })?
    .map_err(|error| {
        trace.error(Stage::Connect, &error);
        Error::Network
    })?;
    trace.event(Stage::Connect, Outcome::Ready);
    sender.send_modify(|s| s.phase = Stage::Hello);
    let result = guest_stream(&conn, invite, name, sender, trace, deadline).await;
    if let Some(iroh::endpoint::ConnectionError::ApplicationClosed(reason)) = conn.close_reason() {
        if reason.error_code == ENDED.into() {
            trace.event(Stage::Closed, Outcome::Ready);
            return Err(Error::Ended);
        }
        if reason.error_code == REMOVED.into() {
            trace.fail(Stage::Closed, Fault::Removed);
            return Err(Error::Removed);
        }
    }
    if let Some(reason) = conn.close_reason() {
        trace.error(Stage::Closed, &reason);
    }
    conn.close(0u32.into(), b"left");
    result
}
async fn guest_stream(
    conn: &Connection,
    invite: &Invitation,
    name: &str,
    sender: &watch::Sender<GuestState>,
    trace: &Trace,
    deadline: Instant,
) -> Result<()> {
    trace.event(Stage::Stream, Outcome::Started);
    let (mut send, mut recv) = conn.open_bi().await.map_err(|error| {
        trace.error(Stage::Stream, &error);
        Error::Network
    })?;
    trace.event(Stage::Hello, Outcome::Started);
    write(
        &mut send,
        &ClientMessage::Hello {
            version: VERSION,
            token: invite.token.clone(),
            name: name.into(),
        },
    )
    .await?;
    trace.event(Stage::Hello, Outcome::Ready);
    trace.event(Stage::Welcome, Outcome::Started);
    let welcome: ServerMessage = timeout(
        deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(6)),
        read_traced(&mut recv, Some(trace)),
    )
    .await
    .map_err(|_| {
        trace.fail(Stage::Welcome, Fault::Timeout);
        Error::Timeout
    })??;
    if !welcome.valid() {
        return Err(Error::Protocol);
    }
    match welcome {
        ServerMessage::Welcome { host, members, .. } => {
            trace.event(Stage::Welcome, Outcome::Ready);
            sender.send_modify(|s| {
                s.phase = Stage::FirstState;
                s.host = host;
                s.members = members;
                s.connected = true;
                s.reconnecting = false;
                s.error = None;
            })
        }
        ServerMessage::Rejected { reason } => {
            trace.fail(Stage::Welcome, rejected(reason).fault());
            return Err(rejected(reason));
        }
        _ => return Err(Error::Protocol),
    }
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut nonce = 0u64;
    let mut pending = None;
    let mut latency = Duration::ZERO;
    let mut first = true;
    let mut last_route = None;
    loop {
        let next = timeout(
            Duration::from_secs(8),
            read_traced::<_, ServerMessage>(&mut recv, Some(trace)),
        );
        tokio::pin!(next);
        loop {
            tokio::select! {
                _=timer.tick()=>{
                    nonce=nonce.wrapping_add(1);pending=Some((nonce,Instant::now()));
                    write(&mut send,&ClientMessage::Ping{nonce}).await?;
                }
                response=&mut next=>{
                    let response=response.map_err(|_|Error::Timeout)??;
                    if !response.valid() {return Err(Error::Protocol)}
                    match response {
                        ServerMessage::Sync{nonce:reply,state,age_ms}=>{
                            if let Some((id,sent))=pending {
                                if reply==Some(id) {latency=sent.elapsed()/2;pending=None;}
                            }
                            let sample=Sample{state,received:Instant::now(),age:Duration::from_millis(age_ms),latency};
                            let direct=conn.paths().iter().any(|p|p.is_selected() && p.is_ip());
                            if first {trace.event(Stage::FirstState,Outcome::Ready);first=false;}
                            if last_route!=Some(direct) {trace.record(Stage::Route,Outcome::Changed,Detail{direct:Some(direct),..Default::default()});last_route=Some(direct);}
                            sender.send_modify(|s|{s.sample=Some(sample);s.direct=direct;s.latency_ms=(latency.as_millis()*2) as u64;});
                        }
                        ServerMessage::Queue{tracks,..}=>sender.send_modify(|s|s.queue=tracks),
                        ServerMessage::Members{members}=>sender.send_modify(|s|s.members=members),
                        ServerMessage::Ended=>return Err(Error::Ended),
                        ServerMessage::Rejected{reason}=>return Err(rejected(reason)),
                        ServerMessage::Welcome{..}=>return Err(Error::Protocol),
                    }
                    break;
                }
            }
        }
    }
}
fn rejected(reason: Rejection) -> Error {
    match reason {
        Rejection::Version => Error::Protocol,
        Rejection::Invitation => Error::Invitation,
        Rejection::Full => Error::Full,
        Rejection::Removed => Error::Removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn unavailable_optional_relay_cannot_block_a_direct_room() {
        let unreachable = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let network = Network {
            allow_relays: true,
            relays: vec![format!("https://{}/", unreachable.local_addr().unwrap())],
            ..Default::default()
        };
        let host = timeout(
            Duration::from_secs(5),
            Host::create(&network, "Host".into(), sample()),
        )
        .await
        .unwrap()
        .unwrap();
        let invitation = Invitation::parse(&host.invitation().unwrap()).unwrap();
        assert!(invitation.address.ip_addrs().next().is_some());
        host.close().await;
    }
    #[tokio::test]
    async fn default_room_is_direct_and_never_uses_invitation_relays() {
        let host_network = Network::default();
        let host = timeout(
            Duration::from_secs(5),
            Host::create(&host_network, "Host".into(), sample()),
        )
        .await
        .unwrap()
        .unwrap();
        let mut invite = Invitation::parse(&host.invitation().unwrap()).unwrap();
        assert_eq!(invite.address.relay_urls().count(), 0);
        assert!(invite.address.ip_addrs().next().is_some());
        let trap = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = format!("https://{}/", trap.local_addr().unwrap());
        invite.address = invite.address.with_relay_url(relay.parse().unwrap());
        for allowed in [false, true] {
            let network = Network {
                allow_relays: allowed,
                relays: vec![relay.clone()],
                ..Default::default()
            };
            let guest = Guest::join(&network, invite.clone(), "Guest".into())
                .await
                .unwrap();
            let mut state = guest.state.clone();
            wait(&mut state, |s| s.connected && s.sample.is_some()).await;
            assert!(state.borrow().direct);
            assert!(
                timeout(Duration::from_millis(250), trap.accept())
                    .await
                    .is_err(),
                "direct connection must not contact a relay, even when permitted"
            );
            assert!(!network
                .trace
                .snapshot()
                .iter()
                .any(|e| matches!(e.stage, Stage::Relay | Stage::RelayReady)));
            guest.close().await;
        }
        host.close().await;
    }
    #[tokio::test]
    async fn relay_only_invitation_requires_explicit_permission_before_any_contact() {
        let network = network();
        let host = Host::create(&network, "Host".into(), sample())
            .await
            .unwrap();
        let trap = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = format!("https://{}/", trap.local_addr().unwrap());
        let mut invite = Invitation::parse(&host.invitation().unwrap()).unwrap();
        invite.address =
            EndpointAddr::new(invite.address.id).with_relay_url(relay.parse().unwrap());
        let guest = Guest::join(&Network::default(), invite.clone(), "Guest".into())
            .await
            .unwrap();
        let mut state = guest.state.clone();
        wait(&mut state, |s| s.error.is_some()).await;
        assert!(timeout(Duration::from_millis(250), trap.accept())
            .await
            .is_err());
        guest.close().await;
        let network = Network {
            allow_relays: true,
            relays: vec![relay],
            ..Default::default()
        };
        let guest = Guest::join(&network, invite, "Guest".into()).await.unwrap();
        let _contact = timeout(Duration::from_secs(5), trap.accept())
            .await
            .unwrap()
            .unwrap();
        let events = network.trace.snapshot();
        let direct_failed = events
            .iter()
            .position(|e| e.stage == Stage::Connect && e.detail.fault == Some(Fault::NoAddress))
            .unwrap();
        let fallback = events
            .iter()
            .position(|e| e.stage == Stage::RelayReady)
            .unwrap();
        assert!(direct_failed < fallback);
        guest.close().await;
        host.close().await;
    }
    fn network() -> Network {
        Network {
            relays: vec![],
            loopback: true,
            relay_only: false,
            ..Default::default()
        }
    }
    fn sample() -> Snapshot {
        Snapshot {
            sequence: 0,
            generation: 1,
            track: Some(Track {
                id: "abcdefghijk".into(),
                title: "Synthetic".into(),
                artist: "Fixture".into(),
                duration: 120.,
            }),
            position: 12.,
            paused: false,
            buffering: false,
            active: true,
        }
    }
    async fn wait(
        guest: &mut watch::Receiver<GuestState>,
        condition: impl Fn(&GuestState) -> bool,
    ) {
        timeout(Duration::from_secs(8), async {
            loop {
                if condition(&guest.borrow()) {
                    return;
                }
                guest.changed().await.unwrap();
            }
        })
        .await
        .expect("guest state timed out");
    }
    #[tokio::test]
    async fn real_quic_room_sync_queue_members_removal_and_close() {
        let host = Host::create(&network(), "Host".into(), sample())
            .await
            .unwrap();
        let invitation = Invitation::parse(&host.invitation().unwrap()).unwrap();
        let g1 = Guest::join(&network(), invitation.clone(), "First".into())
            .await
            .unwrap();
        let g2 = Guest::join(&network(), invitation, "Second".into())
            .await
            .unwrap();
        let mut first = g1.state.clone();
        let mut second = g2.state.clone();
        wait(&mut first, |s| s.members.len() == 2 && s.sample.is_some()).await;
        wait(&mut second, |s| s.members.len() == 2 && s.sample.is_some()).await;
        assert!(first.borrow().direct);
        let mut paused = sample();
        paused.paused = true;
        paused.position = 42.;
        host.publish(paused);
        host.queue(3, vec![sample().track.unwrap()]);
        wait(&mut first, |s| {
            s.sample
                .as_ref()
                .is_some_and(|p| p.state.paused && p.state.position == 42.)
                && s.queue.len() == 1
        })
        .await;
        let member = host
            .members()
            .borrow()
            .iter()
            .find(|m| m.name == "Second")
            .unwrap()
            .id
            .clone();
        host.remove(&member);
        wait(&mut second, |s| s.error == Some(Error::Removed)).await;
        wait(&mut first, |s| s.members.len() == 1).await;
        host.close().await;
        wait(&mut first, |s| s.error == Some(Error::Ended)).await;
        g1.close().await;
        g2.close().await;
    }
    #[tokio::test]
    async fn successful_sessions_get_fresh_recovery_budgets_even_after_quick_resets() {
        let host = Host::create(&network(), "Host".into(), sample())
            .await
            .unwrap();
        let guest = Guest::join(
            &network(),
            Invitation::parse(&host.invitation().unwrap()).unwrap(),
            "Guest".into(),
        )
        .await
        .unwrap();
        let mut state = guest.state.clone();
        wait(&mut state, |s| s.connected && s.sample.is_some()).await;
        for _ in 0..4 {
            for connection in host.data.connections.lock().unwrap().values() {
                connection.close(0u32.into(), b"fixture reset");
            }
            wait(&mut state, |s| !s.connected).await;
            wait(&mut state, |s| s.connected && s.sample.is_some()).await;
            assert!(state.borrow().error.is_none());
        }
        guest.close().await;
        host.close().await;
    }
    #[tokio::test]
    async fn capability_required_and_room_invitation_expires_with_host() {
        let host = Host::create(&network(), "Host".into(), sample())
            .await
            .unwrap();
        let mut invitation = Invitation::parse(&host.invitation().unwrap()).unwrap();
        invitation.token = URL_SAFE_NO_PAD.encode([7; 32]);
        let guest = Guest::join(&network(), invitation, "No".into())
            .await
            .unwrap();
        let mut state = guest.state.clone();
        wait(&mut state, |s| s.error == Some(Error::Invitation)).await;
        assert!(host.members().borrow().is_empty());
        guest.close().await;
        host.close().await;
    }
    #[tokio::test]
    async fn rejects_oversized_frames_before_reading_payload() {
        let (mut writer, mut reader) = tokio::io::duplex(64);
        writer.write_u32(MAX_FRAME as u32 + 1).await.unwrap();
        assert!(matches!(
            read::<_, ClientMessage>(&mut reader).await,
            Err(Error::Protocol)
        ));
    }
    #[tokio::test]
    async fn fragmented_frames_survive_unrelated_watch_notifications() {
        let (mut writer, mut reader) = tokio::io::duplex(128);
        let bytes = serde_json::to_vec(&ClientMessage::Ping { nonce: 42 }).unwrap();
        writer.write_u32(bytes.len() as u32).await.unwrap();
        writer.write_all(&bytes[..3]).await.unwrap();
        let future = read::<_, ClientMessage>(&mut reader);
        tokio::pin!(future);
        assert!(timeout(Duration::from_millis(10), &mut future)
            .await
            .is_err());
        writer.write_all(&bytes[3..]).await.unwrap();
        assert!(matches!(
            future.await.unwrap(),
            ClientMessage::Ping { nonce: 42 }
        ));
    }
    #[tokio::test]
    async fn malformed_invitations_and_untrusted_fields_are_rejected() {
        assert!(Invitation::parse(&format!("{INVITE_PREFIX}{}", "a".repeat(8193))).is_err());
        let host = Host::create(&network(), "Host".into(), sample())
            .await
            .unwrap();
        let mut value = serde_json::to_value(&host.invitation).unwrap();
        value["command"] = serde_json::json!("stop");
        let raw = format!(
            "{INVITE_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&value).unwrap())
        );
        assert!(Invitation::parse(&raw).is_err());
        host.close().await;
    }
    #[tokio::test]
    async fn capacity_limit_cannot_be_raced_by_parallel_guests() {
        let host = Host::create(&network(), "Host".into(), sample())
            .await
            .unwrap();
        let invitation = Invitation::parse(&host.invitation().unwrap()).unwrap();
        let mut guests = vec![];
        for i in 0..MAX_GUESTS {
            let g = Guest::join(&network(), invitation.clone(), format!("Guest {i}"))
                .await
                .unwrap();
            let mut state = g.state.clone();
            wait(&mut state, |s| s.connected).await;
            guests.push(g);
        }
        let extra = Guest::join(&network(), invitation, "Extra".into())
            .await
            .unwrap();
        let mut state = extra.state.clone();
        wait(&mut state, |s| s.error == Some(Error::Full)).await;
        assert_eq!(host.members().borrow().len(), MAX_GUESTS);
        extra.close().await;
        for g in guests {
            g.close().await;
        }
        host.close().await;
    }
    #[tokio::test]
    #[ignore = "connects to public iroh development relays; no audio or account data"]
    async fn public_relay_only_connection_without_direct_ip_transport() {
        struct DumpOnFailure(Trace);
        impl Drop for DumpOnFailure {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    eprintln!(
                        "PUBLIC_RELAY_TRACE {}",
                        serde_json::to_string(&self.0.snapshot()).unwrap()
                    );
                }
            }
        }
        let trace = Trace::default();
        let _diagnostic = DumpOnFailure(trace.clone());
        let network = Network {
            trace,
            allow_relays: true,
            relays: vec![],
            loopback: false,
            relay_only: true,
            ..Default::default()
        };
        let host = Host::create(&network, "Fixture host".into(), sample())
            .await
            .unwrap();
        timeout(Duration::from_secs(20), host.endpoint.online())
            .await
            .unwrap();
        assert!(host.has_relay(), "public relay unavailable");
        let guest = Guest::join(
            &network,
            Invitation::parse(&host.invitation().unwrap()).unwrap(),
            "Fixture guest".into(),
        )
        .await
        .unwrap();
        let mut state = guest.state.clone();
        timeout(Duration::from_secs(35), async {
            loop {
                if state.borrow().sample.is_some() {
                    break;
                }
                assert!(state.borrow().error.is_none(), "relay connection failed");
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(!state.borrow().direct);
        let mut change = sample();
        change.paused = true;
        host.publish(change);
        wait(&mut state, |s| {
            s.sample.as_ref().is_some_and(|p| p.state.paused)
        })
        .await;
        guest.close().await;
        host.close().await;
    }
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    #[tokio::test]
    async fn malformed_invitation_leaves_a_reason_without_keeping_its_contents() {
        let trace = Trace::default();
        assert!(
            Invitation::parse_traced("neisora://listen/private-invalid-token", &trace).is_err()
        );
        let events = trace.snapshot();
        assert!(events
            .iter()
            .any(|e| e.stage == Stage::Invitation && e.outcome == Outcome::Failed));
        let text = serde_json::to_string(&events).unwrap();
        assert!(!text.contains("private-invalid-token"));
    }
    #[tokio::test]
    async fn expired_connection_deadline_is_reported_at_the_connect_stage() {
        let network = Network {
            loopback: true,
            ..Default::default()
        };
        let endpoint = network.bind().await.unwrap();
        let other = network.bind().await.unwrap();
        let invite = Invitation {
            version: VERSION,
            address: other.addr(),
            token: URL_SAFE_NO_PAD.encode([1; 32]),
        };
        let trace = Trace::default();
        let (sender, _) = watch::channel(GuestState::default());
        let result = guest_connection(
            &endpoint,
            &invite,
            "Fixture",
            &sender,
            &trace,
            Instant::now(),
        )
        .await;
        assert!(result.is_err());
        assert!(trace
            .snapshot()
            .iter()
            .any(|e| e.stage == Stage::Connect && e.outcome == Outcome::Failed));
        endpoint.close().await;
        other.close().await;
    }
    #[tokio::test]
    async fn exported_invitation_is_bounded_even_with_many_network_adapters() {
        let network = Network {
            loopback: true,
            ..Default::default()
        };
        let endpoint = network.bind().await.unwrap();
        let mut address = EndpointAddr::new(endpoint.id());
        for i in 1..40u8 {
            address = address.with_ip_addr(std::net::SocketAddr::from(([10, 0, 0, i], 12345)));
        }
        let invite = Invitation {
            version: VERSION,
            address: bounded_address(address),
            token: URL_SAFE_NO_PAD.encode([1; 32]),
        };
        assert!(invite.address.addrs.len() <= 16);
        assert!(Invitation::parse(&invite.encode().unwrap()).is_ok());
        endpoint.close().await;
    }
}
