//! Dedicated sign-in process. The webview has no player bindings.
use neisora_core::auth::{login_url_allowed, youtube_cookies_to_netscape, WebCookie};
use std::{
    io::Write,
    time::{Duration, Instant},
};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::WindowBuilder,
};
use wry::{NewWindowResponse, WebView, WebViewBuilder};

#[cfg(windows)]
fn private_pipe() -> bool {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
        System::Console::{GetStdHandle, STD_OUTPUT_HANDLE},
    };
    unsafe { GetFileType(GetStdHandle(STD_OUTPUT_HANDLE)) == FILE_TYPE_PIPE }
}
#[cfg(target_os = "macos")]
fn private_pipe() -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata("/dev/fd/1").is_ok_and(|m| m.file_type().is_fifo())
}

fn session(view: &WebView) -> Option<String> {
    let url = url::Url::parse(&view.url().ok()?).ok()?;
    if !login_url_allowed(&url)
        || !matches!(
            url.host_str(),
            Some(
                "music.youtube.com"
                    | "www.youtube.com"
                    | "youtube.com"
                    | "accounts.youtube.com"
                    | "accounts.google.com"
            )
        )
    {
        return None;
    }
    // WKWebView's URL filter omits parent-domain cookies.
    #[cfg(target_os = "macos")]
    let cookies = view.cookies().ok()?;
    #[cfg(windows)]
    let cookies = view.cookies_for_url("https://music.youtube.com/").ok()?;
    let rows: Vec<_> = cookies
        .iter()
        .filter(|c| {
            matches!(
                c.domain().unwrap_or("").trim_start_matches('.'),
                "youtube.com" | "music.youtube.com"
            )
        })
        .take(256)
        .map(|c| WebCookie {
            domain: c.domain().unwrap_or(""),
            path: c.path().unwrap_or("/"),
            name: c.name(),
            value: c.value(),
            expires_unix: c.expires_datetime().map(|t| t.unix_timestamp()),
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
        })
        .collect();
    let jar = youtube_cookies_to_netscape(&rows);
    if !jar.lines().any(|row| {
        matches!(
            row.split('\t').nth(5),
            Some("SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID")
        ) && !row.ends_with('\t')
    }) {
        return None;
    }
    let message = serde_json::json!({"protocol":1,"cookies":jar}).to_string();
    (message.len() <= 1024 * 1024 + 2048).then_some(message)
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if !private_pipe() {
        return Err("private session pipe required".into());
    }
    let events = EventLoop::new();
    let title = if std::env::var("NEISORA_LANGUAGE").as_deref() == Ok("en") {
        "Sign in to YouTube Music — neisora"
    } else {
        "Вход в YouTube Music — neisora"
    };
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(520., 740.))
        .build(&events)?;
    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(
        std::env::var_os("NEISORA_LOGIN_DATA")
            .ok_or("missing login directory")?
            .into(),
    ));
    #[cfg(windows)]
    let builder = WebViewBuilder::new_with_web_context(&mut context);
    #[cfg(target_os = "macos")]
    let builder = WebViewBuilder::new();
    const LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com";
    let view = builder
        .with_incognito(true)
        .with_general_autofill_enabled(false)
        .with_devtools(false)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_navigation_handler(|s| url::Url::parse(&s).is_ok_and(|u| login_url_allowed(&u)))
        .with_url(LOGIN)
        .build(&window)?;
    let deadline = Instant::now() + Duration::from_secs(600);
    let mut next = Instant::now();
    events.run(move |event, _, flow| {
        let _keep_alive = &window;
        if matches!(
            event,
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
        ) || Instant::now() >= deadline
        {
            *flow = ControlFlow::Exit;
            return;
        }
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_secs(2);
            if let Some(message) = session(&view) {
                let mut pipe = std::io::stdout().lock();
                let _ = pipe
                    .write_all(&(message.len() as u32).to_le_bytes())
                    .and_then(|_| pipe.write_all(message.as_bytes()))
                    .and_then(|_| pipe.flush());
                *flow = ControlFlow::Exit;
                return;
            }
        }
        *flow = ControlFlow::WaitUntil(next);
    })
}
