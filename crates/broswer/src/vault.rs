//! Perlindungan kata sandi sinkronisasi di disk.

use browser_sync::Vault;

pub struct SystemVault;

#[cfg(windows)]
impl Vault for SystemVault {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        dpapi(plain, true)
    }
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        dpapi(sealed, false)
    }
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    let source = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).map_err(|_| "data terlalu besar")?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: `source` menunjuk ke `input` yang hidup selama panggilan dan hanya
    // dibaca; `out` diisi Windows bila berhasil.
    let ok = unsafe {
        if protect {
            CryptProtectData(&source, null(), null(), null(), null(), flags, &mut out)
        } else {
            CryptUnprotectData(&source, null_mut(), null(), null(), null(), flags, &mut out)
        }
    };
    if ok == 0 {
        return Err(format!("DPAPI: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: panggilan berhasil, jadi `out` menunjuk `cbData` byte milik kita
    // yang harus dibebaskan dengan LocalFree.
    unsafe {
        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(data)
    }
}

/// Rilis hanya untuk Windows. Tanpa penyimpanan rahasia yang aman,
/// sinkronisasi ditolak alih-alih menyimpan kata sandi apa adanya.
#[cfg(not(windows))]
impl Vault for SystemVault {
    fn protect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("sinkronisasi baru tersedia di Windows".into())
    }
    fn unprotect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("sinkronisasi baru tersedia di Windows".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let sealed = SystemVault.protect(b"rahasia").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"rahasia"));
        assert_eq!(SystemVault.unprotect(&sealed).unwrap(), b"rahasia");
        assert!(SystemVault.unprotect(b"rusak").is_err());
    }
}
