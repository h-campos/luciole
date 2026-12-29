//! Mises à jour : la dernière version publiée sur GitHub, et son téléchargement vérifié.

use std::ffi::c_void;
use std::path::PathBuf;

use windows::Data::Json::JsonObject;
use windows::core::{HSTRING, h};

use crate::lang::t;
use crate::{data_dir, http};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SITE: &str = "https://github.com/h-campos/luciole";
/// Nom du fichier joint à chaque version, le même que celui que l'on télécharge à la main.
const ASSET: &str = "Luciole.exe";

#[derive(Clone, PartialEq, Debug)]
pub struct Update {
    pub version: String,
    /// Chemin du fichier sur github.com.
    path: String,
    /// Empreinte SHA-256 annoncée par GitHub, en hexadécimal.
    digest: String,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let number = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(number)
}

/// Une version illisible n'est jamais plus récente.
pub fn newer(a: &str, b: &str) -> bool {
    matches!((number(a), number(b)), (Some(a), Some(b)) if a > b)
}

/// `None` si GitHub ne répond pas, `Some(None)` si cette version est la dernière.
pub fn check() -> Option<Option<Update>> {
    let mut body = Vec::new();
    match http::get("api.github.com", "/repos/h-campos/luciole/releases/latest", |b| body.extend_from_slice(b)).ok()? {
        200 => parse(&String::from_utf8_lossy(&body), VERSION),
        404 => Some(None), // aucune version publiée
        _ => None,
    }
}

fn parse(json: &str, current: &str) -> Option<Option<Update>> {
    let release = JsonObject::Parse(&HSTRING::from(json)).ok()?;
    let text = |o: &JsonObject, key: &HSTRING| o.GetNamedString(key).map(|s| s.to_string_lossy()).unwrap_or_default();
    let version = text(&release, h!("tag_name")).trim_start_matches('v').to_owned();
    if !newer(&version, current) {
        return Some(None);
    }
    let file = release.GetNamedArray(h!("assets")).ok()?.into_iter().filter_map(|a| a.GetObject().ok()).find(|a| text(a, h!("name")) == ASSET)?;
    // Seulement un fichier de ce dépôt, et dont on connaît l'empreinte.
    let path = text(&file, h!("browser_download_url")).strip_prefix("https://github.com").filter(|p| p.starts_with("/h-campos/luciole/releases/download/"))?.to_owned();
    let digest = text(&file, h!("digest")).strip_prefix("sha256:")?.to_lowercase();
    Some(Some(Update { version, path, digest }))
}

/// Là où attend la nouvelle version, le temps de s'installer.
pub fn file() -> PathBuf {
    data_dir().join("Luciole-maj.exe")
}

pub fn download(update: &Update) -> Result<PathBuf, &'static str> {
    let mut body = Vec::new();
    let status = http::get("github.com", &update.path, |b| body.extend_from_slice(b));
    if status.is_err() || status.is_ok_and(|s| s != 200) {
        return Err(t("Le téléchargement n’a pas abouti", "The download failed"));
    }
    if sha256(&body) != update.digest {
        return Err(t("Fichier abîmé, il n’a pas été installé", "Damaged file, it was not installed"));
    }
    std::fs::write(file(), body).map_err(|_| t("Impossible d’écrire sur ce PC", "Could not write to this PC"))?;
    Ok(file())
}

#[link(name = "bcrypt.dll", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn BCryptHash(algorithm: *mut c_void, secret: *const u8, secret_len: u32, input: *const u8, len: u32, output: *mut u8, output_len: u32) -> i32;
}

/// Vide si Windows ne sait pas calculer l'empreinte : elle ne correspondra alors à rien.
fn sha256(data: &[u8]) -> String {
    const SHA256: *mut c_void = 0x41 as _; // BCRYPT_SHA256_ALG_HANDLE
    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(SHA256, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if status == 0 { out.iter().map(|b| format!("{b:02x}")).collect() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros() {
        assert!(newer("1.10.0", "1.9.9") && newer("2.0.0", "1.99.99") && newer("1.2.1", "1.2.0"));
        assert!(!newer("1.2.0", "1.2.0") && !newer("1.1.9", "1.2.0"));
        assert!(!newer("", "1.0.0") && !newer("2.0", "1.0.0") && !newer("2.0.0-beta", "1.0.0") && !newer("2.0.0.1", "1.0.0"));
        assert!(number(VERSION).is_some());
    }

    #[test]
    fn derniere_version() {
        let json = |tag: &str, name: &str, url: &str, digest: &str| format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"notes.txt"}},{{"name":"{name}","browser_download_url":"{url}","digest":{digest}}}]}}"#);
        let good = "https://github.com/h-campos/luciole/releases/download/v1.4.0/Luciole.exe";
        let found = parse(&json("v1.4.0", "Luciole.exe", good, "\"sha256:AB12\""), "1.3.0").unwrap().unwrap();
        assert_eq!(found, Update { version: "1.4.0".into(), path: "/h-campos/luciole/releases/download/v1.4.0/Luciole.exe".into(), digest: "ab12".into() });
        assert_eq!(parse(&json("v1.4.0", "Luciole.exe", good, "\"sha256:ab\""), "1.4.0"), Some(None));
        // Fichier absent, venu d'ailleurs ou sans empreinte : on n'installe rien.
        assert_eq!(parse(&json("v1.4.0", "autre.exe", good, "\"sha256:ab\""), "1.3.0"), None);
        assert_eq!(parse(&json("v1.4.0", "Luciole.exe", "https://exemple.fr/Luciole.exe", "\"sha256:ab\""), "1.3.0"), None);
        assert_eq!(parse(&json("v1.4.0", "Luciole.exe", good, "null"), "1.3.0"), None);
        assert_eq!(parse("<html>", "1.3.0"), None);
    }

    #[test]
    fn empreinte() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
