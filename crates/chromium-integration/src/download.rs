//! Unduhan lewat jaringan Chromium, termasuk proxy dan sertifikat sistemnya.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::mpsc,
    time::Duration,
};

use cef::*;

use crate::prefs::on_ui_thread;

/// `UR_FLAG_DISABLE_CACHE`. Tipenya di binding berbeda antar sistem.
const DISABLE_CACHE: i32 = 4;

enum Event {
    Data(Vec<u8>),
    Done(Result<(), String>),
}

thread_local! {
    // Hanya di thread UI, tempat semua panggilan balik terjadi.
    static ACTIVE: RefCell<HashMap<u64, Urlrequest>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

wrap_urlrequest_client! {
    struct DownloadClient {
        id: u64,
        events: mpsc::Sender<Event>,
    }

    impl UrlrequestClient {
        fn on_download_data(&self, _request: Option<&mut Urlrequest>, data: *const u8, data_length: usize) {
            if data.is_null() || data_length == 0 {
                return;
            }
            // SAFETY: CEF menjamin `data` berisi `data_length` byte selama panggilan ini.
            let data = unsafe { std::slice::from_raw_parts(data, data_length) };
            let _ = self.events.send(Event::Data(data.to_vec())); // penerima sudah batal
        }

        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let result = match request.map(|r| (r.request_status(), r.response().map(|r| r.status()), r.request_error())) {
                Some((UrlrequestStatus::SUCCESS, Some(200), _)) => Ok(()),
                Some((UrlrequestStatus::SUCCESS, status, _)) => Err(format!("server menjawab {}", status.unwrap_or(0))),
                Some((_, _, error)) => Err(format!("unduhan gagal ({error:?})")),
                None => Err("unduhan gagal".into()),
            };
            let _ = self.events.send(Event::Done(result));
            drop(ACTIVE.with_borrow_mut(|active| active.remove(&self.id)));
        }
    }
}

/// Mengunduh `url` dan menyerahkan isinya bertahap ke `write`. Galat dari
/// `write` membatalkan unduhan. Tidak boleh dipanggil dari thread UI.
pub fn download(url: &str, write: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let (events, receive) = mpsc::channel();
    let url = url.to_string();
    let id = on_ui_thread(move || {
        let id = NEXT.replace(NEXT.get() + 1);
        let request = request_create().ok_or("permintaan gagal dibuat")?;
        request.set_url(Some(&url.as_str().into()));
        request.set_flags(DISABLE_CACHE);
        let started = urlrequest_create(Some(&mut request.clone()), Some(&mut DownloadClient::new(id, events)), None)
            .ok_or("unduhan gagal dimulai")?;
        ACTIVE.with_borrow_mut(|active| active.insert(id, started));
        Ok(id)
    })?;
    let result = loop {
        match receive.recv_timeout(Duration::from_secs(60)) {
            Ok(Event::Data(data)) => {
                if let Err(error) = write(&data) {
                    break Err(error);
                }
            }
            Ok(Event::Done(result)) => return result,
            Err(_) => break Err("unduhan berhenti di tengah jalan".into()),
        }
    };
    on_ui_thread(move || {
        cancel(ACTIVE.with_borrow_mut(|active| active.remove(&id)));
        Ok(())
    })?;
    result
}

fn cancel(requests: impl IntoIterator<Item = Urlrequest>) {
    requests.into_iter().for_each(|request| request.cancel());
}

/// Wajib sebelum CEF dimatikan.
pub fn cancel_all() {
    cancel(ACTIVE.take().into_values());
}
