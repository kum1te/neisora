//! In-process Linux MPRIS adapter. The D-Bus worker sends commands back to the
//! application runtime; it never starts a player or desktop helper process.
use dbus::{
    arg::{PropMap, RefArg, Variant},
    blocking::SyncConnection,
    channel::{MatchingReceiver, Sender},
    message::MatchRule,
    Message, Path,
};
use std::{
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::sync::mpsc::UnboundedSender;

const OBJECT: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const BUS_NAME: &str = "org.mpris.MediaPlayer2.neisora";

#[derive(Clone, Debug)]
pub enum Command {
    Raise,
    Quit,
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(f64),
    Volume(f64),
    Repeat(String),
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover: String,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub paused: bool,
    pub active: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub repeat: String,
}

impl Snapshot {
    fn status(&self) -> &'static str {
        if !self.active {
            "Stopped"
        } else if self.paused {
            "Paused"
        } else {
            "Playing"
        }
    }

    fn loop_status(&self) -> &'static str {
        match self.repeat.as_str() {
            "one" => "Track",
            "all" => "Playlist",
            _ => "None",
        }
    }

    fn track_path(&self) -> String {
        if self.id.is_empty() {
            return "/org/mpris/MediaPlayer2/TrackList/NoTrack".into();
        }
        format!(
            "/org/mpris/MediaPlayer2/track/{}",
            self.id
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        )
    }
}

struct Data {
    state: Arc<RwLock<Snapshot>>,
    commands: UnboundedSender<Command>,
}

impl Data {
    fn snapshot(&self) -> Snapshot {
        self.state
            .read()
            .map(|state| state.clone())
            .unwrap_or_default()
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

fn variant<T: RefArg + 'static>(value: T) -> Variant<Box<dyn RefArg>> {
    Variant(Box::new(value))
}

fn metadata(state: &Snapshot) -> PropMap {
    let mut result = PropMap::new();
    if state.id.is_empty() {
        return result;
    }
    if let Ok(path) = Path::new(state.track_path()) {
        result.insert("mpris:trackid".into(), variant(path));
    }
    result.insert("xesam:title".into(), variant(state.title.clone()));
    result.insert("xesam:artist".into(), variant(vec![state.artist.clone()]));
    result.insert(
        "mpris:length".into(),
        variant((state.duration * 1_000_000.0) as i64),
    );
    if url::Url::parse(&state.cover).is_ok_and(|url| {
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
    }) {
        result.insert("mpris:artUrl".into(), variant(state.cover.clone()));
    }
    if state.id.len() == 11
        && state
            .id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        result.insert(
            "xesam:url".into(),
            variant(format!("https://music.youtube.com/watch?v={}", state.id)),
        );
    }
    result
}

fn changed(connection: &SyncConnection, old: &Snapshot, state: &Snapshot) {
    let mut changed = PropMap::new();
    if old.id != state.id
        || old.title != state.title
        || old.artist != state.artist
        || old.cover != state.cover
        || old.duration != state.duration
    {
        changed.insert("Metadata".into(), variant(metadata(state)));
    }
    if old.status() != state.status() {
        changed.insert("PlaybackStatus".into(), variant(state.status().to_owned()));
    }
    if old.loop_status() != state.loop_status() {
        changed.insert("LoopStatus".into(), variant(state.loop_status().to_owned()));
    }
    if old.volume != state.volume {
        changed.insert("Volume".into(), variant(state.volume / 100.0));
    }
    for (name, before, after) in [
        ("CanGoNext", old.can_next, state.can_next),
        ("CanGoPrevious", old.can_previous, state.can_previous),
        ("CanPlay", !old.id.is_empty(), !state.id.is_empty()),
        ("CanPause", old.active, state.active),
        (
            "CanSeek",
            old.active && old.duration > 0.0,
            state.active && state.duration > 0.0,
        ),
    ] {
        if before != after {
            changed.insert(name.into(), variant(after));
        }
    }
    if !changed.is_empty() {
        let _ = connection.send(
            Message::new_signal(
                OBJECT,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
            )
            .unwrap()
            .append3(PLAYER, changed, Vec::<String>::new()),
        );
    }
    if old.id == state.id && (old.position - state.position).abs() > 2.0 {
        let _ = connection.send(
            Message::new_signal(OBJECT, PLAYER, "Seeked")
                .unwrap()
                .append1((state.position * 1_000_000.0) as i64),
        );
    }
}

pub fn start(
    state: Arc<RwLock<Snapshot>>,
    commands: UnboundedSender<Command>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("neisora-mpris".into())
        .spawn(move || {
            if let Err(error) = serve(state, commands) {
                eprintln!("MPRIS недоступен: {error}");
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn serve(
    state: Arc<RwLock<Snapshot>>,
    commands: UnboundedSender<Command>,
) -> Result<(), Box<dyn std::error::Error>> {
    let connection = SyncConnection::new_session()?;
    if connection.request_name(BUS_NAME, false, false, true)?
        != dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner
    {
        return Err("Имя MPRIS уже занято".into());
    }
    let mut crossroads = dbus_crossroads::Crossroads::new();
    let root = crossroads.register("org.mpris.MediaPlayer2", |builder| {
        builder
            .property::<String, _>("Identity")
            .get(|_, _: &mut Data| Ok("neisora".into()));
        builder
            .property::<String, _>("DesktopEntry")
            .get(|_, _: &mut Data| Ok("local.kumite.vesper".into()));
        builder
            .property::<bool, _>("CanQuit")
            .get(|_, _: &mut Data| Ok(true));
        builder
            .property::<bool, _>("CanRaise")
            .get(|_, _: &mut Data| Ok(true));
        builder
            .property::<bool, _>("HasTrackList")
            .get(|_, _: &mut Data| Ok(false));
        builder
            .property::<Vec<String>, _>("SupportedUriSchemes")
            .get(|_, _: &mut Data| Ok(vec!["https".into()]));
        builder
            .property::<Vec<String>, _>("SupportedMimeTypes")
            .get(|_, _: &mut Data| Ok(vec!["audio/mpeg".into()]));
        builder.method("Raise", (), (), |_, data: &mut Data, (): ()| {
            data.send(Command::Raise);
            Ok(())
        });
        builder.method("Quit", (), (), |_, data: &mut Data, (): ()| {
            data.send(Command::Quit);
            Ok(())
        });
    });
    let player = crossroads.register(PLAYER, |builder| {
        builder
            .property::<String, _>("PlaybackStatus")
            .get(|_, data: &mut Data| Ok(data.snapshot().status().into()));
        builder
            .property::<String, _>("LoopStatus")
            .get(|_, data: &mut Data| Ok(data.snapshot().loop_status().into()))
            .set(|_, data, value| {
                if !["None", "Playlist", "Track"].contains(&value.as_str()) {
                    return Err(dbus::MethodErr::invalid_arg("LoopStatus"));
                }
                data.send(Command::Repeat(value));
                Ok(None)
            });
        builder
            .property::<PropMap, _>("Metadata")
            .get(|_, data: &mut Data| Ok(metadata(&data.snapshot())));
        builder
            .property::<i64, _>("Position")
            .get(|_, data: &mut Data| Ok((data.snapshot().position * 1_000_000.0) as i64));
        builder
            .property::<f64, _>("Volume")
            .get(|_, data: &mut Data| Ok(data.snapshot().volume / 100.0))
            .set(|_, data, value| {
                if value.is_finite() {
                    data.send(Command::Volume(value.clamp(0.0, 1.0) * 100.0));
                }
                Ok(None)
            });
        builder
            .property::<f64, _>("Rate")
            .get(|_, _: &mut Data| Ok(1.0))
            .set(|_, _, _| Ok(None));
        builder
            .property::<f64, _>("MinimumRate")
            .get(|_, _: &mut Data| Ok(1.0));
        builder
            .property::<f64, _>("MaximumRate")
            .get(|_, _: &mut Data| Ok(1.0));
        builder
            .property::<bool, _>("CanControl")
            .get(|_, _: &mut Data| Ok(true));
        builder
            .property::<bool, _>("CanGoNext")
            .get(|_, data: &mut Data| Ok(data.snapshot().can_next));
        builder
            .property::<bool, _>("CanGoPrevious")
            .get(|_, data: &mut Data| Ok(data.snapshot().can_previous));
        builder
            .property::<bool, _>("CanPlay")
            .get(|_, data: &mut Data| Ok(!data.snapshot().id.is_empty()));
        builder
            .property::<bool, _>("CanPause")
            .get(|_, data: &mut Data| Ok(data.snapshot().active));
        builder
            .property::<bool, _>("CanSeek")
            .get(|_, data: &mut Data| {
                let snapshot = data.snapshot();
                Ok(snapshot.active && snapshot.duration > 0.0)
            });
        for (method, command) in [
            ("PlayPause", Command::PlayPause),
            ("Play", Command::Play),
            ("Pause", Command::Pause),
            ("Stop", Command::Stop),
            ("Next", Command::Next),
            ("Previous", Command::Previous),
        ] {
            builder.method(method, (), (), move |_, data: &mut Data, (): ()| {
                data.send(command.clone());
                Ok(())
            });
        }
        builder.method(
            "Seek",
            ("Offset",),
            (),
            |_, data: &mut Data, (offset,): (i64,)| {
                let snapshot = data.snapshot();
                if snapshot.active && snapshot.duration > 0.0 {
                    let target = snapshot.position + offset as f64 / 1_000_000.0;
                    if target > snapshot.duration {
                        data.send(Command::Next);
                    } else {
                        data.send(Command::Seek(target.max(0.0)));
                    }
                }
                Ok(())
            },
        );
        builder.method(
            "SetPosition",
            ("TrackId", "Position"),
            (),
            |_, data: &mut Data, (track, position): (Path<'static>, i64)| {
                let snapshot = data.snapshot();
                let value = position as f64 / 1_000_000.0;
                if snapshot.active
                    && !snapshot.id.is_empty()
                    && track.to_string() == snapshot.track_path()
                    && value >= 0.0
                    && value <= snapshot.duration
                {
                    data.send(Command::Seek(value));
                }
                Ok(())
            },
        );
        builder.signal::<(i64,), _>("Seeked", ("Position",));
    });
    crossroads.insert(
        OBJECT,
        &[root, player],
        Data {
            state: state.clone(),
            commands,
        },
    );
    let crossroads = std::sync::Mutex::new(crossroads);
    connection.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            if let Ok(mut crossroads) = crossroads.lock() {
                let _ = crossroads.handle_message(message, connection);
            }
            true
        }),
    );
    let mut previous = Snapshot::default();
    loop {
        connection.process(Duration::from_millis(50))?;
        let next = state.read().map_err(|error| error.to_string())?.clone();
        changed(&connection, &previous, &next);
        connection.channel().flush();
        previous = next;
    }
}
