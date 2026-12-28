//! Menjalankan skrip di halaman bawaan Chromium yang sedang terbuka, untuk API
//! yang hanya diberikan Chromium ke halamannya sendiri.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use cef::*;

use crate::{prefs::on_ui_thread, profiles};

const LOADING: Duration = Duration::from_secs(15);

thread_local! {
    // Hanya di thread UI. Pengamat lepas saat pendaftarannya dibuang.
    static OBSERVERS: RefCell<HashMap<u64, Registration>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// Nomor pesan dan jawabannya; `None` bila halamannya tertutup.
type Reply = Option<(i32, Vec<u8>)>;

wrap_dev_tools_message_observer! {
    struct PageObserver {
        replies: mpsc::Sender<Reply>,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: i32,
            _success: i32,
            result: Option<&[u8]>,
        ) {
            let _ = self.replies.send(Some((message_id, result.unwrap_or_default().to_vec())));
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            let _ = self.replies.send(None);
        }
    }
}

/// Menjalankan `script` di halaman `url` milik `profile` dan mengembalikan jawaban
/// `Runtime.evaluate` sebagai JSON. Menunggu halamannya selesai dimuat, lalu paling
/// lama `limit`. Tidak boleh dipanggil dari thread UI.
pub fn run_in_page(profile: &str, url: &str, script: &str, limit: Duration) -> Result<String, String> {
    let (replies, receive) = mpsc::channel();
    let started = Instant::now();
    let (observer, message) = loop {
        let attempt = {
            let (profile, url, script) = (profile.to_string(), url.to_string(), script.to_string());
            let replies = replies.clone();
            on_ui_thread(move || evaluate(&profile, &url, &script, replies))?
        };
        if let Some(sent) = attempt {
            break sent;
        }
        if started.elapsed() > LOADING {
            return Err(format!("halaman {url} tidak terbuka"));
        }
        thread::sleep(Duration::from_millis(200));
    };
    let started = Instant::now();
    let result = loop {
        match receive.recv_timeout(limit.saturating_sub(started.elapsed())) {
            Ok(Some((id, reply))) if id == message => {
                break String::from_utf8(reply).map_err(|_| "jawaban halaman rusak".into());
            }
            Ok(Some(_)) => {}
            Ok(None) => break Err("halamannya ditutup sebelum selesai".into()),
            Err(_) => break Err("halamannya terlalu lama menjawab".into()),
        }
    };
    on_ui_thread(move || {
        drop(OBSERVERS.with_borrow_mut(|open| open.remove(&observer)));
        Ok(())
    })?;
    result
}

/// `None` bila halamannya belum siap.
fn evaluate(
    profile: &str,
    url: &str,
    script: &str,
    replies: mpsc::Sender<Reply>,
) -> Result<Option<(u64, i32)>, String> {
    let ready = |browser: &Browser| {
        let here = browser.main_frame().map(|frame| CefString::from(&frame.url()).to_string());
        browser.is_loading() == 0 && here.is_some_and(|here| here.starts_with(url))
    };
    let Some(host) = profiles::find(profile, ready).and_then(|browser| browser.host()) else { return Ok(None) };
    let params = dictionary_value_create().ok_or("dictionary_value_create gagal")?;
    params.set_string(Some(&"expression".into()), Some(&script.into()));
    for flag in ["awaitPromise", "returnByValue", "userGesture"] {
        params.set_bool(Some(&flag.into()), 1);
    }
    let registration = host
        .add_dev_tools_message_observer(Some(&mut PageObserver::new(replies)))
        .ok_or("halaman tidak dapat diamati")?;
    let message = host.execute_dev_tools_method(0, Some(&"Runtime.evaluate".into()), Some(&mut params.clone()));
    if message == 0 {
        return Err("skrip tidak dapat dijalankan di halaman".into());
    }
    let observer = NEXT.replace(NEXT.get() + 1);
    OBSERVERS.with_borrow_mut(|open| open.insert(observer, registration));
    Ok(Some((observer, message)))
}

/// Wajib sebelum CEF dimatikan.
pub fn close_all() {
    drop(OBSERVERS.take());
}
