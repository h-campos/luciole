//! Requête HTTPS minimale avec le client de Windows : ni bibliothèque TLS embarquée, ni connexion gardée ouverte.

use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// Gzip seul : avec « deflate » en plus, la lecture de certains serveurs échoue (E_ABORT).
const DECOMPRESS_GZIP: u32 = 1;

struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(raw: *mut core::ffi::c_void) -> Result<Self> {
        if raw.is_null() { Err(Error::from_thread()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { _ = WinHttpCloseHandle(self.0) };
    }
}

/// Outlook n'annonce pas une erreur : il redirige vers une page « …?httpCode=404 », dont le propre code ne veut rien dire.
fn final_code(request: &Handle) -> Option<u32> {
    let mut url = [0u16; 2048];
    let mut size = size_of_val(&url) as u32;
    unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, Some(url.as_mut_ptr() as _), &mut size).ok()? };
    let url = String::from_utf16_lossy(&url[..(size as usize / 2).min(url.len())]);
    url.split("httpCode=").nth(1)?.get(..3)?.parse().ok()
}

/// Télécharge `https://{host}{path}` et passe le corps à `sink` au fil de l'eau. Renvoie le code HTTP.
pub fn get(host: &str, path: &str, sink: impl FnMut(&[u8])) -> Result<u32> {
    get_with(host, path, "", sink)
}

/// La même avec des en-têtes, chacun fini par « \r\n ». Ils portent une clé : une redirection, qui l'emmènerait ailleurs, n'est pas suivie.
pub fn get_with(host: &str, path: &str, headers: &str, mut sink: impl FnMut(&[u8])) -> Result<u32> {
    unsafe {
        let session = Handle::new(WinHttpOpen(&HSTRING::from(concat!("Luciole/", env!("CARGO_PKG_VERSION"))), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000)?;
        _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&DECOMPRESS_GZIP.to_ne_bytes()));
        let server = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &HSTRING::from(path), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let headers: Vec<u16> = headers.encode_utf16().collect();
        if !headers.is_empty() {
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()))?;
        }
        WinHttpSendRequest(request.0, Some(&headers).filter(|h| !h.is_empty()).map(|h| &h[..]), None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut _ as _), &mut size, std::ptr::null_mut())?;
        status = final_code(&request).unwrap_or(status);
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut read)?;
            if read == 0 {
                return Ok(status);
            }
            sink(&buf[..read as usize]);
        }
    }
}
