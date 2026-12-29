//! Restricted, ephemeral Google login surface. The only session export is the
//! private stdout pipe to the native parent; remote pages have no application IPC.
#[cfg(target_os = "linux")]
mod surface;
#[cfg(target_os = "linux")]
mod linux {
    use gtk::{glib, prelude::*};
    use std::{cell::Cell, io::Write, rc::Rc, time::Duration};
    use webkit2gtk::{
        CookieManagerExt, NavigationPolicyDecisionExt, PolicyDecisionExt, SettingsExt,
        URIRequestExt, WebViewExt, WebsiteDataManagerExt,
    };

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::FileTypeExt;
        if !std::fs::metadata("/proc/self/fd/1")?.file_type().is_fifo() {
            return Err("private session pipe required".into());
        }
        glib::set_prgname(Some("local.kumite.vesper.login"));
        gtk::init()?;
        let manager = webkit2gtk::WebsiteDataManager::builder()
            .is_ephemeral(true)
            .build();
        let context = webkit2gtk::WebContext::builder()
            .website_data_manager(&manager)
            .build();
        let view = webkit2gtk::WebView::builder().web_context(&context).build();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_user_agent(Some(neisora_core::api::UA));
            // On NVIDIA Wayland use the existing safe graphics preference from
            // the first frame, even when WebKit falls back from DMA-BUF to GL.
            if neisora_core::platform::safe_webkit_renderer() {
                settings.set_hardware_acceleration_policy(
                    webkit2gtk::HardwareAccelerationPolicy::Never,
                );
            }
            settings.set_enable_developer_extras(false);
            settings.set_enable_write_console_messages_to_stdout(false);
        }
        view.connect_decide_policy(|_, decision, kind| {
            if kind == webkit2gtk::PolicyDecisionType::NewWindowAction {
                decision.ignore();
                return true;
            }
            if kind == webkit2gtk::PolicyDecisionType::NavigationAction {
                let allowed = decision
                    .downcast_ref::<webkit2gtk::NavigationPolicyDecision>()
                    .and_then(|decision| decision.navigation_action())
                    .and_then(|action| action.request())
                    .and_then(|request| request.uri())
                    .and_then(|uri| url::Url::parse(&uri).ok())
                    .is_some_and(|url| neisora_core::auth::login_url_allowed(&url));
                if !allowed {
                    decision.ignore();
                    return true;
                }
            }
            false
        });
        let window = gtk::Window::new(gtk::WindowType::Toplevel);

        const START: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com";
        let english = std::env::var("NEISORA_LANGUAGE").as_deref() == Ok("en");
        window.set_title(if english {
            "Sign in to YouTube Music — neisora"
        } else {
            "Вход в YouTube Music — neisora"
        });
        window.set_default_size(520, 740);
        window.add(&super::surface::layout(&view, english, START));
        window.connect_delete_event(|_, _| {
            gtk::main_quit();
            glib::Propagation::Proceed
        });
        let pending = Rc::new(Cell::new(false));
        let done = Rc::new(Cell::new(false));
        glib::timeout_add_local(Duration::from_secs(2), {
            let view = view.clone();
            let done = done.clone();
            move || {
                if done.get() {
                    return glib::ControlFlow::Break;
                }
                let at_music = view
                    .uri()
                    .and_then(|uri| url::Url::parse(&uri).ok())
                    .is_some_and(|url| url.host_str() == Some("music.youtube.com"));
                if !at_music || pending.replace(true) {
                    return glib::ControlFlow::Continue;
                }
                let Some(cookies) = manager.cookie_manager() else {
                    pending.set(false);
                    return glib::ControlFlow::Continue;
                };
                let pending = pending.clone();
                let done = done.clone();
                cookies.cookies(
                    "https://music.youtube.com",
                    None::<&gio::Cancellable>,
                    move |result| {
                        pending.set(false);
                        let Ok(cookies) = result else {
                            return;
                        };
                        let mut authenticated = false;
                        let mut jar = String::from("# Netscape HTTP Cookie File\n");
                        for mut cookie in cookies.into_iter().take(256) {
                            let domain = cookie.domain().unwrap_or_default();
                            let path = cookie.path().unwrap_or_else(|| "/".into());
                            let name = cookie.name().unwrap_or_default();
                            let value = cookie.value().unwrap_or_default();
                            let row = neisora_core::auth::youtube_cookies_to_netscape(&[
                                neisora_core::auth::WebCookie {
                                    domain: &domain,
                                    path: &path,
                                    name: &name,
                                    value: &value,
                                    expires_unix: cookie.expires().map(|time| time.to_unix()),
                                    secure: cookie.is_secure(),
                                    http_only: cookie.is_http_only(),
                                },
                            ]);
                            if row.lines().count() > 1 {
                                authenticated |= matches!(
                                    name.as_str(),
                                    "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID"
                                ) && !value.is_empty();
                                jar.extend(
                                    row.lines()
                                        .skip(1)
                                        .flat_map(|line| line.chars().chain(std::iter::once('\n'))),
                                );
                            }
                            if jar.len() > 1024 * 1024 {
                                return;
                            }
                        }
                        if authenticated && !done.replace(true) {
                            let message =
                                serde_json::json!({"protocol":1,"cookies":jar}).to_string();
                            let mut pipe = std::io::stdout().lock();
                            if pipe
                                .write_all(&(message.len() as u32).to_le_bytes())
                                .and_then(|_| pipe.write_all(message.as_bytes()))
                                .and_then(|_| pipe.flush())
                                .is_err()
                            {
                                std::process::exit(1);
                            }
                            gtk::main_quit();
                        }
                    },
                );
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local_once(Duration::from_secs(600), gtk::main_quit);
        view.load_uri(START);
        window.show_all();
        gtk::main();
        Ok(())
    }
}
#[cfg(any(windows, target_os = "macos"))]
mod desktop;
fn main() {
    #[cfg(target_os = "linux")]
    neisora_core::platform::configure_webkit_graphics();
    #[cfg(target_os = "linux")]
    if linux::run().is_err() {
        eprintln!("neisora login surface failed");
        std::process::exit(1);
    }
    #[cfg(any(windows, target_os = "macos"))]
    if desktop::run().is_err() {
        eprintln!("neisora login surface failed");
        std::process::exit(1);
    }
}
