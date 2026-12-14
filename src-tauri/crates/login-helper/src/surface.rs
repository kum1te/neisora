//! Native controls remain usable if WebKit fails to render the remote page.
use gtk::cairo::{Format, ImageSurface, Surface};
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use webkit2gtk::{
    HardwareAccelerationPolicy, LoadEvent, NetworkError, PolicyError, SettingsExt, WebView,
    WebViewExt,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Loading,
    Ready,
    Failed,
    Crashed,
}

impl Page {
    fn finished(self) -> Self {
        // WebKit emits Finished after load-failed too.
        if self == Self::Loading {
            Self::Ready
        } else {
            self
        }
    }

    fn text(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Loading, false) => "Открываем страницу входа…",
            (Self::Loading, true) => "Opening sign-in page…",
            (Self::Ready, false) => "Если страница пустая, начни вход заново.",
            (Self::Ready, true) => "If the page is blank, restart sign-in.",
            (Self::Failed, false) => "Страница не загрузилась. Проверь подключение.",
            (Self::Failed, true) => "Page failed to load. Check your connection.",
            (Self::Crashed, false) => "Окно входа перестало отвечать. Попробуй ещё раз.",
            (Self::Crashed, true) => "The sign-in page stopped responding. Try again.",
        }
    }
}

// Inspect only the current WebKit viewport in memory. Keep no image, text or
// navigation data. Any visible mark or unsupported surface cancels recovery.
fn empty_viewport(surface: Surface) -> bool {
    let Ok(image) = ImageSurface::try_from(surface) else {
        return false;
    };
    let (w, h) = (image.width(), image.height());
    if w < 32
        || h < 32
        || i64::from(w) * i64::from(h) > 16_777_216
        || !matches!(image.format(), Format::ARgb32 | Format::Rgb24)
    {
        return false;
    }
    let stride = image.stride() as usize;
    let mut empty = false;
    let result = image.with_data(|bytes| {
        let color = &bytes[..4];
        empty = bytes.chunks_exact(stride).all(|row| {
            row[..w as usize * 4]
                .chunks_exact(4)
                .all(|pixel| pixel == color)
        });
    });
    result.is_ok() && empty
}

#[derive(Default)]
struct Recovery {
    generation: Cell<u64>,
    used: Cell<bool>,
}

impl Recovery {
    fn invalidate(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    fn restart(&self, view: &WebView, start: &str) {
        self.used.set(true);
        self.invalidate();
        if let Some(settings) = WebViewExt::settings(view) {
            settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        }
        // Open the fixed entry point. Never replay a form submission.
        view.load_uri(start);
    }

    fn check(self: &Rc<Self>, view: &WebView, start: &'static str, confirm: bool) {
        if self.used.get() {
            return;
        }
        let generation = self.generation.get();
        let recovery = self.clone();
        let weak = view.downgrade();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            let Some(view) = weak.upgrade() else { return };
            if recovery.generation.get() != generation || view.is_loading() || !view.is_visible() {
                return;
            }
            WebViewExt::snapshot(
                &view,
                webkit2gtk::SnapshotRegion::Visible,
                webkit2gtk::SnapshotOptions::empty(),
                None::<&gio::Cancellable>,
                move |result| {
                    let Some(view) = weak.upgrade() else { return };
                    if recovery.generation.get() != generation
                        || view.is_loading()
                        || !view.is_visible()
                        || !result.is_ok_and(empty_viewport)
                    {
                        return;
                    }
                    if confirm {
                        recovery.restart(&view, start);
                    } else {
                        recovery.check(&view, start, true);
                    }
                },
            );
        });
    }
}

pub(super) fn layout(view: &WebView, english: bool, start: &'static str) -> gtk::Box {
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    footer.set_border_width(10);
    let status = gtk::Label::new(None);
    status.set_line_wrap(true);
    status.set_xalign(0.0);
    status.set_width_chars(18);
    let retry = gtk::Button::with_label(if english {
        "Restart sign-in"
    } else {
        "Начать заново"
    });
    retry.set_tooltip_text(Some(if english {
        "Reload sign-in without hardware acceleration in this window"
    } else {
        "Открыть вход заново без аппаратного ускорения в этом окне"
    }));
    footer.pack_start(&status, true, true, 0);
    footer.pack_end(&retry, false, false, 0);
    layout.pack_start(view, true, true, 0);
    layout.pack_end(&footer, false, false, 0);

    let page = Rc::new(Cell::new(Page::Loading));
    let state = page.clone();
    let state_for_uri = page.clone();
    let update = move |state: Page| {
        page.set(state);
        status.set_text(state.text(english));
    };
    update(Page::Loading);
    let changed = update.clone();
    let recovery = Rc::new(Recovery::default());
    let pending = recovery.clone();
    view.connect_load_changed(move |view, event| match event {
        LoadEvent::Started => {
            pending.invalidate();
            changed(Page::Loading);
        }
        LoadEvent::Finished if state.get() == Page::Loading => {
            changed(state.get().finished());
            pending.check(view, start, false);
        }
        _ => (),
    });
    // Same-document navigation may not emit another load-finished signal.
    let pending = recovery.clone();
    view.connect_uri_notify(move |view| {
        if !view.is_loading() && state_for_uri.get() == Page::Ready {
            pending.invalidate();
            pending.check(view, start, false);
        }
    });
    let failed = update.clone();
    let pending = recovery.clone();
    view.connect_load_failed(move |_, _, _, err| {
        pending.invalidate();
        if err.matches(NetworkError::Cancelled)
            || err.matches(PolicyError::FrameLoadInterruptedByPolicyChange)
        {
            return false;
        }
        failed(Page::Failed);
        true
    });
    let pending = recovery.clone();
    view.connect_web_process_terminated(move |_, _| {
        pending.invalidate();
        update(Page::Crashed);
    });
    let weak = view.downgrade();
    retry.connect_clicked(move |_| {
        if let Some(view) = weak.upgrade() {
            recovery.restart(&view, start);
        }
    });
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_uniform_viewport_can_trigger_a_retry() {
        for format in [Format::ARgb32, Format::Rgb24] {
            let image = ImageSurface::create(format, 91, 73).unwrap();
            let context = gtk::cairo::Context::new(&image).unwrap();
            context.set_source_rgb(1.0, 1.0, 1.0);
            context.paint().unwrap();
            assert!(empty_viewport(image.as_ref().clone()));
            context.set_source_rgb(0.0, 0.0, 0.0);
            context.rectangle(90.0, 72.0, 1.0, 1.0);
            context.fill().unwrap();
            assert!(!empty_viewport(image.as_ref().clone()));
        }
        let tiny = ImageSurface::create(Format::ARgb32, 1, 1).unwrap();
        assert!(!empty_viewport(tiny.as_ref().clone()));
    }

    #[test]
    fn finish_does_not_hide_failure() {
        assert_eq!(Page::Loading.finished(), Page::Ready);
        for page in [Page::Failed, Page::Crashed] {
            assert_eq!(page.finished(), page);
            for en in [true, false] {
                assert_ne!(page.text(en), Page::Ready.text(en));
            }
        }
    }

    #[test]
    #[ignore = "requires an isolated GTK display and WebKitGTK"]
    fn blank_document_recovers_once_and_leaves_visible_pages_alone() {
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(520, 740);
        let view = WebView::new();
        window.add(&layout(&view, true, "data:text/html,%3Cbody%3E%3C/body%3E"));
        window.show_all();
        let starts = Rc::new(Cell::new(0));
        let count = starts.clone();
        view.connect_load_changed(move |_, event| {
            if event == LoadEvent::Started {
                count.set(count.get() + 1);
            }
        });
        let wait = |ms| {
            let loop_ = gtk::glib::MainLoop::new(None, false);
            let stop = loop_.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                stop.quit()
            });
            loop_.run();
        };
        view.load_html("<body></body>", None);
        wait(2100);
        view.load_html("<body><button>Continue</button></body>", None);
        wait(3700);
        assert_eq!(starts.get(), 2, "stale or visible document retried");
        view.load_html(
            "<body><main style='height:100vh'><input></main></body>",
            None,
        );
        wait(3600);
        assert_eq!(starts.get(), 3, "visible form retried");
        view.load_html(
            "<body><main style='height:100vh'><div style='opacity:0'><button>hidden</button></div></main></body>",
            None,
        );
        wait(3800);
        assert_eq!(starts.get(), 5, "expected exactly one recovery");
        wait(3600);
        assert_eq!(starts.get(), 5, "recovery loop");
        window.close();
    }
}
