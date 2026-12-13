//! In-process libmpv adapter exposing the small JSON IPC subset used by Player.
//!
//! Keeping the existing command/event contract lets the native backend reuse
//! playback generation, EOF ownership, exact seek and device reconciliation.

use crate::transport::{self as mpv_ipc, Endpoint, Stream};
use neisora_mpv_engine::{Engine, Event, Value};
use serde_json::{json, Map, Number, Value as Json};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::broadcast,
};

pub struct Server {
    engine: Arc<Engine>,
    socket: Endpoint,
    listener_task: tokio::task::JoinHandle<()>,
    event_task: tokio::task::JoinHandle<()>,
}

impl Server {
    pub async fn start(socket: Endpoint, options: Vec<(String, String)>) -> Result<Self, String> {
        let mut listener = mpv_ipc::bind(&socket).map_err(|e| e.to_string())?;
        let engine = tokio::task::spawn_blocking(move || {
            let options: Vec<_> = options
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            Engine::new(&options)
        })
        .await
        .map_err(|error| error.to_string())??;
        let engine = Arc::new(engine);
        let (events_tx, _) = broadcast::channel::<Json>(512);

        let event_engine = engine.clone();
        let event_tx = events_tx.clone();
        let event_task = tokio::task::spawn_blocking(move || loop {
            let event = event_engine.wait_event(Duration::from_millis(50));
            if let Some(value) = event_json(event.clone()) {
                let _ = event_tx.send(value);
            }
            if event == Event::Shutdown {
                break;
            }
        });

        let server_events = events_tx;
        let server_engine = engine.clone();
        let listener_task = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    stream = listener.recv(), if clients.len() < 32 => {
                        let Some(stream) = stream else { break };
                        let engine = server_engine.clone();
                        let events = server_events.subscribe();
                        clients.spawn(async move { let _ = serve_client(stream, engine, events).await; });
                    }
                    _ = clients.join_next(), if !clients.is_empty() => {}
                }
            }
        });
        Ok(Self {
            engine,
            socket,
            listener_task,
            event_task,
        })
    }

    pub fn is_running(&self) -> bool {
        !self.listener_task.is_finished() && !self.event_task.is_finished()
    }

    pub async fn shutdown(mut self) {
        let engine = self.engine.clone();
        let _ = tokio::task::spawn_blocking(move || engine.command(&["quit"])).await;
        self.listener_task.abort();
        let _ = (&mut self.listener_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.event_task).await;
        mpv_ipc::cleanup(&self.socket);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.engine.command(&["quit"]);
        self.listener_task.abort();
        mpv_ipc::cleanup(&self.socket);
    }
}

const REQUEST_LIMIT: usize = 64 * 1024;

// read_until is cancellation-safe when the buffer survives select! iterations.
// Cap the read itself so a missing newline cannot grow the buffer indefinitely.
async fn read_request(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> Result<bool, String> {
    use tokio::io::AsyncReadExt;
    let remaining = REQUEST_LIMIT + 2 - line.len();
    reader
        .take(remaining as u64)
        .read_until(b'\n', line)
        .await
        .map_err(|e| e.to_string())?;
    if line.is_empty() {
        return Ok(false);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    if line.len() > REQUEST_LIMIT {
        return Err("mpv IPC request exceeds the size limit".into());
    }
    Ok(true)
}

async fn serve_client(
    stream: Stream,
    engine: Arc<Engine>,
    mut events: broadcast::Receiver<Json>,
) -> Result<(), String> {
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        tokio::select! {
            result = read_request(&mut reader,&mut line) => {
                if !result? {return Ok(());}
                let parsed=serde_json::from_slice::<Json>(&line);
                line.clear();
                let request = match parsed {
                    Ok(request) => request,
                    Err(_) => {
                        write_response(&mut writer, None, Err("invalid command".into())).await?;
                        continue;
                    }
                };
                let request_id = request.get("request_id").cloned();
                let command = request["command"].as_array().ok_or("missing command")?;
                let args: Vec<String> = command.iter().map(command_arg).collect::<Result<_, _>>()?;
                if args.first().is_some_and(|name| name == "loadfile") {
                    handle_loadfile(engine.clone(), &mut events, &mut writer, request_id, &args).await?;
                } else {
                    let result = execute(engine.clone(), args).await;
                    write_response(&mut writer, request_id, result).await?;
                }
            }
            event = events.recv() => match event {
                Ok(event) => write_json_line(&mut writer, &event).await?,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    write_json_line(&mut writer, &json!({"event":"queue-overflow"})).await?;
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            }
        }
    }
}

async fn handle_loadfile(
    engine: Arc<Engine>,
    events: &mut broadcast::Receiver<Json>,
    writer: &mut (impl AsyncWriteExt + Unpin),
    request_id: Option<Json>,
    args: &[String],
) -> Result<(), String> {
    if args.len() != 3 || args[2] != "replace" || !valid_load_target(&args[1]) {
        write_response(writer, request_id, Err("invalid loadfile command".into())).await?;
        return Ok(());
    }
    let owned_args = args.to_vec();
    let result = tokio::task::spawn_blocking(move || {
        let borrowed: Vec<_> = owned_args.iter().map(String::as_str).collect();
        engine.command(&borrowed)
    })
    .await
    .map_err(|error| error.to_string())?;
    if let Err(error) = result {
        write_response(writer, request_id, Err(error)).await?;
        return Ok(());
    }

    let loaded = tokio::time::timeout(Duration::from_secs(18), async {
        loop {
            let event = events
                .recv()
                .await
                .map_err(|error| format!("mpv event stream: {error}"))?;
            if event["event"] == "start-file" {
                let entry_id = event["playlist_entry_id"]
                    .as_i64()
                    .ok_or("mpv omitted playlist entry ID")?;
                write_json_line(writer, &event).await?;
                return Ok(entry_id);
            }
            write_json_line(writer, &event).await?;
        }
    })
    .await
    .map_err(|_| "mpv did not start the requested file".to_owned())?;
    write_response(
        writer,
        request_id,
        loaded.map(|entry| json!({"playlist_entry_id":entry})),
    )
    .await
}

fn valid_load_target(value: &str) -> bool {
    if value.len() > 16 * 1024 {
        return false;
    }
    if crate::player::valid_media_url(value) {
        return true;
    }
    url::Url::parse(value).is_ok_and(|url| {
        (url.scheme() == "file"
            && url.host_str().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.to_file_path().is_ok_and(|path| path.is_absolute()))
            || crate::media_relay::valid_local_media_url(&url)
    })
}

async fn execute(engine: Arc<Engine>, args: Vec<String>) -> Result<Json, String> {
    let name = args.first().ok_or("empty command")?.as_str();
    match name {
        "observe_property" if args.len() == 3 => {
            let userdata = args[1].parse::<u64>().map_err(|_| "invalid property ID")?;
            if !valid_observation(userdata, &args[2]) {
                return Err("mpv property observation is not allowed".into());
            }
            let format = property_format(&args[2]);
            let engine = engine.clone();
            let property = args[2].clone();
            tokio::task::spawn_blocking(move || engine.observe(userdata, &property, format))
                .await
                .map_err(|error| error.to_string())??;
            Ok(Json::Null)
        }
        "get_property" if args.len() == 2 => {
            if !valid_property(&args[1]) {
                return Err("mpv property read is not allowed".into());
            }
            let engine = engine.clone();
            let property = args[1].clone();
            tokio::task::spawn_blocking(move || engine.get_property(&property).map(value_json))
                .await
                .map_err(|error| error.to_string())?
        }
        "set_property" if args.len() == 3 => {
            let value: Json = serde_json::from_str(&args[2]).unwrap_or_else(|_| json!(args[2]));
            validate_property_write(&args[1], &value)?;
            let value = json_value(&value)?;
            let engine = engine.clone();
            let property = args[1].clone();
            tokio::task::spawn_blocking(move || engine.set_property_value(&property, &value))
                .await
                .map_err(|error| error.to_string())??;
            Ok(Json::Null)
        }
        "loadfile" => Err("loadfile should use the confirmed load path".into()),
        "stop" if args.len() == 1 => run_command(engine, args).await,
        "cycle" if args.as_slice() == ["cycle", "pause"] => run_command(engine, args).await,
        "seek"
            if (args.len() == 3 && args[2] == "absolute+exact"
                || args.len() == 4 && args[2] == "absolute" && args[3] == "exact")
                && args[1]
                    .parse::<f64>()
                    .is_ok_and(|v| v.is_finite() && (0.0..=604800.0).contains(&v)) =>
        {
            run_command(engine, args).await
        }
        "neisora-eq" if args.len() == 3 && args[1].len() <= 4096 => {
            let eq: crate::equalizer::Equalizer =
                serde_json::from_str(&args[1]).map_err(|_| "invalid equalizer")?;
            let meter = args[2].parse::<bool>().map_err(|_| "invalid meter flag")?;
            run_command(engine, vec!["af".into(), "set".into(), eq.filters(meter)?]).await
        }
        "af" if args.len() == 3
            && ((args[1] == "add" && args[2] == crate::visualizer::FILTER)
                || (args[1] == "remove" && args[2] == "@neisora")) =>
        {
            run_command(engine, args).await
        }
        _ => Err("mpv command is not allowed".into()),
    }
}

async fn run_command(engine: Arc<Engine>, args: Vec<String>) -> Result<Json, String> {
    tokio::task::spawn_blocking(move || {
        let borrowed: Vec<_> = args.iter().map(String::as_str).collect();
        engine.command(&borrowed)
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok(Json::Null)
}

fn command_arg(value: &Json) -> Result<String, String> {
    match value {
        Json::String(value) if value.len() <= 64 * 1024 => Ok(value.clone()),
        Json::Bool(_) | Json::Number(_) => Ok(value.to_string()),
        Json::Array(_) | Json::Object(_) => {
            serde_json::to_string(value).map_err(|_| "unsupported mpv command argument".into())
        }
        _ => Err("unsupported mpv command argument".into()),
    }
}

fn valid_property(name: &str) -> bool {
    matches!(
        name,
        "audio-device-list"
            | "audio-device"
            | "current-ao"
            | "af-metadata/neisora"
            | "pause"
            | "volume"
            | "time-pos"
            | "duration"
            | "paused-for-cache"
            | "idle-active"
            | "user-agent"
            | "referrer"
            | "http-header-fields"
    )
}

fn valid_observation(userdata: u64, name: &str) -> bool {
    matches!(
        (userdata, name),
        (0, "time-pos")
            | (1, "duration")
            | (2, "pause")
            | (3, "volume")
            | (4, "paused-for-cache")
            | (5, "idle-active")
            | (6, "audio-device-list")
            | (7, "current-ao")
    )
}

fn validate_property_write(name: &str, value: &Json) -> Result<(), String> {
    let safe_header_value =
        |value: &str| value.len() <= 8192 && !value.contains(['\r', '\n', '\0']);
    let valid = match (name, value) {
        ("pause", Json::Bool(_)) => true,
        ("volume-gain", Json::Number(n)) => {
            n.as_f64().is_some_and(|db| (-60.0..=0.0).contains(&db))
        }
        ("volume", Json::Number(number)) => number
            .as_f64()
            .is_some_and(|value| value.is_finite() && (0.0..=100.0).contains(&value)),
        ("audio-device", Json::String(name)) => {
            !name.is_empty() && name.len() <= 1024 && !name.chars().any(char::is_control)
        }
        ("user-agent", Json::String(value)) => safe_header_value(value),
        ("referrer", Json::String(value)) => {
            value == "https://music.youtube.com/" || value.is_empty()
        }
        ("http-header-fields", Json::Array(values)) => {
            values.len() <= 64
                && values
                    .iter()
                    .all(|value| value.as_str().is_some_and(safe_header_value))
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err("mpv property write is invalid or not allowed".into())
    }
}

fn property_format(name: &str) -> i32 {
    match name {
        "time-pos" | "duration" | "volume" => neisora_mpv_engine::FORMAT_DOUBLE,
        "pause" | "paused-for-cache" | "idle-active" => neisora_mpv_engine::FORMAT_FLAG,
        "audio-device-list" => neisora_mpv_engine::FORMAT_NODE,
        _ => neisora_mpv_engine::FORMAT_STRING,
    }
}

fn value_json(value: Value) -> Json {
    match value {
        Value::None => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Integer(value) => json!(value),
        Value::Double(value) => Number::from_f64(value)
            .map(Json::Number)
            .unwrap_or(Json::Null),
        Value::String(value) => json!(value),
        Value::Array(values) => Json::Array(values.into_iter().map(value_json).collect()),
        Value::Map(entries) => Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key, value_json(value)))
                .collect::<Map<_, _>>(),
        ),
    }
}

fn json_value(value: &Json) -> Result<Value, String> {
    match value {
        Json::Null => Ok(Value::None),
        Json::Bool(value) => Ok(Value::Bool(*value)),
        Json::Number(value) => value
            .as_i64()
            .map(Value::Integer)
            .or_else(|| value.as_f64().map(Value::Double))
            .ok_or_else(|| "unsupported mpv property number".into()),
        Json::String(value) => Ok(Value::String(value.clone())),
        Json::Array(values) => values
            .iter()
            .map(json_value)
            .collect::<Result<_, _>>()
            .map(Value::Array),
        Json::Object(values) => values
            .iter()
            .map(|(key, value)| Ok((key.clone(), json_value(value)?)))
            .collect::<Result<_, String>>()
            .map(Value::Map),
    }
}

fn event_json(event: Event) -> Option<Json> {
    match event {
        Event::Shutdown => Some(json!({"event":"shutdown"})),
        Event::StartFile { entry_id } => {
            Some(json!({"event":"start-file","playlist_entry_id":entry_id}))
        }
        Event::FileLoaded => Some(json!({"event":"file-loaded"})),
        Event::EndFile {
            entry_id,
            reason,
            error,
        } => Some(
            json!({"event":"end-file","playlist_entry_id":entry_id,"reason":end_reason(reason),"error":error}),
        ),
        Event::Seek => Some(json!({"event":"seek"})),
        Event::PropertyChange {
            userdata,
            name,
            value,
        } => Some(
            json!({"event":"property-change","id":userdata,"name":name,"data":value_json(value)}),
        ),
        Event::Other { id: 0, .. } => None,
        Event::Other { id: 24, .. } => Some(json!({"event":"queue-overflow"})),
        Event::Other { .. } => None,
    }
}

fn end_reason(reason: i32) -> &'static str {
    match reason {
        0 => "eof",
        2 => "stop",
        3 => "quit",
        4 => "error",
        5 => "redirect",
        _ => "unknown",
    }
}

async fn write_response(
    writer: &mut (impl AsyncWriteExt + Unpin),
    request_id: Option<Json>,
    result: Result<Json, String>,
) -> Result<(), String> {
    let mut response = Map::new();
    if let Some(request_id) = request_id {
        response.insert("request_id".into(), request_id);
    }
    match result {
        Ok(value) => {
            response.insert("error".into(), json!("success"));
            response.insert("data".into(), value);
        }
        Err(error) => {
            response.insert("error".into(), json!(error));
            response.insert("data".into(), Json::Null);
        }
    }
    write_json_line(writer, &Json::Object(response)).await
}

async fn write_json_line(
    writer: &mut (impl AsyncWriteExt + Unpin),
    value: &Json,
) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    writer
        .write_all(&bytes)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn ipc_validation_allows_only_player_commands_and_media_hosts() {
        assert!(valid_observation(0, "time-pos"));
        assert!(validate_property_write("volume-gain", &json!(-36.)).is_ok());
        assert!(validate_property_write("volume-gain", &json!(0.1)).is_err());
        assert!(!valid_observation(0, "pause"));
        assert!(valid_property("audio-device-list"));
        assert!(!valid_property("options"));
        assert!(validate_property_write("pause", &json!(true)).is_ok());
        assert!(validate_property_write("volume", &json!(101)).is_err());
        assert!(validate_property_write("http-header-fields", &json!(["Accept: audio/*"])).is_ok());
        assert!(validate_property_write(
            "http-header-fields",
            &json!(["Accept: ok\r\nInjected: bad"])
        )
        .is_err());
        assert!(valid_load_target(
            "https://rr1---sn.googlevideo.com/videoplayback?id=x"
        ));
        assert!(valid_load_target(
            "http://127.0.0.1:45678/0123456789abcdef0123456789abcdef"
        ));
        assert!(!valid_load_target(
            "http://127.0.0.1:45678/0123456789abcdef0123456789abcdef?url=https://attacker.example"
        ));
        assert!(!valid_load_target(
            "http://localhost:45678/0123456789abcdef0123456789abcdef"
        ));
        #[cfg(unix)]
        assert!(valid_load_target("file:///tmp/audio%20file.wav"));
        #[cfg(windows)]
        assert!(valid_load_target("file:///C:/Music/audio%20file.wav"));
        assert!(!valid_load_target("https://attacker.example/audio"));
        assert!(!valid_load_target("file://relative/audio.wav"));
        assert!(!valid_load_target("file://server/share/audio.wav"));
    }

    fn silent_wav(path: &Path) {
        let samples = 24_000u32;
        let data_size = samples * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((data_size + 36).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8_000u32.to_le_bytes());
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_size.to_le_bytes());
        bytes.resize(44 + data_size as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    async fn response_for(
        lines: &mut tokio::io::Lines<BufReader<Stream>>,
        request_id: u64,
    ) -> Json {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let value: Json = serde_json::from_str(&line).unwrap();
            if value["request_id"] == request_id {
                return value;
            }
        }
    }

    #[tokio::test]
    async fn bounded_request_survives_interrupted_reads_and_keeps_following_lines() {
        let (mut writer, reader) = tokio::io::duplex(128);
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        writer.write_all(b"first").await.unwrap();
        tokio::select! {
            biased;
            _ = read_request(&mut reader,&mut line) => panic!("incomplete request"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(line, b"first");
        writer.write_all(b" rest\r\nnext\n").await.unwrap();
        assert!(read_request(&mut reader, &mut line).await.unwrap());
        assert_eq!(line, b"first rest");
        line.clear();
        assert!(read_request(&mut reader, &mut line).await.unwrap());
        assert_eq!(line, b"next");
    }

    #[tokio::test]
    async fn unterminated_request_is_bounded_before_parsing() {
        let input = vec![b'x'; REQUEST_LIMIT * 4];
        let mut reader = input.as_slice();
        let mut line = Vec::new();
        assert!(read_request(&mut reader, &mut line).await.is_err());
        assert_eq!(line.len(), REQUEST_LIMIT + 2);
        assert_eq!(reader.len(), input.len() - line.len());
    }

    #[tokio::test]
    async fn local_ipc_adapter_preserves_confirmed_load_and_observed_state() {
        let directory = std::env::temp_dir().join(format!(
            "neisora-native-ipc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let socket = mpv_ipc::endpoint(&directory);
        let file = directory.join("silent fixture.wav");
        silent_wav(&file);
        let file_url = url::Url::from_file_path(&file).unwrap().to_string();
        let server = Server::start(
            socket.clone(),
            vec![("ao".into(), "null".into()), ("vo".into(), "null".into())],
        )
        .await
        .unwrap();

        let mut connection = mpv_ipc::connect(&socket).await.unwrap();
        connection
            .write_all(
                format!(
                    "{}\n{}\n",
                    json!({"command":["observe_property",1,"duration"],"request_id":1}),
                    json!({"command":["loadfile",file_url,"replace"],"request_id":2})
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut lines = BufReader::new(connection).lines();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut started = None;
        let mut confirmed = None;
        let mut loaded = false;
        let mut duration_observed = false;
        while tokio::time::Instant::now() < deadline {
            let line = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                .await
                .map_err(|_| "native IPC response timed out")
                .unwrap()
                .unwrap()
                .unwrap();
            let event: Json = serde_json::from_str(&line).unwrap();
            if event["request_id"] == 2 && event["error"] == "success" {
                confirmed = event["data"]["playlist_entry_id"].as_i64();
            }
            if event["event"] == "start-file" {
                started = event["playlist_entry_id"].as_i64();
            }
            if event["event"] == "file-loaded" {
                loaded = true;
            }
            if event["event"] == "property-change" && event["name"] == "duration" {
                duration_observed = event["data"].as_f64().is_some_and(|value| value > 0.9);
            }
            if loaded && duration_observed && confirmed.is_some() {
                break;
            }
        }
        assert_eq!(
            started, confirmed,
            "load confirmation must match start-file ID"
        );
        assert!(loaded, "adapter must wait for FILE_LOADED");
        for (request_id, gain) in [(81, -60.), (82, -6.02), (83, 0.)] {
            let cmd =
                json!({"command":["set_property","volume-gain",gain],"request_id":request_id});
            lines
                .get_mut()
                .write_all(format!("{cmd}\n").as_bytes())
                .await
                .unwrap();
            assert_eq!(
                response_for(&mut lines, request_id).await["error"],
                "success"
            );
        }
        assert!(
            duration_observed,
            "observed properties must flow through IPC"
        );
        lines
            .get_mut()
            .write_all(
                format!(
                    "{}\n",
                    json!({"command":["set_property","pause",true],"request_id":3})
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(response_for(&mut lines, 3).await["error"], "success");
        lines
            .get_mut()
            .write_all(
                format!(
                    "{}\n",
                    json!({"command":["get_property","pause"],"request_id":4})
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(response_for(&mut lines, 4).await["data"], true);
        lines
            .get_mut()
            .write_all(
                format!(
                    "{}\n",
                    json!({"command":["seek",0.5,"absolute+exact"],"request_id":5})
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(response_for(&mut lines, 5).await["error"], "success");
        // A paused null audio output can continue reporting its last buffered
        // playback timestamp after accepting the seek. Resume so time-pos reflects
        // the exact seek target rather than the pre-seek audio clock.
        lines
            .get_mut()
            .write_all(
                format!(
                    "{}\n",
                    json!({"command":["set_property","pause",false],"request_id":6})
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(response_for(&mut lines, 6).await["error"], "success");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        let mut request_id = 7;
        loop {
            lines
                .get_mut()
                .write_all(
                    format!(
                        "{}\n",
                        json!({"command":["get_property","time-pos"],"request_id":request_id})
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let position = response_for(&mut lines, request_id).await["data"]
                .as_f64()
                .unwrap();
            if (0.45..=0.6).contains(&position) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "seek landed at {position}"
            );
            request_id += 1;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(lines);
        server.shutdown().await;
        std::fs::remove_dir_all(directory).unwrap();
    }
}
