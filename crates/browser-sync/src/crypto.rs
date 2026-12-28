//! Format berkas: MAGIC | salt (16) | nonce (24) | ciphertext XChaCha20-Poly1305.
//! Header ikut diautentikasi. Kunci diturunkan dari kata sandi dengan Argon2id.

use std::collections::HashMap;

use argon2::Argon2;
use chacha20poly1305::{
    Key, KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};

const MAGIC: &[u8; 8] = b"LNCHSYN1";
const SALT: usize = 16;
const NONCE: usize = 24;
const HEADER: usize = MAGIC.len() + SALT + NONCE;

pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("pembangkit acak: {e}"))?;
    Ok(bytes)
}

/// Kata sandi beserta kunci yang sudah diturunkan. Argon2 sengaja lambat,
/// jadi hasil per salt disimpan selama aplikasi berjalan.
pub struct Keys {
    passphrase: String,
    cache: HashMap<[u8; SALT], Key>,
}

impl Keys {
    pub fn new(passphrase: String) -> Self {
        Self { passphrase, cache: HashMap::new() }
    }

    fn cipher(&mut self, salt: [u8; SALT]) -> Result<XChaCha20Poly1305, String> {
        if let Some(key) = self.cache.get(&salt) {
            return Ok(XChaCha20Poly1305::new(key));
        }
        let mut key = Key::default();
        Argon2::default()
            .hash_password_into(self.passphrase.as_bytes(), &salt, &mut key)
            .map_err(|e| format!("penurunan kunci: {e}"))?;
        self.cache.insert(salt, key);
        Ok(XChaCha20Poly1305::new(&key))
    }

    pub fn seal(&mut self, salt: [u8; SALT], plain: &[u8]) -> Result<Vec<u8>, String> {
        let nonce = random::<NONCE>()?;
        let mut out = [MAGIC.as_slice(), &salt, &nonce].concat();
        let sealed = self
            .cipher(salt)?
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &out })
            .map_err(|_| "enkripsi gagal")?;
        out.extend(sealed);
        Ok(out)
    }

    pub fn open(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        if data.len() < HEADER || &data[..MAGIC.len()] != MAGIC {
            return Err("bukan berkas sinkronisasi Broswer".into());
        }
        let (header, body) = data.split_at(HEADER);
        let salt = header[MAGIC.len()..][..SALT].try_into().expect("panjang tetap");
        self.cipher(salt)?
            .decrypt(XNonce::from_slice(&header[MAGIC.len() + SALT..]), Payload { msg: body, aad: header })
            .map_err(|_| "kata sandi salah atau berkas rusak".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_passphrase_opens_untampered_data() {
        let mut keys = Keys::new("benar".into());
        let sealed = keys.seal([7; SALT], b"rahasia").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"rahasia"));
        assert_eq!(keys.open(&sealed).unwrap(), b"rahasia");
        assert!(Keys::new("salah".into()).open(&sealed).is_err());
        for i in [0, 10, 30, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(keys.open(&bad).is_err(), "byte {i}");
        }
        assert!(keys.open(&sealed[..20]).is_err());
    }
}
