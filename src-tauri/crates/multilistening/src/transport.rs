use crate::{protocol::*, sync::Sample};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use iroh::{
    endpoint::{presets, Connection, QuicTransportConfig, VarInt},
    Endpoint, EndpointAddr, RelayMode, RelayProtocolVersion,
};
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
    Timeout,
    Invitation,
    Protocol,
    Full,
    Removed,
    Ended,
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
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
        self.validate()?;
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
        let mode = if self.relays.is_empty() {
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
        if self.relay_only {
            b = b.clear_ip_transports();
        }
        timeout(Duration::from_secs(12), b.bind())
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Network)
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
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    version: u16,
    address: EndpointAddr,
    token: String,
}
impl Invitation {
    pub fn parse(raw: &str) -> Result<Self> {
        let encoded = raw
            .trim()
            .strip_prefix(INVITE_PREFIX)
            .ok_or(Error::Invitation)?;
        if encoded.len() > 8192 {
            return Err(Error::Invitation);
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| Error::Invitation)?;
        let this: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Invitation)?;
        if this.version != VERSION
            || URL_SAFE_NO_PAD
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
            return Err(Error::Invitation);
        }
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
async fn read<R: AsyncRead + Unpin, T: DeserializeOwned>(reader: &mut R) -> Result<T> {
    let size = reader.read_u32().await.map_err(|_| Error::Network)? as usize;
    if size == 0 || size > MAX_FRAME {
        return Err(Error::Protocol);
    }
    let mut bytes = vec![0; size];
    reader
        .read_exact(&mut bytes)
        .await
        .map_err(|_| Error::Network)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)
}
#[derive(Clone)]
struct Stamped {
    state: Snapshot,
    at: Instant,
}
struct HostData {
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
        // A missing public relay does not disable direct/local connections.
        #[cfg(any(test, feature = "test-utils"))]
        let wait = !network.loopback;
        #[cfg(not(any(test, feature = "test-utils")))]
        let wait = true;
        if wait {
            let _ = timeout(Duration::from_secs(10), endpoint.online()).await;
        }
        let mut token = [0; 32];
        getrandom::fill(&mut token).map_err(|_| Error::Network)?;
        let invitation = Invitation {
            version: VERSION,
            address: endpoint.addr(),
            token: URL_SAFE_NO_PAD.encode(token),
        };
        let data = Arc::new(HostData {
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
                            if let Ok(Ok(conn))=timeout(Duration::from_secs(6),incoming).await {
                                let result=serve(conn.clone(),d).await;
                                if result.is_err() {conn.close(1u32.into(),b"closed");}
                            }
                        });
                    }
                    _=tasks.join_next(),if !tasks.is_empty()=>{}
                }
            }
        });
        Ok(Self {
            endpoint,
            data,
            invitation,
            task,
        })
    }
    pub fn invitation(&self) -> Result<String> {
        self.invitation.encode()
    }
    pub fn has_relay(&self) -> bool {
        self.invitation.address.relay_urls().next().is_some()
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
    let (mut send, mut recv) = timeout(Duration::from_secs(5), conn.accept_bi())
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Network)?;
    let hello: ClientMessage = timeout(Duration::from_secs(5), read(&mut recv))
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
        write(&mut send, &ServerMessage::Rejected { reason }).await?;
        let _ = send.finish();
        let _ = timeout(Duration::from_secs(3), conn.closed()).await;
        return Ok(());
    }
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
        let next = timeout(Duration::from_secs(8), read::<_, ClientMessage>(&mut recv));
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
    endpoint: Endpoint,
    pub state: watch::Receiver<GuestState>,
    retry: watch::Sender<u64>,
    task: JoinHandle<()>,
}
impl Guest {
    pub async fn join(network: &Network, invitation: Invitation, name: String) -> Result<Self> {
        if name.trim().is_empty() || !text_valid(&name, 32) {
            return Err(Error::Protocol);
        }
        let endpoint = network.bind().await?;
        let (sender, state) = watch::channel(GuestState::default());
        let ep = endpoint.clone();
        let (retry, mut retries) = watch::channel(0u64);
        let task = tokio::spawn(async move {
            let mut attempt = 0;
            loop {
                let started = Instant::now();
                let result = guest_connection(&ep, &invitation, &name, &sender).await;
                if sender.borrow().connected && started.elapsed() > Duration::from_secs(8) {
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
                attempt += 1;
                if terminal || attempt >= 4 {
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
                tokio::time::sleep(Duration::from_millis(500 * (1 << attempt))).await;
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
        self.endpoint.close().await;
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
) -> Result<()> {
    let conn = timeout(
        Duration::from_secs(20),
        ep.connect(invite.address.clone(), ALPN),
    )
    .await
    .map_err(|_| Error::Timeout)?
    .map_err(|_| Error::Network)?;
    let result = guest_stream(&conn, invite, name, sender).await;
    if let Some(iroh::endpoint::ConnectionError::ApplicationClosed(reason)) = conn.close_reason() {
        if reason.error_code == ENDED.into() {
            return Err(Error::Ended);
        }
        if reason.error_code == REMOVED.into() {
            return Err(Error::Removed);
        }
    }
    conn.close(0u32.into(), b"left");
    result
}
async fn guest_stream(
    conn: &Connection,
    invite: &Invitation,
    name: &str,
    sender: &watch::Sender<GuestState>,
) -> Result<()> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(|_| Error::Network)?;
    write(
        &mut send,
        &ClientMessage::Hello {
            version: VERSION,
            token: invite.token.clone(),
            name: name.into(),
        },
    )
    .await?;
    let welcome: ServerMessage = timeout(Duration::from_secs(6), read(&mut recv))
        .await
        .map_err(|_| Error::Timeout)??;
    if !welcome.valid() {
        return Err(Error::Protocol);
    }
    match welcome {
        ServerMessage::Welcome { host, members, .. } => sender.send_modify(|s| {
            s.host = host;
            s.members = members;
            s.connected = true;
            s.reconnecting = false;
            s.error = None;
        }),
        ServerMessage::Rejected { reason } => return Err(rejected(reason)),
        _ => return Err(Error::Protocol),
    }
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut nonce = 0u64;
    let mut pending = None;
    let mut latency = Duration::ZERO;
    loop {
        let next = timeout(Duration::from_secs(8), read::<_, ServerMessage>(&mut recv));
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
    fn network() -> Network {
        Network {
            relays: vec![],
            loopback: true,
            relay_only: false,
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
        let network = Network {
            relays: vec![],
            loopback: false,
            relay_only: true,
        };
        let host = Host::create(&network, "Fixture host".into(), sample())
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
