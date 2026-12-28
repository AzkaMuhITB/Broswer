//! Siklus hidup browser: membuka jendela dan keluar saat tab terakhir ditutup.

use std::{
    cell::Cell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use cef::*;

use crate::{Config, bridge, prefs, switch_value};

pub fn new_app(config: Config) -> App {
    let companion = config.companion.as_ref().map(|(dir, _)| dir.clone());
    LincahApp::new(companion, LincahBrowserProcess::new(
        config,
        LincahClient::new(LincahLifeSpan::new(Arc::default(), Cell::new(false))),
    ))
}

wrap_app! {
    struct LincahApp {
        companion: Option<PathBuf>,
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
            if let (true, Some(dir), Some(line)) = (is_browser, &self.companion, command_line) {
                bridge::load_companion(line, dir);
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(self.browser_process.clone())
        }
    }
}

wrap_browser_process_handler! {
    struct LincahBrowserProcess {
        config: Config,
        client: Client,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            if let Err(error) = prefs::set_memory_saver(self.config.memory_saver) {
                self.config.log_error(&format!("Memory Saver tidak dapat diatur: {error}"));
            }
            let url = command_line_get_global().and_then(|line| switch_value(&line, "url"));
            open_window(&self.config, &self.client, url.as_deref().unwrap_or(&self.config.start_url));
        }

        // Aplikasi dijalankan lagi dengan profil yang sama.
        fn on_already_running_app_relaunch(
            &self,
            command_line: Option<&mut CommandLine>,
            _current_directory: Option<&CefString>,
        ) -> i32 {
            let url = command_line.and_then(|line| switch_value(line, "url"));
            open_window(&self.config, &self.client, url.as_deref().unwrap_or(&self.config.start_url));
            1
        }

        fn default_request_context_handler(&self) -> Option<RequestContextHandler> {
            let (_, handler) = self.config.companion.as_ref()?;
            Some(bridge::new_handler(handler.clone()))
        }

        // Dipakai untuk tab dan jendela yang dibuat dari UI Chromium.
        fn default_client(&self) -> Option<Client> {
            Some(self.client.clone())
        }
    }
}

wrap_client! {
    struct LincahClient {
        life_span: LifeSpanHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }
    }
}

wrap_life_span_handler! {
    struct LincahLifeSpan {
        open: Arc<AtomicUsize>,
        quitting: Cell<bool>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, _browser: Option<&mut Browser>) {
            self.open.fetch_add(1, Ordering::Relaxed);
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            if self.open.fetch_sub(1, Ordering::Relaxed) == 1 && !self.quitting.replace(true) {
                quit_message_loop();
            }
        }
    }
}

fn open_window(config: &Config, client: &Client, url: &str) {
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::CHROME,
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    let window_info = window_info.set_as_popup(Default::default(), "Lincah");

    let created = browser_host_create_browser(
        Some(&window_info),
        Some(&mut client.clone()),
        Some(&url.into()),
        Some(&BrowserSettings::default()),
        None,
        None,
    );
    if created != 1 {
        config.log_error("jendela browser gagal dibuat");
    }
}
