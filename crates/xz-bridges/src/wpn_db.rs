#![cfg(windows)]

use std::{
    ffi::{c_char, c_int, c_void, CStr, CString, OsString},
    fs, io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};
use windows::{
    core::{PCSTR, PCWSTR},
    Win32::Foundation::{BOOL, FARPROC, HMODULE},
};

const DB_NAME: &str = "wpndatabase.db";
const FILES: [&str; 3] = [DB_NAME, "wpndatabase.db-wal", "wpndatabase.db-shm"];
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;

type Handle = *mut c_void;
type Open = unsafe extern "C" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int;
type Prepare =
    unsafe extern "C" fn(Handle, *const c_char, c_int, *mut Handle, *mut *const c_char) -> c_int;
type Step = unsafe extern "C" fn(Handle) -> c_int;
type ColumnText = unsafe extern "C" fn(Handle, c_int) -> *const c_char;
type ColumnInt64 = unsafe extern "C" fn(Handle, c_int) -> i64;

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    fn LoadLibraryW(path: PCWSTR) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
    fn FreeLibrary(module: HMODULE) -> BOOL;
}

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

struct Sqlite {
    _library: Library,
    open: Open,
    prepare: Prepare,
    step: Step,
    text: ColumnText,
    int: ColumnInt64,
    finalize: Step,
    close: Step,
}

impl Sqlite {
    fn load() -> Result<Self, String> {
        let mut buffer = [0; 32768];
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 || len >= buffer.len() {
            return Err("Windows system directory is unavailable".into());
        }
        let path = PathBuf::from(OsString::from_wide(&buffer[..len])).join("winsqlite3.dll");
        let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) };
        if handle.is_invalid() {
            return Err("winsqlite3.dll is unavailable".into());
        }
        let library = Library(handle);
        macro_rules! entry {
            ($symbol:literal, $ty:ty) => {{
                let name = concat!("sqlite3_", $symbol, "\0");
                let Some(address) = (unsafe { GetProcAddress(handle, PCSTR(name.as_ptr())) })
                else {
                    return Err(format!("Missing SQLite entry point {}", $symbol));
                };
                // Each signature matches SQLite's C ABI.
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address) }
            }};
        }
        Ok(Self {
            open: entry!("open_v2", Open),
            prepare: entry!("prepare_v2", Prepare),
            step: entry!("step", Step),
            text: entry!("column_text", ColumnText),
            int: entry!("column_int64", ColumnInt64),
            finalize: entry!("finalize", Step),
            close: entry!("close", Step),
            _library: library,
        })
    }

    fn open(&self, path: &Path, flags: c_int) -> Result<Database<'_>, String> {
        let path =
            CString::new(path.to_str().ok_or("Invalid SQLite path")?).map_err(|e| e.to_string())?;
        let mut handle = ptr::null_mut();
        let code = unsafe { (self.open)(path.as_ptr(), &mut handle, flags, ptr::null()) };
        let db = Database { api: self, handle };
        if code == 0 && !handle.is_null() {
            Ok(db)
        } else {
            Err(format!("SQLite open failed ({code})"))
        }
    }
}

struct Database<'a> {
    api: &'a Sqlite,
    handle: Handle,
}

impl Drop for Database<'_> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.api.close)(self.handle) };
        }
    }
}

impl Database<'_> {
    fn prepare(&self, sql: &str) -> Result<Statement<'_>, String> {
        let sql = CString::new(sql).map_err(|e| e.to_string())?;
        let mut handle = ptr::null_mut();
        let code = unsafe {
            (self.api.prepare)(self.handle, sql.as_ptr(), -1, &mut handle, ptr::null_mut())
        };
        if code == 0 && !handle.is_null() {
            Ok(Statement {
                api: self.api,
                handle,
            })
        } else {
            Err(format!("SQLite prepare failed ({code})"))
        }
    }

    fn latest(&self) -> Result<Option<Cursor>, String> {
        let statement = self.prepare(
            r#"SELECT "Order", Id FROM Notification ORDER BY "Order" DESC, Id DESC LIMIT 1"#,
        )?;
        Ok(statement
            .step()?
            .then(|| Cursor(statement.int(0), statement.int(1))))
    }

    fn newer(&self, cursor: Cursor) -> Result<(Cursor, Vec<ToastRow>), String> {
        let Cursor(order, id) = cursor;
        let statement = self.prepare(&format!(
            r#"SELECT n."Order", n.Id, h.PrimaryId, CAST(n.Payload AS TEXT)
            FROM Notification n LEFT JOIN NotificationHandler h ON h.RecordId = n.HandlerId
            WHERE n."Order" > {order} OR (n."Order" = {order} AND n.Id > {id})
            ORDER BY n."Order", n.Id LIMIT 128"#
        ))?;
        let mut next = cursor;
        let mut rows = Vec::new();
        while statement.step()? {
            next = Cursor(statement.int(0), statement.int(1));
            let app = statement.text(2);
            if let Some((title, body)) = (!app.is_empty())
                .then(|| toast_text(&statement.text(3)))
                .flatten()
            {
                rows.push(ToastRow { app, title, body });
            }
        }
        Ok((next, rows))
    }
}

struct Statement<'a> {
    api: &'a Sqlite,
    handle: Handle,
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.finalize)(self.handle) };
    }
}

impl Statement<'_> {
    fn step(&self) -> Result<bool, String> {
        match unsafe { (self.api.step)(self.handle) } {
            SQLITE_ROW => Ok(true),
            SQLITE_DONE => Ok(false),
            code => Err(format!("SQLite read failed ({code})")),
        }
    }

    fn text(&self, col: c_int) -> String {
        let ptr = unsafe { (self.api.text)(self.handle, col) };
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned()
        }
    }

    fn int(&self, col: c_int) -> i64 {
        unsafe { (self.api.int)(self.handle, col) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cursor(i64, i64);

pub(crate) struct ToastRow {
    pub app: String,
    pub title: String,
    pub body: String,
}

type FileStamp = (SystemTime, u64);

pub(crate) struct WpnObserver {
    api: Sqlite,
    path: PathBuf,
    stamp: Option<[Option<FileStamp>; 3]>,
    cursor: Option<Cursor>,
}

impl WpnObserver {
    pub fn open() -> Result<Self, String> {
        let path =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("No local app data directory")?)
                .join(r"Microsoft\Windows\Notifications");
        Ok(Self {
            api: Sqlite::load()?,
            path,
            stamp: None,
            cursor: None,
        })
    }

    pub fn poll(&mut self) -> Result<Vec<ToastRow>, String> {
        let stamp = file_stamps(&self.path)?;
        if stamp[0].is_none() || self.stamp == Some(stamp) {
            return Ok(Vec::new());
        }
        let snapshot = TempSnapshot::new()?;
        for (name, stamp) in FILES.into_iter().zip(stamp) {
            if stamp.is_some() {
                fs::copy(self.path.join(name), snapshot.0.join(name)).map_err(|e| e.to_string())?;
            }
        }
        if file_stamps(&self.path)? != stamp {
            return Err("Notification database changed during snapshot".into());
        }
        // The WAL index includes process-local state. SQLite rebuilds it from the copied WAL.
        if stamp[2].is_some() {
            fs::remove_file(snapshot.0.join(FILES[2])).map_err(|e| e.to_string())?;
        }
        let db = self.api.open(&snapshot.0.join(DB_NAME), 1)?;
        let latest = db.latest()?;
        let (cursor, rows) = collect_new(&db, self.cursor, latest)?;
        self.cursor = cursor;
        if latest.is_none() || cursor == latest {
            self.stamp = Some(stamp);
        }
        Ok(rows)
    }
}

fn collect_new(
    db: &Database<'_>,
    cursor: Option<Cursor>,
    latest: Option<Cursor>,
) -> Result<(Option<Cursor>, Vec<ToastRow>), String> {
    match (cursor, latest) {
        (Some(cursor), Some(latest)) if cursor <= latest => {
            let (next, rows) = db.newer(cursor)?;
            let next = if next == cursor { latest } else { next };
            Ok((Some(next), rows))
        }
        // Establish a baseline after startup or a database reset.
        _ => Ok((latest.or(Some(Cursor(-1, -1))), Vec::new())),
    }
}

fn file_stamps(path: &Path) -> Result<[Option<FileStamp>; 3], String> {
    let mut stamps = [None; 3];
    for (index, name) in FILES.into_iter().enumerate() {
        match fs::metadata(path.join(name)) {
            Ok(meta) => {
                stamps[index] = Some((meta.modified().map_err(|e| e.to_string())?, meta.len()))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(stamps)
}

struct TempSnapshot(PathBuf);

impl TempSnapshot {
    fn new() -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..32 {
            let dir = std::env::temp_dir().join(format!(
                "xzisland-wpn-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Could not create notification snapshot directory".into())
    }
}

impl Drop for TempSnapshot {
    fn drop(&mut self) {
        // Only the database and its SQLite sidecars are ever created here.
        for name in FILES {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn decode_entities(mut text: &str, out: &mut String) {
    while let Some((before, rest)) = text.split_once('&') {
        out.push_str(before);
        if let Some((key, tail)) = rest.split_once(';').filter(|(key, _)| key.len() <= 12) {
            let decoded = match key {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => key
                    .strip_prefix("#x")
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| key.strip_prefix('#')?.parse::<u32>().ok())
                    .and_then(char::from_u32),
            };
            if let Some(ch) = decoded {
                out.push(ch);
                text = tail;
                continue;
            }
        }
        out.push('&');
        text = rest;
    }
    out.push_str(text);
}

fn toast_text(mut xml: &str) -> Option<(String, String)> {
    let mut pieces = Vec::new();
    let mut in_toast = false;
    let mut text: Option<String> = None;
    while let Some((before, tail)) = xml.split_once('<') {
        if let Some(text) = &mut text {
            decode_entities(before, text);
        }
        if let Some(cdata) = tail.strip_prefix("![CDATA[") {
            let (raw, rest) = cdata.split_once("]]>")?;
            if let Some(text) = &mut text {
                text.push_str(raw);
            }
            xml = rest;
            continue;
        }
        if let Some(comment) = tail.strip_prefix("!--") {
            xml = comment.split_once("-->")?.1;
            continue;
        }
        let mut quoted = None;
        let end = tail.char_indices().find_map(|(index, ch)| {
            if let Some(quote) = quoted {
                if ch == quote {
                    quoted = None;
                }
            } else if ch == '>' {
                return Some(index);
            } else if ch == '\'' || ch == '"' {
                quoted = Some(ch);
            }
            None
        })?;
        let tag = tail[..end].trim();
        xml = &tail[end + 1..];
        let name = tag
            .split(|ch: char| ch.is_ascii_whitespace() || ch == '/')
            .find(|s| !s.is_empty())?;
        match (tag.starts_with('/'), name) {
            (false, "toast") => in_toast = true,
            (true, "toast") => break,
            (false, "text") if in_toast && !tag.ends_with('/') => text = Some(String::new()),
            (true, "text") if in_toast => {
                if let Some(content) = text.take().filter(|value| !value.trim().is_empty()) {
                    pieces.push(content.trim().to_owned());
                }
            }
            (false, "br") if text.is_some() => text.as_mut()?.push('\n'),
            _ => {}
        }
    }
    let mut parts = pieces.into_iter();
    let title = parts.next()?;
    Some((title, parts.collect::<Vec<_>>().join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn execute(db: &Database<'_>, sql: &str) {
        assert!(!db.prepare(sql).unwrap().step().unwrap());
    }

    #[test]
    fn parses_toast_xml_with_attributes_entities_cdata_and_comments() {
        assert_eq!(
            toast_text(
                r#"<?xml version="1.0" ?><toast><visual><text hint=">">&lt;QQ&gt; &#x1f600;</text><!--<text>old</text>--><text><![CDATA[use <1234>]]><br/>now &amp; today</text><text/></visual></toast>"#
            ),
            Some(("<QQ> 😀".into(), "use <1234>\nnow & today".into()))
        );
        assert_eq!(toast_text("<tile><text>Ignore me</text></tile>"), None);
    }

    #[test]
    fn reads_new_toasts_and_advances_cursor_using_real_windows_sqlite() {
        let api = match Sqlite::load() {
            Ok(api) => api,
            Err(e) if e == "winsqlite3.dll is unavailable" => return,
            Err(e) => panic!("{e}"),
        };
        let temp = TempSnapshot::new().unwrap();
        let db = api.open(&temp.0.join(DB_NAME), 2 | 4).unwrap();
        {
            let journal = db.prepare("PRAGMA journal_mode=WAL").unwrap();
            assert!(journal.step().unwrap());
            assert_eq!(journal.text(0), "wal");
        }
        execute(
            &db,
            "CREATE TABLE NotificationHandler (RecordId INTEGER, PrimaryId TEXT)",
        );
        execute(
            &db,
            r#"CREATE TABLE Notification ("Order" INTEGER, Id INTEGER, HandlerId INTEGER, Payload BLOB)"#,
        );
        execute(&db, "INSERT INTO NotificationHandler VALUES (4, 'QQ')");
        execute(
            &db,
            "INSERT INTO Notification VALUES (1, 7, 4, '<toast><text>Old</text></toast>')",
        );
        let mut observer = WpnObserver {
            api: Sqlite::load().unwrap(),
            path: temp.0.clone(),
            stamp: None,
            cursor: None,
        };
        assert!(observer.poll().unwrap().is_empty());

        execute(&db, "INSERT INTO Notification VALUES (2, 8, 4, '<toast><text>Account</text><text>OTP: 864251</text></toast>')");
        execute(
            &db,
            "INSERT INTO Notification VALUES (3, 9, 4, '<tile><text>Tile</text></tile>')",
        );
        let rows = observer.poll().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "QQ");
        assert_eq!(rows[0].title, "Account");
        assert_eq!(rows[0].body, "OTP: 864251");
        assert!(observer.poll().unwrap().is_empty());
    }
}
