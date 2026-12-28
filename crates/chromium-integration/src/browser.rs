//! Siklus hidup browser: membuka jendela dan keluar saat tab terakhir ditutup.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc as Shared,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use cef::*;

use crate::{Config, bridge, prefs, switch_value};

/// Request context profil utama yang membawa jembatan ke Rust.
///
/// Context global CEF tidak bisa diberi handler, jadi dipakai context lain
/// dengan penyimpanan yang sama. Service worker hanya terlayani selama context
/// ini hidup, dan harus dilepas sebelum CEF dimatikan.
type BridgeContext = Shared<RefCell<Option<RequestContext>>>;

pub fn new_app(config: Config) -> App {
    let context = BridgeContext::default();
    let companion = config.companion.as_ref().map(|(dir, _)| dir.clone());
    BroswerApp::new(companion, config.fewer_processes, BroswerBrowserProcess::new(
        config,
        BroswerClient::new(BroswerLifeSpan::new(Arc::default(), Cell::new(false), context.clone())),
        context,
    ))
}

/// Menambah isi switch berbentuk daftar tanpa menimpa yang sudah ada.
fn append_to_list(line: &CommandLine, name: &str, value: &str) {
    let name = CefString::from(name);
    let given = CefString::from(&line.switch_value(Some(&name))).to_string();
    let mut value = value.to_string();
    if !given.is_empty() {
        value = format!("{given},{value}");
        line.remove_switch(Some(&name));
    }
    line.append_switch_with_value(Some(&name), Some(&value.as_str().into()));
}

wrap_app! {
    struct BroswerApp {
        companion: Option<PathBuf>,
        fewer_processes: bool,
        browser_process: BrowserProcessHandler,
    }

    impl App {
        // `process_type` kosong berarti proses browser.
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let is_browser = process_type.is_none_or(|t| t.to_string().is_empty());
            let Some(line) = command_line.filter(|_| is_browser) else { return };
            if let Some(dir) = &self.companion {
                append_to_list(line, "load-extension", &dir.to_string_lossy());
            }
            if self.fewer_processes {
                // Tab dari situs yang sama berbagi proses. Situs berbeda tetap terpisah.
                line.append_switch(Some(&"process-per-site".into()));
                // Proses halaman cadangan, dan panel UI yang dimuat sebelum dibuka.
                append_to_list(line, "disable-features", "SpareRendererForSitePerProcess,PreloadTopChromeWebUI");
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(self.browser_process.clone())
        }
    }
}

wrap_browser_process_handler! {
    struct BroswerBrowserProcess {
        config: Config,
        client: Client,
        context: BridgeContext,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            if let Some(Err(error)) = self.config.savers.map(prefs::set_savers) {
                self.config.log_error(&format!("hemat daya tidak dapat diatur: {error}"));
            }
            if let Some((_, handler)) = &self.config.companion {
                let shared = request_context_cef_create_context_shared(
                    request_context_get_global_context().as_mut(),
                    Some(&mut bridge::new_handler(handler.clone())),
                );
                if shared.is_none() {
                    self.config.log_error("jembatan ekstensi pendamping gagal dibuat");
                }
                self.context.replace(shared);
            }
            let url = command_line_get_global().and_then(|line| switch_value(&line, "url"));
            open_window(&self.config, &self.client, &self.context, url.as_deref().unwrap_or(&self.config.start_url));
        }

        // Aplikasi dijalankan lagi dengan profil yang sama.
        fn on_already_running_app_relaunch(
            &self,
            command_line: Option<&mut CommandLine>,
            _current_directory: Option<&CefString>,
        ) -> i32 {
            let url = command_line.and_then(|line| switch_value(line, "url"));
            open_window(&self.config, &self.client, &self.context, url.as_deref().unwrap_or(&self.config.start_url));
            1
        }

        // Dipakai untuk tab dan jendela yang dibuat dari UI Chromium.
        fn default_client(&self) -> Option<Client> {
            Some(self.client.clone())
        }
    }
}

wrap_client! {
    struct BroswerClient {
        life_span: LifeSpanHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }
    }
}

wrap_life_span_handler! {
    struct BroswerLifeSpan {
        open: Arc<AtomicUsize>,
        quitting: Cell<bool>,
        context: BridgeContext,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, _browser: Option<&mut Browser>) {
            self.open.fetch_add(1, Ordering::Relaxed);
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            if self.open.fetch_sub(1, Ordering::Relaxed) == 1 && !self.quitting.replace(true) {
                self.context.take();
                quit_message_loop();
            }
        }
    }
}

fn open_window(config: &Config, client: &Client, context: &BridgeContext, url: &str) {
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::CHROME,
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    let window_info = window_info.set_as_popup(Default::default(), "Broswer");

    let created = browser_host_create_browser(
        Some(&window_info),
        Some(&mut client.clone()),
        Some(&url.into()),
        Some(&BrowserSettings::default()),
        None,
        context.borrow_mut().as_mut(),
    );
    if created != 1 {
        config.log_error("jendela browser gagal dibuat");
    }
}
