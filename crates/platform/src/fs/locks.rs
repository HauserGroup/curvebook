use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::OnceLock;

use crate::sha256::sha256_bytes;
use crate::sync::{Mutex, MutexGuard};

pub(crate) struct TargetWriteLockGuard {
    _in_process: MutexGuard<'static, ()>,
    _os_lock: Option<File>,
}

pub(super) fn target_write_lock_key(resolved_target: &Path) -> [u8; 32] {
    let canonical = std::fs::canonicalize(resolved_target).or_else(|_| std::path::absolute(resolved_target));
    let path_for_key = canonical.as_deref().unwrap_or(resolved_target);
    sha256_bytes(path_for_key.as_os_str().as_encoded_bytes())
}

fn hex_digest_lower(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in digest {
        out.push(char::from(HEX.get(usize::from(b >> 4)).copied().unwrap_or(b'0')));
        out.push(char::from(HEX.get(usize::from(b & 0x0f)).copied().unwrap_or(b'0')));
    }
    out
}

pub(crate) fn acquire_target_write_lock(resolved_target: &Path) -> Option<TargetWriteLockGuard> {
    static LOCK_TABLE: OnceLock<Mutex<HashMap<[u8; 32], &'static Mutex<()>>>> = OnceLock::new();
    let key = target_write_lock_key(resolved_target);
    let table = LOCK_TABLE.get_or_init(|| Mutex::new(HashMap::new()));
    let entry_mutex: &'static Mutex<()> = {
        let mut guard = table.lock().ok()?;
        let &mut m = guard.entry(key).or_insert_with(|| Box::leak(Box::new(Mutex::new(()))));
        m
    };
    let in_process = entry_mutex.lock().ok()?;

    // Best-effort cross-process OS advisory lock stored outside the user's target directory
    // so user folders remain clean and the lock file is never unlinked while held.
    let os_lock = (|| -> Option<File> {
        let lock_dir = std::env::temp_dir().join("curvebook-write-locks");
        std::fs::create_dir_all(&lock_dir).ok()?;
        let lock_path = lock_dir.join(format!("{}.lock", hex_digest_lower(&key)));
        let file = OpenOptions::new().create(true).read(true).write(true).truncate(false).open(lock_path).ok()?;
        file.lock().ok()?;
        Some(file)
    })();

    Some(TargetWriteLockGuard { _in_process: in_process, _os_lock: os_lock })
}
