//! On-demand metadata for the extra result columns: owner, permissions, tags and MD5 checksum.
//!
//! These values are not kept in the file index: they are either expensive (a checksum reads the
//! whole file) or only available from the file system or security APIs. Requests are answered on
//! a single background thread, and only the paths that become visible are ever computed.

use crossbeam_channel::{Receiver, Sender, unbounded};
use md5::{Digest, Md5};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Largest file whose checksum is computed; bigger files show no value rather than blocking.
const CHECKSUM_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// How many path entries are kept before the cache is cleared.
const CACHE_LIMIT: usize = 4096;

/// The extra column values for one path.
#[derive(Clone, Default)]
pub struct ExtraInfo {
    pub owner: Option<String>,
    pub permissions: Option<String>,
    pub tags: Option<String>,
    pub checksum: Option<String>,
    /// Whether the checksum was computed (false when this path was only asked for owner etc.).
    pub checksum_checked: bool,
}

/// Background worker and bounded result cache for extra column values.
pub struct ExtraCache {
    requests: Sender<(PathBuf, bool)>,
    results: Receiver<(PathBuf, ExtraInfo)>,
    pending: HashSet<PathBuf>,
    values: HashMap<PathBuf, ExtraInfo>,
}

impl ExtraCache {
    pub fn new(on_result: impl Fn() + Send + 'static) -> Self {
        let (requests, request_rx) = unbounded::<(PathBuf, bool)>();
        let (result_tx, results) = unbounded();
        std::thread::Builder::new()
            .name("extra-columns".into())
            .spawn(move || {
                while let Ok(mut request) = request_rx.recv() {
                    // Keep only the latest few pending paths so a fast scroll does not build a
                    // long queue of stale requests.
                    let mut skipped = 0;
                    while skipped < 32
                        && let Ok(newer) = request_rx.try_recv()
                    {
                        request = newer;
                        skipped += 1;
                    }
                    let (latest, checksum) = request;
                    let info = compute(&latest, checksum);
                    if result_tx.send((latest, info)).is_err() {
                        break;
                    }
                    on_result();
                }
            })
            .expect("spawn extra-columns thread");
        Self {
            requests,
            results,
            pending: HashSet::new(),
            values: HashMap::new(),
        }
    }

    /// Asks for the values of `path`; a checksum is only computed when `with_checksum` is true.
    pub fn request(&mut self, path: &Path, with_checksum: bool) {
        if self.values.contains_key(path) && (!with_checksum || self.values[path].checksum_checked)
        {
            return;
        }
        if self.pending.contains(path) {
            return;
        }
        let owned = path.to_path_buf();
        if self.pending.insert(owned.clone()) {
            let _ = self.requests.send((owned, with_checksum));
        }
    }

    /// Moves finished answers into the cache. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((path, info)) = self.results.try_recv() {
            self.pending.remove(&path);
            if self.values.len() >= CACHE_LIMIT {
                self.values.clear();
            }
            self.values.insert(path, info);
            changed = true;
        }
        changed
    }

    pub fn get(&self, path: &Path) -> Option<&ExtraInfo> {
        self.values.get(path)
    }
}

fn compute(path: &Path, with_checksum: bool) -> ExtraInfo {
    let meta = fs::metadata(path).ok();
    let permissions = meta.as_ref().map(permissions_text);
    let owner = owner(path);
    let checksum = if with_checksum && meta.as_ref().is_some_and(|meta| meta.is_file()) {
        checksum(path)
    } else {
        None
    };
    ExtraInfo {
        owner,
        permissions,
        tags: None,
        checksum,
        checksum_checked: with_checksum,
    }
}

fn permissions_text(meta: &fs::Metadata) -> String {
    let readonly = meta.permissions().readonly();
    if meta.is_dir() {
        if readonly {
            "Read-only folder".into()
        } else {
            "Folder".into()
        }
    } else if readonly {
        "Read-only".into()
    } else {
        "Read & write".into()
    }
}

fn checksum(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > CHECKSUM_MAX_BYTES {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Some(
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    )
}

/// The Windows account that owns `path`, as `DOMAIN\user`, or `None` on other platforms.
#[cfg(windows)]
fn owner(path: &Path) -> Option<String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{LookupAccountSidW, OWNER_SECURITY_INFORMATION, PSID};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut owner: PSID = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is null-terminated and the output pointers are writable.
    let result = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor as *mut *mut c_void,
        )
    };
    if result != 0 || owner.is_null() {
        return None;
    }
    let mut name_len = 0u32;
    let mut domain_len = 0u32;
    let mut sid_type = 0;
    // SAFETY: the first call only measures the buffers the SID needs.
    unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            owner,
            std::ptr::null_mut(),
            &mut name_len,
            std::ptr::null_mut(),
            &mut domain_len,
            &mut sid_type,
        );
    }
    let mut name = vec![0u16; (name_len as usize).max(1)];
    let mut domain = vec![0u16; (domain_len as usize).max(1)];
    // SAFETY: both buffers match the lengths the first call asked for.
    let ok = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            owner,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut sid_type,
        )
    };
    // SAFETY: `descriptor` was allocated by GetNamedSecurityInfoW and is released once.
    unsafe {
        LocalFree(descriptor);
    }
    if ok == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&name[..name_len as usize]);
    let domain = String::from_utf16_lossy(&domain[..domain_len as usize]);
    if domain.is_empty() {
        Some(name)
    } else {
        Some(format!("{domain}\\{name}"))
    }
}

#[cfg(not(windows))]
fn owner(_path: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_the_standard_md5_hex() {
        let dir =
            std::env::temp_dir().join(format!("h-desktop-search-extras-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.txt");
        fs::write(&path, b"hello").unwrap();
        assert_eq!(
            checksum(&path).as_deref(),
            Some("5d41402abc4b2a76b9719d911017c592")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_worker_answers_requests_once() {
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = fired.clone();
        let mut cache =
            ExtraCache::new(move || flag.store(true, std::sync::atomic::Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!(
            "h-desktop-search-extras-worker-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.txt");
        fs::write(&path, b"hello").unwrap();
        cache.request(&path, true);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if cache.poll() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let info = cache.get(&path).expect("answer arrived");
        assert_eq!(
            info.checksum.as_deref(),
            Some("5d41402abc4b2a76b9719d911017c592")
        );
        assert!(info.permissions.is_some());
        assert!(info.checksum_checked);
        let _ = fired;
        let _ = fs::remove_dir_all(&dir);
    }
}
