//! Site à l'origine d'une notification de navigateur (« app.slack.com »).
//! Windows ne le transmet pas aux applications ; on le lit dans sa base locale, avec le SQLite livré avec Windows.
//! Cette base n'est pas documentée : à la moindre surprise on renvoie `None`, et la carte affiche le nom du navigateur.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3.dll", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_bind_int64(stmt: *mut c_void, index: c_int, value: i64) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_blob(stmt: *mut c_void, column: c_int) -> *const c_void;
    fn sqlite3_column_bytes(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}
const READ_ONLY: c_int = 1;
const ROW: c_int = 100;

pub struct Store(*mut c_void);

impl Store {
    pub fn open(path: &Path) -> Option<Self> {
        let path = CString::new(path.to_str()?).ok()?;
        let mut store = Self(null_mut());
        unsafe {
            // Même en échec, SQLite peut rendre un objet à fermer : `Drop` s'en charge.
            let status = sqlite3_open_v2(path.as_ptr(), &mut store.0, READ_ONLY, null());
            (status == 0).then(|| _ = sqlite3_busy_timeout(store.0, 200))?;
        }
        Some(store)
    }

    pub fn site(&self, id: u32) -> Option<String> {
        unsafe {
            let mut stmt = null_mut();
            if sqlite3_prepare_v2(self.0, c"SELECT Payload FROM Notification WHERE Id = ?1".as_ptr(), -1, &mut stmt, null_mut()) != 0 {
                return None;
            }
            sqlite3_bind_int64(stmt, 1, id.into());
            let mut site = None;
            if sqlite3_step(stmt) == ROW {
                let (at, len) = (sqlite3_column_blob(stmt, 0) as *const u8, sqlite3_column_bytes(stmt, 0));
                if !at.is_null() && len > 0 {
                    site = attribution(&String::from_utf8_lossy(std::slice::from_raw_parts(at, len as usize)));
                }
            }
            sqlite3_finalize(stmt);
            site
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        unsafe { _ = sqlite3_close(self.0) };
    }
}

/// `<text placement="attribution">app.slack.com</text>`, seulement si c'est bien un nom de domaine.
fn attribution(xml: &str) -> Option<String> {
    let rest = &xml[xml.find("placement=\"attribution\"").or_else(|| xml.find("placement='attribution'"))?..];
    let text = &rest[rest.find('>')? + 1..];
    let text = text[..text.find('<')?].trim();
    let host = text.strip_prefix("https://").unwrap_or(text).trim_end_matches('/');
    (host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))).then(|| host.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::attribution;

    #[test]
    fn domaine() {
        assert_eq!(attribution(r#"<toast><text>a</text><text placement="attribution">app.slack.com</text></toast>"#).as_deref(), Some("app.slack.com"));
        assert_eq!(attribution(r#"<toast><text placement="attribution">via SMS</text></toast>"#), None);
        assert_eq!(attribution(r#"<toast><text>app.slack.com</text></toast>"#), None);
        assert_eq!(attribution(r#"<text placement="attribution">"#), None);
    }
}
