//! Jalur ekstensi pendamping ke kode Rust, di dalam proses browser.
//!
//! Permintaan ke `https://broswer.internal/` dijawab di sini tanpa membuka port
//! dan tanpa keluar ke jaringan. Asal permintaan ditentukan Chromium
//! (`request_initiator`), jadi halaman web tidak bisa memalsukannya.

use std::{path::Path, sync::{Arc, Mutex}};

use cef::*;

/// Ditentukan oleh `key` di companion/manifest.json.
pub const COMPANION_ID: &str = "phkibihidabomfigidpgcijlhnmdeicf";
const PREFIX: &str = "https://broswer.internal/";

/// Menerima jalur dan isi JSON, mengembalikan JSON. Bisa dipanggil dari
/// beberapa thread, tidak pernah dari thread UI.
pub type Handler = Arc<dyn Fn(&str, &[u8]) -> Result<Vec<u8>, String> + Send + Sync>;

/// Menambahkan ekstensi pendamping ke baris perintah proses browser.
pub fn load_companion(command_line: &CommandLine, dir: &Path) {
    let name = CefString::from("load-extension");
    let given = CefString::from(&command_line.switch_value(Some(&name))).to_string();
    let mut value = dir.to_string_lossy().into_owned();
    if !given.is_empty() {
        value = format!("{given},{value}");
        command_line.remove_switch(Some(&name));
    }
    command_line.append_switch_with_value(Some(&name), Some(&value.as_str().into()));
}

pub fn new_handler(handler: Handler) -> RequestContextHandler {
    BridgeContext::new(handler)
}

wrap_request_context_handler! {
    struct BridgeContext {
        handler: Handler,
    }

    impl RequestContextHandler {
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _is_navigation: i32,
            _is_download: i32,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            let url = CefString::from(&request?.url()).to_string();
            let path = url.strip_prefix(PREFIX)?.to_string();
            let allowed = request_initiator.is_some_and(|origin| {
                origin.to_string().trim_end_matches('/') == companion_origin()
            });
            Some(BridgeRequest::new(allowed.then(|| self.handler.clone()), path))
        }
    }
}

wrap_resource_request_handler! {
    struct BridgeRequest {
        handler: Option<Handler>,
        path: String,
    }

    impl ResourceRequestHandler {
        // Bawaan crate `cef` adalah CANCEL, bukan CONTINUE seperti di CEF.
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            ReturnValue::CONTINUE
        }

        fn resource_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            Some(BridgeResponse::new(self.handler.clone(), self.path.clone(), Arc::default()))
        }
    }
}

#[derive(Default)]
struct Reply {
    status: i32,
    body: Vec<u8>,
    sent: usize,
}

wrap_resource_handler! {
    struct BridgeResponse {
        handler: Option<Handler>,
        path: String,
        reply: Arc<Mutex<Reply>>,
    }

    impl ResourceHandler {
        fn open(
            &self,
            request: Option<&mut Request>,
            handle_request: Option<&mut i32>,
            _callback: Option<&mut Callback>,
        ) -> i32 {
            let result = match &self.handler {
                Some(handler) => (handler)(&self.path, &request.map(|r| body(r)).unwrap_or_default()),
                None => Err("ditolak".into()),
            };
            let mut reply = self.reply.lock().unwrap();
            (reply.status, reply.body) = match result {
                Ok(body) => (200, body),
                Err(_) if self.handler.is_none() => (403, b"{}".to_vec()),
                Err(error) => (500, error_json(&error)),
            };
            if let Some(now) = handle_request {
                *now = 1;
            }
            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            let reply = self.reply.lock().unwrap();
            if let Some(response) = response {
                response.set_status(reply.status);
                response.set_mime_type(Some(&"application/json".into()));
                response.set_header_by_name(Some(&"Cache-Control".into()), Some(&"no-store".into()), 1);
                // CEF menerapkan CORS pada jawaban ini juga, tanpa melihat
                // `host_permissions`. Tanpa izin ini fetch dari ekstensi gagal.
                if self.handler.is_some() {
                    response.set_header_by_name(
                        Some(&"Access-Control-Allow-Origin".into()),
                        Some(&companion_origin().as_str().into()),
                        1,
                    );
                }
            }
            if let Some(length) = response_length {
                *length = reply.body.len() as i64;
            }
        }

        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: i32,
            bytes_read: Option<&mut i32>,
            _callback: Option<&mut ResourceReadCallback>,
        ) -> i32 {
            let mut reply = self.reply.lock().unwrap();
            let n = (reply.body.len() - reply.sent).min(bytes_to_read.max(0) as usize);
            // SAFETY: CEF menjamin `data_out` memuat `bytes_to_read` byte.
            unsafe { std::ptr::copy_nonoverlapping(reply.body[reply.sent..].as_ptr(), data_out, n) };
            reply.sent += n;
            if let Some(read) = bytes_read {
                *read = n as i32;
            }
            i32::from(n > 0)
        }
    }
}

fn companion_origin() -> String {
    format!("chrome-extension://{COMPANION_ID}")
}

fn body(request: &Request) -> Vec<u8> {
    let Some(data) = request.post_data() else { return Vec::new() };
    // `elements` mengisi sebanyak panjang vektor yang diberikan.
    let mut elements = vec![None; data.element_count()];
    data.elements(Some(&mut elements));
    let mut out = Vec::new();
    for element in elements.into_iter().flatten() {
        let mut chunk = vec![0; element.bytes_count()];
        let n = element.bytes(chunk.len(), chunk.as_mut_ptr());
        out.extend_from_slice(&chunk[..n]);
    }
    out
}

fn error_json(message: &str) -> Vec<u8> {
    let mut out = String::from("{\"error\":\"");
    for c in message.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push_str("\"}");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    #[test]
    fn error_text_stays_valid_json() {
        let json = super::error_json("C:\\a \"b\"\n");
        assert_eq!(json, br#"{"error":"C:\\a \"b\" "}"#);
    }
}
