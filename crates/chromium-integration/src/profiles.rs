//! Request context tiap profil yang sedang dibuka.
//!
//! CEF hanya melayani service worker ekstensi pendamping selama ada context
//! dengan handler jembatan untuk profil itu. Profil tambahan dibuat dan dibuka
//! dari UI Chromium, jadi baru diketahui saat jendelanya muncul. Semua fungsi
//! di sini hanya untuk thread UI.

use std::{cell::RefCell, collections::HashMap, path::Path};

use cef::*;

use crate::bridge::{self, Handler};

#[derive(Default)]
struct Profiles {
    /// Folder profil yang dibuka saat mulai.
    main: String,
    contexts: HashMap<String, RequestContext>,
    /// Profil tiap browser (tab) yang terbuka.
    browsers: HashMap<i32, String>,
}

thread_local! {
    static OPEN: RefCell<Profiles> = RefCell::default();
}

/// Context profil yang dibuka saat mulai, dibuat sebelum jendela pertama.
pub fn open_main(profile: &str, handler: &Handler) -> bool {
    OPEN.with_borrow_mut(|open| open.main = profile.into());
    request_context_get_global_context().is_some_and(|context| connect(profile, context, handler))
}

fn connect(profile: &str, mut context: RequestContext, handler: &Handler) -> bool {
    // Context yang sudah ada tidak bisa diberi handler, jadi dipakai context
    // lain dengan penyimpanan yang sama.
    let shared = request_context_cef_create_context_shared(
        Some(&mut context),
        Some(&mut bridge::new_handler(profile.into(), handler.clone())),
    );
    let connected = shared.is_some();
    if let Some(shared) = shared {
        OPEN.with_borrow_mut(|open| open.contexts.insert(profile.into(), shared));
    }
    connected
}

/// Mencatat browser baru dan menyambungkan profilnya bila belum.
pub fn browser_opened(browser: &Browser, handler: &Handler) {
    let Some(context) = browser.host().and_then(|host| host.request_context()) else { return };
    let path = CefString::from(&context.cache_path()).to_string();
    // Kosong untuk jendela penyamaran dan tamu, yang memang tidak dilayani.
    let Some(profile) = Path::new(&path).file_name().and_then(|name| name.to_str()) else { return };
    let known = OPEN.with_borrow_mut(|open| {
        open.browsers.insert(browser.identifier(), profile.into());
        open.contexts.contains_key(profile)
    });
    if !known {
        connect(profile, context, handler);
    }
}

/// Melepas profil tambahan setelah browser terakhirnya tertutup.
pub fn browser_closed(browser: &Browser) {
    let released = OPEN.with_borrow_mut(|open| {
        let profile = open.browsers.remove(&browser.identifier())?;
        let unused = profile != open.main && !open.browsers.values().any(|p| *p == profile);
        unused.then(|| open.contexts.remove(&profile)).flatten()
    });
    drop(released); // di luar pinjaman: CEF bisa memanggil balik
}

pub fn context(profile: &str) -> Option<RequestContext> {
    OPEN.with_borrow(|open| open.contexts.get(profile).cloned())
}

/// Browser milik `profile` yang memenuhi `wanted`.
pub fn find(profile: &str, wanted: impl Fn(&Browser) -> bool) -> Option<Browser> {
    // Disalin dulu: CEF bisa memanggil balik ke modul ini.
    let ids: Vec<i32> = OPEN.with_borrow(|open| {
        open.browsers.iter().filter(|(_, p)| *p == profile).map(|(id, _)| *id).collect()
    });
    ids.into_iter().filter_map(browser_host_get_browser_by_identifier).find(|browser| wanted(browser))
}

/// Wajib sebelum CEF dimatikan.
pub fn close_all() {
    drop(OPEN.take());
}
