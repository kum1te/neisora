//! Small safe wrapper around libmpv's stable client C API.
//!
//! The owner of `Engine` must be the only thread that calls `wait_event`. Other
//! libmpv calls are thread-safe, but this wrapper deliberately exposes `&mut`
//! methods so an application can keep all engine access on one owner thread.

use std::{
    ffi::{c_char, c_double, c_int, c_ulong, c_void, CStr, CString},
    ptr::{self, NonNull},
    time::Duration,
};

#[repr(C)]
struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventStartFile {
    playlist_entry_id: i64,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
}

#[repr(C)]
union MpvNodeData {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double: c_double,
    list: *mut MpvNodeList,
    bytes: *mut c_void,
}

#[repr(C)]
struct MpvNode {
    data: MpvNodeData,
    format: c_int,
}

#[repr(C)]
struct MpvNodeList {
    num: c_int,
    values: *mut MpvNode,
    keys: *mut *mut c_char,
}

#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_client_api_version() -> c_ulong;
    fn mpv_create() -> *mut MpvHandle;
    fn mpv_set_option_string(
        context: *mut MpvHandle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn mpv_initialize(context: *mut MpvHandle) -> c_int;
    fn mpv_command(context: *mut MpvHandle, args: *const *const c_char) -> c_int;
    fn mpv_observe_property(
        context: *mut MpvHandle,
        userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int;
    fn mpv_wait_event(context: *mut MpvHandle, timeout: c_double) -> *const MpvEvent;
    fn mpv_get_property(
        context: *mut MpvHandle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_set_property(
        context: *mut MpvHandle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_set_property_string(
        context: *mut MpvHandle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn mpv_error_string(error: c_int) -> *const c_char;
    fn mpv_free_node_contents(node: *mut MpvNode);
    fn mpv_terminate_destroy(context: *mut MpvHandle);
}

pub const FORMAT_NONE: c_int = 0;
pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;
pub const FORMAT_NODE: c_int = 6;
pub const FORMAT_NODE_ARRAY: c_int = 7;
pub const FORMAT_NODE_MAP: c_int = 8;

const EVENT_SHUTDOWN: c_int = 1;
const EVENT_START_FILE: c_int = 6;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_SEEK: c_int = 20;
const EVENT_PROPERTY_CHANGE: c_int = 22;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Integer(i64),
    Double(f64),
    String(String),
    Array(Vec<Value>),
    Map(Vec<(String, Value)>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Shutdown,
    StartFile {
        entry_id: i64,
    },
    FileLoaded,
    EndFile {
        entry_id: i64,
        reason: i32,
        error: i32,
    },
    Seek,
    PropertyChange {
        userdata: u64,
        name: String,
        value: Value,
    },
    Other {
        id: i32,
        error: i32,
        userdata: u64,
    },
}

pub struct Engine(NonNull<MpvHandle>);

// mpv documents its client API as thread-safe except that only one thread may
// call mpv_wait_event for a given handle. The wrapper exposes wait_event with
// shared access and requires its owner to designate exactly one event thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    /// Create an isolated mpv instance. Options are set before initialization;
    /// mpv config and scripts are disabled unless a caller explicitly opts in.
    pub fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let api = unsafe { mpv_client_api_version() };
        if api >> 16 != 2 {
            return Err(format!("unsupported libmpv API version {api:#x}"));
        }
        let handle = NonNull::new(unsafe { mpv_create() })
            .ok_or_else(|| "mpv_create returned null".to_owned())?;
        let engine = Self(handle);
        for (name, value) in [
            ("config", "no"),
            ("load-scripts", "no"),
            ("terminal", "no"),
            ("ytdl", "no"),
        ]
        .into_iter()
        .chain(options.iter().copied())
        {
            let key = CString::new(name).map_err(|_| "mpv option name contains NUL")?;
            let setting = CString::new(value).map_err(|_| "mpv option value contains NUL")?;
            let result = unsafe {
                mpv_set_option_string(engine.0.as_ptr(), key.as_ptr(), setting.as_ptr())
            };
            // Audio-only mobile builds can omit the scripting subsystem entirely.
            // If present, both script switches must still be disabled successfully.
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                const MPV_ERROR_OPTION_NOT_FOUND: c_int = -5;
                if result == MPV_ERROR_OPTION_NOT_FOUND
                    && value == "no"
                    && matches!(name, "load-scripts" | "ytdl")
                {
                    continue;
                }
            }
            check(result, "mpv_set_option_string")?;
        }
        check(
            unsafe { mpv_initialize(engine.0.as_ptr()) },
            "mpv_initialize",
        )?;
        Ok(engine)
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let values = args
            .iter()
            .map(|arg| CString::new(*arg).map_err(|_| "mpv command contains NUL".to_owned()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<*const c_char> = values.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(ptr::null());
        check(
            unsafe { mpv_command(self.0.as_ptr(), pointers.as_ptr()) },
            "mpv_command",
        )
    }

    pub fn observe(&self, userdata: u64, name: &str, format: i32) -> Result<(), String> {
        let name = CString::new(name).map_err(|_| "mpv property name contains NUL")?;
        check(
            unsafe { mpv_observe_property(self.0.as_ptr(), userdata, name.as_ptr(), format) },
            "mpv_observe_property",
        )
    }

    /// Wait for one event. Call this from exactly one thread per engine.
    pub fn wait_event(&self, timeout: Duration) -> Event {
        let seconds = timeout.as_secs_f64();
        let raw = unsafe { mpv_wait_event(self.0.as_ptr(), seconds) };
        if raw.is_null() {
            return Event::Other {
                id: 0,
                error: -1,
                userdata: 0,
            };
        }
        let event = unsafe { &*raw };
        match event.event_id {
            EVENT_SHUTDOWN => Event::Shutdown,
            EVENT_START_FILE if !event.data.is_null() => {
                let data = unsafe { &*(event.data.cast::<MpvEventStartFile>()) };
                Event::StartFile {
                    entry_id: data.playlist_entry_id,
                }
            }
            EVENT_FILE_LOADED => Event::FileLoaded,
            EVENT_END_FILE if !event.data.is_null() => {
                let data = unsafe { &*(event.data.cast::<MpvEventEndFile>()) };
                Event::EndFile {
                    entry_id: data.playlist_entry_id,
                    reason: data.reason,
                    error: data.error,
                }
            }
            EVENT_SEEK => Event::Seek,
            EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
                let property = unsafe { &*(event.data.cast::<MpvEventProperty>()) };
                let name = c_string(property.name).unwrap_or_default();
                let value = if property.format == FORMAT_NODE && !property.data.is_null() {
                    unsafe { node_value(&*(property.data.cast::<MpvNode>()), 0) }
                } else {
                    unsafe { scalar_value(property.format, property.data) }
                };
                Event::PropertyChange {
                    userdata: event.reply_userdata,
                    name,
                    value,
                }
            }
            _ => Event::Other {
                id: event.event_id,
                error: event.error,
                userdata: event.reply_userdata,
            },
        }
    }

    pub fn get_property(&self, name: &str) -> Result<Value, String> {
        let name = CString::new(name).map_err(|_| "mpv property name contains NUL")?;
        let mut node = MpvNode {
            data: MpvNodeData { int64: 0 },
            format: FORMAT_NONE,
        };
        check(
            unsafe {
                mpv_get_property(
                    self.0.as_ptr(),
                    name.as_ptr(),
                    FORMAT_NODE,
                    (&mut node as *mut MpvNode).cast(),
                )
            },
            "mpv_get_property",
        )?;
        let value = unsafe { node_value(&node, 0) };
        unsafe { mpv_free_node_contents(&mut node) };
        Ok(value)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), String> {
        let name = CString::new(name).map_err(|_| "mpv property name contains NUL")?;
        let value = CString::new(value).map_err(|_| "mpv property value contains NUL")?;
        check(
            unsafe { mpv_set_property_string(self.0.as_ptr(), name.as_ptr(), value.as_ptr()) },
            "mpv_set_property_string",
        )
    }

    pub fn set_property_value(&self, name: &str, value: &Value) -> Result<(), String> {
        let name = CString::new(name).map_err(|_| "mpv property name contains NUL")?;
        let mut storage = NodeStorage::default();
        let mut node = storage.make(value)?;
        check(
            unsafe {
                mpv_set_property(
                    self.0.as_ptr(),
                    name.as_ptr(),
                    FORMAT_NODE,
                    (&mut node as *mut MpvNode).cast(),
                )
            },
            "mpv_set_property",
        )
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { mpv_terminate_destroy(self.0.as_ptr()) }
    }
}

fn check(code: c_int, operation: &str) -> Result<(), String> {
    if code >= 0 {
        return Ok(());
    }
    let message = unsafe { CStr::from_ptr(mpv_error_string(code)) }.to_string_lossy();
    Err(format!("{operation}: {message} ({code})"))
}

unsafe fn scalar_value(format: c_int, data: *mut c_void) -> Value {
    if data.is_null() {
        return Value::None;
    }
    match format {
        FORMAT_STRING => {
            let pointer = *(data.cast::<*mut c_char>());
            Value::String(c_string(pointer).unwrap_or_default())
        }
        FORMAT_FLAG => Value::Bool(*(data.cast::<c_int>()) != 0),
        FORMAT_INT64 => Value::Integer(*(data.cast::<i64>())),
        FORMAT_DOUBLE => Value::Double(*(data.cast::<c_double>())),
        _ => Value::None,
    }
}

unsafe fn node_value(node: &MpvNode, depth: usize) -> Value {
    if depth > 16 {
        return Value::None;
    }
    match node.format {
        FORMAT_NONE => Value::None,
        FORMAT_STRING => Value::String(c_string(node.data.string).unwrap_or_default()),
        FORMAT_FLAG => Value::Bool(node.data.flag != 0),
        FORMAT_INT64 => Value::Integer(node.data.int64),
        FORMAT_DOUBLE => Value::Double(node.data.double),
        FORMAT_NODE_ARRAY | FORMAT_NODE_MAP => {
            let list = node.data.list;
            if list.is_null() {
                return Value::None;
            }
            let list = &*list;
            if list.num < 0 || list.num > 4096 || (list.num > 0 && list.values.is_null()) {
                return Value::None;
            }
            if list.num == 0 {
                return if node.format == FORMAT_NODE_ARRAY {
                    Value::Array(Vec::new())
                } else {
                    Value::Map(Vec::new())
                };
            }
            let values = std::slice::from_raw_parts(list.values, list.num as usize);
            if node.format == FORMAT_NODE_ARRAY {
                Value::Array(
                    values
                        .iter()
                        .map(|value| node_value(value, depth + 1))
                        .collect(),
                )
            } else if list.num > 0 && list.keys.is_null() {
                Value::None
            } else {
                let keys = std::slice::from_raw_parts(list.keys, list.num as usize);
                Value::Map(
                    keys.iter()
                        .zip(values.iter())
                        .map(|(key, value)| {
                            (
                                c_string(*key).unwrap_or_default(),
                                node_value(value, depth + 1),
                            )
                        })
                        .collect(),
                )
            }
        }
        _ => Value::None,
    }
}

fn c_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

#[derive(Default)]
struct NodeStorage {
    strings: Vec<CString>,
    arrays: Vec<Box<[MpvNode]>>,
    key_arrays: Vec<Box<[*mut c_char]>>,
    // libmpv stores these pointers in the parent node during the synchronous call.
    #[allow(clippy::vec_box)]
    lists: Vec<Box<MpvNodeList>>,
}

impl NodeStorage {
    fn make(&mut self, value: &Value) -> Result<MpvNode, String> {
        let node = match value {
            Value::None => MpvNode {
                data: MpvNodeData { int64: 0 },
                format: FORMAT_NONE,
            },
            Value::Bool(value) => MpvNode {
                data: MpvNodeData {
                    flag: i32::from(*value),
                },
                format: FORMAT_FLAG,
            },
            Value::Integer(value) => MpvNode {
                data: MpvNodeData { int64: *value },
                format: FORMAT_INT64,
            },
            Value::Double(value) if value.is_finite() => MpvNode {
                data: MpvNodeData { double: *value },
                format: FORMAT_DOUBLE,
            },
            Value::Double(_) => {
                return Err("mpv property cannot contain a non-finite number".into())
            }
            Value::String(value) => {
                let value =
                    CString::new(value.as_str()).map_err(|_| "mpv property string contains NUL")?;
                let pointer = value.as_ptr() as *mut c_char;
                self.strings.push(value);
                MpvNode {
                    data: MpvNodeData { string: pointer },
                    format: FORMAT_STRING,
                }
            }
            Value::Array(values) => {
                if values.len() > 4096 {
                    return Err("mpv property array is too large".into());
                }
                let children = values
                    .iter()
                    .map(|value| self.make(value))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let pointer = if children.is_empty() {
                    ptr::null_mut()
                } else {
                    children.as_ptr() as *mut MpvNode
                };
                let count = children.len() as c_int;
                self.arrays.push(children);
                self.make_list(pointer, count, ptr::null_mut(), FORMAT_NODE_ARRAY)
            }
            Value::Map(entries) => {
                if entries.len() > 4096 {
                    return Err("mpv property map is too large".into());
                }
                let keys = entries
                    .iter()
                    .map(|(key, _)| {
                        let key = CString::new(key.as_str())
                            .map_err(|_| "mpv property map key contains NUL")?;
                        let pointer = key.as_ptr() as *mut c_char;
                        self.strings.push(key);
                        Ok(pointer)
                    })
                    .collect::<Result<Vec<_>, String>>()?
                    .into_boxed_slice();
                let key_pointer = if keys.is_empty() {
                    ptr::null_mut()
                } else {
                    keys.as_ptr() as *mut *mut c_char
                };
                let children = entries
                    .iter()
                    .map(|(_, value)| self.make(value))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let value_pointer = if children.is_empty() {
                    ptr::null_mut()
                } else {
                    children.as_ptr() as *mut MpvNode
                };
                let count = children.len() as c_int;
                self.key_arrays.push(keys);
                self.arrays.push(children);
                self.make_list(value_pointer, count, key_pointer, FORMAT_NODE_MAP)
            }
        };
        Ok(node)
    }

    fn make_list(
        &mut self,
        values: *mut MpvNode,
        num: c_int,
        keys: *mut *mut c_char,
        format: c_int,
    ) -> MpvNode {
        let mut list = Box::new(MpvNodeList { num, values, keys });
        let pointer: *mut MpvNodeList = &mut *list;
        self.lists.push(list);
        MpvNode {
            data: MpvNodeData { list: pointer },
            format,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        f64::consts::TAU,
        fs::File,
        io::Write,
        time::{Instant, SystemTime, UNIX_EPOCH},
    };

    fn wav(path: &std::path::Path) {
        let rate = 44_100u32;
        let seconds = 3u32;
        let data_len = rate * seconds * 2;
        let mut file = File::create(path).unwrap();
        file.write_all(b"RIFF").unwrap();
        file.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        file.write_all(b"WAVEfmt ").unwrap();
        file.write_all(&16u32.to_le_bytes()).unwrap();
        file.write_all(&1u16.to_le_bytes()).unwrap();
        file.write_all(&1u16.to_le_bytes()).unwrap();
        file.write_all(&rate.to_le_bytes()).unwrap();
        file.write_all(&(rate * 2).to_le_bytes()).unwrap();
        file.write_all(&2u16.to_le_bytes()).unwrap();
        file.write_all(&16u16.to_le_bytes()).unwrap();
        file.write_all(b"data").unwrap();
        file.write_all(&data_len.to_le_bytes()).unwrap();
        for sample in 0..rate * seconds {
            let phase = f64::from(sample) * 440.0 * TAU / f64::from(rate);
            file.write_all(&((phase.sin() * 7000.0) as i16).to_le_bytes())
                .unwrap();
        }
    }

    #[test]
    fn embedded_engine_loads_seeks_and_pauses_synthetic_audio() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("neisora embedded {nonce}.wav"));
        wav(&path);
        let engine = Engine::new(&[("ao", "null"), ("vo", "null")]).unwrap();
        let headers = Value::Array(vec![Value::String("X-Neisora-Test: safe".into())]);
        engine
            .set_property_value("http-header-fields", &headers)
            .unwrap();
        assert_eq!(engine.get_property("http-header-fields"), Ok(headers));
        engine.observe(1, "duration", FORMAT_DOUBLE).unwrap();
        engine
            .command(&["loadfile", path.to_str().unwrap(), "replace"])
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut started = None;
        let mut loaded = false;
        let mut observed_duration = false;
        while Instant::now() < deadline {
            match engine.wait_event(Duration::from_millis(100)) {
                Event::StartFile { entry_id } => started = Some(entry_id),
                Event::FileLoaded => loaded = true,
                Event::PropertyChange {
                    userdata: 1,
                    name,
                    value: Value::Double(duration),
                } if name == "duration" && (2.9..=3.1).contains(&duration) => {
                    observed_duration = true;
                }
                _ => {}
            }
            if loaded && started.is_some() && observed_duration {
                break;
            }
        }
        assert!(loaded, "libmpv did not emit FILE_LOADED");
        assert!(started.is_some(), "libmpv omitted playlist entry identity");
        assert!(
            observed_duration,
            "observed duration event was not delivered"
        );
        assert_eq!(engine.get_property("duration"), Ok(Value::Double(3.0)));
        assert!(matches!(
            engine.get_property("audio-device-list"),
            Ok(Value::Array(_))
        ));
        engine.command(&["seek", "1", "absolute", "exact"]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Ok(Value::Double(position)) = engine.get_property("time-pos") {
                if (0.95..=1.1).contains(&position) {
                    break;
                }
            }
            assert!(Instant::now() < deadline, "exact seek did not reach target");
            std::thread::sleep(Duration::from_millis(20));
        }
        engine.set_property_string("pause", "yes").unwrap();
        assert_eq!(engine.get_property("pause"), Ok(Value::Bool(true)));
        drop(engine);
        std::fs::remove_file(path).unwrap();
    }
}
