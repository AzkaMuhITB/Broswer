//! Siklus hidup browser: membuka jendela dan keluar saat tab terakhir ditutup.

use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use cef::*;

use crate::{Config, prefs, switch_value};

pub fn new_app(config: Config) -> App {
    LincahApp::new(LincahBrowserProcess::new(
        config,
        LincahClient::new(LincahLifeSpan::new(Arc::default(), Cell::new(false))),
    ))
}

wrap_app! {
    struct LincahApp {
        browser_process: BrowserProcessHandler,
    }

    impl App {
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
