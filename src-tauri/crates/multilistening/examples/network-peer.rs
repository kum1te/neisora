//! Disposable transport peer. Stdout is a private controller IPC channel, not a
//! log: the invitation response contains the capability for the temporary room.
//! Never forward raw stdout to a report or use this with provider accounts.
use neisora_multilistening::{
    protocol::{Member, Snapshot, Track},
    trace::Trace,
    transport::{Guest, GuestState, Host, Invitation, Network},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Write};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    sync::{mpsc, watch},
};

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case", deny_unknown_fields)]
enum Request {
    Host {
        #[serde(default)]
        allow_relays: bool,
        #[serde(default)]
        relays: Vec<String>,
    },
    Join {
        invitation: String,
        #[serde(default)]
        allow_relays: bool,
        #[serde(default)]
        relays: Vec<String>,
    },
    Invitation,
    Publish {
        snapshot: Snapshot,
    },
    Queue {
        revision: u64,
        tracks: Vec<Track>,
    },
    Disconnect,
    Retry,
    Diagnostics,
    Leave,
    Quit,
}
fn emit(value: Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &value)?;
    out.write_all(b"\n")?;
    out.flush()
}
fn initial() -> Snapshot {
    Snapshot {
        sequence: 1,
        generation: 1,
        track: Some(Track {
            id: "aaaaaaaaaa1".into(),
            title: "Synthetic network fixture".into(),
            artist: "Fixture".into(),
            duration: 120.,
        }),
        position: 0.,
        paused: true,
        buffering: false,
        active: true,
    }
}
fn state(value: &GuestState) -> Value {
    json!({"event":"state","connected":value.connected,"reconnecting":value.reconnecting,
        "error":value.error.map(|e|e.message()),"direct":value.direct,"latencyMs":value.latency_ms,
        "snapshot":value.sample.as_ref().map(|s|&s.state),"queueCount":value.queue.len(),
        "members":value.members.len(),"attempt":value.attempt,"phase":value.phase})
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let trace = Trace::default();
    let (send, mut requests) = mpsc::channel(16);
    tokio::spawn(async move {
        let mut input = BufReader::new(tokio::io::stdin());
        loop {
            let mut line = Vec::new();
            match (&mut input).take(16385).read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) if line.len() > 16384 => break,
                Ok(_) => {
                    if send
                        .send(serde_json::from_slice::<Request>(&line))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
    let mut host: Option<Host> = None;
    let mut guest: Option<Guest> = None;
    let mut guest_events: Option<watch::Receiver<GuestState>> = None;
    let mut member_events: Option<watch::Receiver<Vec<Member>>> = None;
    emit(json!({"event":"ready","pid":std::process::id()}))?;
    loop {
        tokio::select! {
            request=requests.recv()=>{
                let Some(request)=request else {break};
                let Ok(request)=request else {emit(json!({"event":"error","code":"invalid_control"}))?;continue};
                match request {
                    Request::Host{allow_relays,relays} if host.is_none()&&guest.is_none()=>{
                        let network=Network{trace:trace.clone(),allow_relays,relays,..Default::default()};
                        match Host::create(&network,"Synthetic host".into(),initial()).await {
                            Ok(value)=>{
                                member_events=Some(value.members());
                                emit(json!({"event":"invitation","invitation":value.invitation().map_err(|_|"invitation failed")?}))?;
                                host=Some(value);
                            },
                            Err(e)=>emit(json!({"event":"error","code":"host","message":e.message()}))?,
                        }
                    },
                    Request::Join{invitation,allow_relays,relays} if host.is_none()&&guest.is_none()=>{
                        let network=Network{trace:trace.clone(),allow_relays,relays,..Default::default()};
                        match Invitation::parse_traced(&invitation,&trace) {
                            Ok(invitation)=>match Guest::join(&network,invitation,"Synthetic guest".into()).await {
                                Ok(value)=>{guest_events=Some(value.state.clone());guest=Some(value);emit(json!({"event":"joining"}))?},
                                Err(e)=>emit(json!({"event":"error","code":"join","message":e.message()}))?,
                            },
                            Err(e)=>emit(json!({"event":"error","code":"invitation","message":e.message()}))?,
                        }
                    },
                    Request::Invitation if host.is_some()=>emit(json!({"event":"invitation","invitation":host.as_ref().unwrap().invitation().map_err(|_|"invitation failed")?}))?,
                    Request::Publish{snapshot} if host.is_some() && snapshot.valid()=>{
                        let sequence=snapshot.sequence;host.as_ref().unwrap().publish(snapshot);emit(json!({"event":"published","sequence":sequence}))?;
                    },
                    Request::Queue{revision,tracks} if host.is_some() && tracks.len()<=20 && tracks.iter().all(Track::valid)=>{
                        host.as_ref().unwrap().queue(revision,tracks);emit(json!({"event":"queued","revision":revision}))?;
                    },
                    Request::Disconnect if host.is_some()=>{host.as_ref().unwrap().disconnect_fixture();emit(json!({"event":"disconnected"}))?},
                    Request::Retry if guest.is_some()=>{guest.as_ref().unwrap().retry();emit(json!({"event":"retrying"}))?},
                    Request::Diagnostics=>emit(json!({"event":"diagnostics","events":trace.snapshot()}))?,
                    Request::Leave=>{
                        guest_events=None;member_events=None;
                        if let Some(value)=guest.take(){value.close().await;}
                        if let Some(value)=host.take(){value.close().await;}
                        emit(json!({"event":"idle"}))?;
                    },
                    Request::Quit=>break,
                    _=>emit(json!({"event":"error","code":"wrong_state"}))?,
                }
            },
            changed=async {match guest_events.as_mut(){Some(events)=>events.changed().await,None=>std::future::pending().await}}=>{
                if changed.is_err(){guest_events=None;} else {emit(state(&guest_events.as_mut().unwrap().borrow_and_update()))?;}
            },
            changed=async {match member_events.as_mut(){Some(events)=>events.changed().await,None=>std::future::pending().await}}=>{
                if changed.is_err(){member_events=None;} else {emit(json!({"event":"members","count":member_events.as_mut().unwrap().borrow_and_update().len()}))?;}
            },
        }
    }
    if let Some(value) = guest {
        value.close().await;
    }
    if let Some(value) = host {
        value.close().await;
    }
    Ok(())
}
