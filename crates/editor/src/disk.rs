//! Reading and writing a file's BYTES. The engine's `read_file_content` and
//! `write_file_content` pass text only (no UTF-16, no other code pages) and
//! write in place (a failure can leave half a file), so the editor asks for two
//! commands of its own. [`WithDisk`] answers them here, on this PC, and hands
//! every other command to the engine.
//!
//! - `editor_read_file {path}` → `{data, readonly, stamp}` or
//!   `{tooLarge: bytes}`; the error is `not-found` for a missing file.
//! - `editor_write_file {path, data, expect}` → `{stamp}`. `expect` is the stamp
//!   of the bytes last read, `null` to create or overwrite whatever is there; a
//!   file that changed since gives the error `changed-on-disk`.

use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use aurora_host::{async_trait, Host, Value};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::json;

pub const READ: &str = "editor_read_file";
pub const WRITE: &str = "editor_write_file";
pub const NOT_FOUND: &str = "not-found";
pub const CHANGED: &str = "changed-on-disk";
/// As `expect`: write only if there is no file.
pub const ABSENT: &str = "absent";

/// Larger files are not opened as text.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// What the bytes were: their length and a hash of them. Two reads of the same
/// bytes give the same stamp, so a touched but unchanged file is no conflict.
pub fn stamp(bytes: &[u8]) -> String {
    // FNV-1a over eight bytes at a time.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(0x0100_0000_01b3);
    }
    for &byte in rest {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}-{hash:016x}", bytes.len())
}

pub struct WithDisk(pub Arc<dyn Host>);

#[async_trait]
impl Host for WithDisk {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        // Blocking file work: the editor calls from a background thread.
        match command {
            READ => read(Path::new(text(&args, "path")?)),
            WRITE => {
                let data = STANDARD
                    .decode(text(&args, "data")?)
                    .map_err(|error| error.to_string())?;
                let expect = args.get("expect").and_then(Value::as_str);
                write(Path::new(text(&args, "path")?), &data, expect)
            }
            _ => self.0.call(command, args).await,
        }
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.0.events(name)
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing argument `{key}`"))
}

fn explain(error: std::io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => NOT_FOUND.into(),
        _ => error.to_string(),
    }
}

fn read(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(explain)?;
    if !meta.is_file() {
        return Err("This is not a file.".into());
    }
    if meta.len() > MAX_BYTES {
        return Ok(json!({ "tooLarge": meta.len() }));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(explain)?;
    Ok(json!({
        "data": STANDARD.encode(&bytes),
        "readonly": meta.permissions().readonly(),
        "stamp": stamp(&bytes),
    }))
}

fn write(path: &Path, data: &[u8], expect: Option<&str>) -> Result<Value, String> {
    // A link is written through, not replaced by a plain file.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let existing = match std::fs::metadata(&target) {
        Ok(meta) => Some(meta),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    if existing.as_ref().is_some_and(|meta| meta.permissions().readonly()) {
        return Err("The file is read-only.".into());
    }
    let unchanged = || match expect {
        None => Ok(()),
        Some(ABSENT) => match target.try_exists() {
            Ok(false) => Ok(()),
            Ok(true) => Err(CHANGED.to_string()),
            Err(error) => Err(error.to_string()),
        },
        Some(expect) => match std::fs::read(&target) {
            Ok(now) if stamp(&now) == expect => Ok(()),
            Ok(_) => Err(CHANGED.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(CHANGED.into()),
            Err(error) => Err(error.to_string()),
        },
    };
    unchanged()?;
    replace(&target, data, existing.as_ref(), unchanged)?;
    Ok(json!({ "stamp": stamp(data) }))
}

/// Write beside the file, flush to the disk, then swap it in: the file is the
/// old one or the new one, never a part of either. `unchanged` is asked again
/// right before the swap, so a change made while the new bytes were being
/// written is not lost.
fn replace(
    target: &Path,
    data: &[u8],
    existing: Option<&std::fs::Metadata>,
    unchanged: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let folder = target.parent().ok_or("The path has no folder.")?;
    let mut name = std::ffi::OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(format!(
        ".aurora-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let temp: PathBuf = folder.join(name);
    let written = write_new(&temp, data)
        .map_err(|error| error.to_string())
        .and_then(|()| unchanged())
        .and_then(|()| {
            match existing {
                Some(meta) => swap(&temp, target, meta),
                None => std::fs::rename(&temp, target),
            }
            .map_err(|error| error.to_string())
        });
    let Err(error) = written else {
        return Ok(());
    };
    // Should a failed swap ever leave no file under the old name, the new
    // text must not be thrown away with the temporary one.
    if existing.is_some() && !target.exists() && temp.exists() {
        return Err(format!("{error} Your text is kept in {}.", temp.display()));
    }
    let _ = std::fs::remove_file(&temp);
    Err(error)
}

fn write_new(temp: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create_new(temp)?;
    file.write_all(data)?;
    file.sync_all()
}

/// `ReplaceFileW` keeps the old file's permissions, attributes and creation
/// time, which a plain rename loses.
#[cfg(windows)]
fn swap(temp: &Path, target: &Path, _: &std::fs::Metadata) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS};

    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (target_w, temp_w) = (wide(target), wide(temp));
    // SAFETY: both strings end in zero and live for the call; the rest is null.
    let done = unsafe {
        ReplaceFileW(
            target_w.as_ptr(),
            temp_w.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn swap(temp: &Path, target: &Path, meta: &std::fs::Metadata) -> std::io::Result<()> {
    std::fs::set_permissions(temp, meta.permissions())?;
    std::fs::rename(temp, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn data(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    #[test]
    fn a_save_replaces_the_whole_file_and_leaves_nothing_behind() {
        let dir = TempDir::new("save");
        let path = dir.file("a.txt", b"old");
        let was = stamp(b"old");
        let answer = write(&path, b"new and longer", Some(&was)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new and longer");
        assert_eq!(answer["stamp"], stamp(b"new and longer"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_changed_since_it_was_read_is_not_overwritten() {
        let dir = TempDir::new("conflict");
        let path = dir.file("a.txt", b"theirs");
        assert_eq!(write(&path, b"mine", Some(&stamp(b"old"))), Err(CHANGED.into()));
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(write(&path, b"mine", Some(&stamp(b"theirs"))), Err(CHANGED.into()));
        write(&path, b"mine", None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    }

    #[test]
    fn a_new_file_is_only_made_where_there_is_none() {
        let dir = TempDir::new("absent");
        let path = dir.file("a.txt", b"came back");
        assert_eq!(write(&path, b"mine", Some(ABSENT)), Err(CHANGED.into()));
        assert_eq!(std::fs::read(&path).unwrap(), b"came back");
        std::fs::remove_file(&path).unwrap();
        write(&path, b"mine", Some(ABSENT)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    }

    #[test]
    fn a_change_while_the_new_bytes_are_written_stops_the_swap() {
        let dir = TempDir::new("race");
        let path = dir.file("a.txt", b"theirs");
        let meta = std::fs::metadata(&path).unwrap();
        let refused = replace(&path, b"mine", Some(&meta), || Err(CHANGED.into()));
        assert_eq!(refused, Err(CHANGED.into()));
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// Another program holding the file (an antivirus, a build): the swap is
    /// refused, the file is whole and no temporary file stays behind.
    #[cfg(windows)]
    #[test]
    fn a_refused_write_leaves_the_file_whole_and_says_why() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = TempDir::new("held");
        let path = dir.file("a.txt", b"whole");
        // Readers and writers may come; nobody may replace it.
        let held = std::fs::File::options()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&path)
            .unwrap();
        let error = write(&path, b"new", Some(&stamp(b"whole"))).unwrap_err();
        assert!(!error.is_empty() && error != CHANGED, "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), b"whole");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        drop(held);
    }

    #[test]
    fn a_missing_folder_is_named_and_nothing_is_made() {
        let dir = TempDir::new("gone");
        let path = dir.path().join("no").join("a.txt");
        assert!(write(&path, b"x", None).is_err());
        assert!(!dir.path().join("no").exists());
    }

    #[test]
    fn a_read_only_file_keeps_its_text_and_says_why() {
        let dir = TempDir::new("readonly");
        let path = dir.file("a.txt", b"keep");
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms.clone()).unwrap();

        assert_eq!(read(&path).unwrap()["readonly"], true);
        assert_eq!(write(&path, b"no", None), Err("The file is read-only.".into()));
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");

        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).unwrap();
    }

    #[test]
    fn a_missing_file_and_a_huge_one_are_named() {
        let dir = TempDir::new("missing");
        assert_eq!(read(&dir.path().join("no")), Err(NOT_FOUND.into()));
        let big = dir.file("big", b"");
        std::fs::File::options()
            .write(true)
            .open(&big)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert_eq!(read(&big).unwrap()["tooLarge"], MAX_BYTES + 1);
    }

    #[test]
    fn the_host_answers_its_two_commands_and_passes_the_rest_on() {
        let fake = Arc::new(aurora_host::FakeHost::new());
        fake.answer("other", json!(1));
        let host = WithDisk(fake);
        let dir = TempDir::new("host");
        let path = dir.path().join("new.txt");
        let path = path.to_str().unwrap();
        crate::testing::block_on(async {
            host.call(WRITE, json!({ "path": path, "data": data(b"x") })).await.unwrap();
            let read = host.call(READ, json!({ "path": path })).await.unwrap();
            assert_eq!(read["data"], data(b"x"));
            assert_eq!(host.call("other", json!({})).await, Ok(json!(1)));
        });
    }
}
