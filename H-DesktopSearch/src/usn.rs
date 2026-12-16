//! Incremental NTFS updates from the volume change journal (`$UsnJrnl`).
//!
//! The full MFT reader records the journal's ID and next USN with the index. A later refresh asks
//! the journal for the records written since that checkpoint and patches only those entries,
//! avoiding a complete MFT read or folder walk. If the journal was deleted, recreated, wrapped
//! past the checkpoint, or has too many changes, the caller falls back to a full rebuild.

use crate::index::{FileMeta, JournalState};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Serialized name of one USN change.
#[allow(dead_code)]
pub const USN_REASON_FILE_CREATE: u32 = 0x0000_0100;
pub const USN_REASON_FILE_DELETE: u32 = 0x0000_0200;
pub const USN_REASON_RENAME_OLD_NAME: u32 = 0x0000_1000;
pub const USN_REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;

/// Most records a single incremental refresh replays before falling back to a full rebuild.
/// This also keeps the serialized delta comfortably below [`MAX_DELTA_BYTES`].
const MAX_DELTA_RECORDS: usize = 400_000;
/// Largest serialized delta accepted from a helper or cache-sized channel.
pub const MAX_DELTA_BYTES: u64 = 512 << 20;
/// NTFS records below this number are metadata files (`$MFT`, `$Extend`, ...).
const FIRST_USER_RECORD: u64 = 16;
const REF_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const DELTA_MAGIC: &[u8; 8] = b"HDSUSN\0\x01";
const READ_BUFFER: usize = 1 << 20;

/// One change journal record that is significant for the file index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnChange {
    pub frn: u64,
    pub parent_frn: u64,
    pub usn: i64,
    pub reason: u32,
    pub attrs: u32,
    pub name: String,
}

/// The journal records replayed since a checkpoint and the checkpoint after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnDelta {
    pub state: JournalState,
    pub changes: Vec<UsnChange>,
}

impl UsnDelta {
    /// Writes the delta in the helper/cache format (little-endian).
    pub fn serialize(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(DELTA_MAGIC)?;
        w.write_all(&self.state.id.to_le_bytes())?;
        w.write_all(&self.state.next_usn.to_le_bytes())?;
        w.write_all(&(self.changes.len() as u64).to_le_bytes())?;
        for change in &self.changes {
            w.write_all(&change.usn.to_le_bytes())?;
            w.write_all(&change.reason.to_le_bytes())?;
            w.write_all(&change.attrs.to_le_bytes())?;
            w.write_all(&change.frn.to_le_bytes())?;
            w.write_all(&change.parent_frn.to_le_bytes())?;
            let name = change.name.as_bytes();
            let len = u32::try_from(name.len()).map_err(|_| io::Error::other("name too long"))?;
            w.write_all(&len.to_le_bytes())?;
            w.write_all(name)?;
        }
        Ok(())
    }

    /// Parses a serialized delta, refusing malformed or oversized data.
    pub fn from_bytes(data: Vec<u8>) -> io::Result<UsnDelta> {
        if data.len() as u64 > MAX_DELTA_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "USN delta too large",
            ));
        }
        let mut r = Cursor {
            data: &data,
            pos: 0,
        };
        if r.bytes(8)? != DELTA_MAGIC {
            return Err(invalid("unknown USN delta format"));
        }
        let id = r.u64()?;
        let next_usn = r.u64()? as i64;
        if id == 0 || next_usn < 0 {
            return Err(invalid("bad USN journal state"));
        }
        let count = r.len()?;
        if count > MAX_DELTA_RECORDS {
            return Err(invalid("too many USN changes"));
        }
        let mut changes = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let usn = r.u64()? as i64;
            let reason = r.u32()?;
            let attrs = r.u32()?;
            let frn = r.u64()?;
            let parent_frn = r.u64()?;
            let name_len = r.u32()? as usize;
            if name_len > 4096 {
                return Err(invalid("USN name too long"));
            }
            let name = std::str::from_utf8(r.bytes(name_len)?)
                .map_err(|_| invalid("bad USN name"))?
                .to_string();
            changes.push(UsnChange {
                frn,
                parent_frn,
                usn,
                reason,
                attrs,
                name,
            });
        }
        if r.pos != data.len() {
            return Err(invalid("trailing data in USN delta"));
        }
        Ok(UsnDelta {
            state: JournalState { id, next_usn },
            changes,
        })
    }
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn bytes(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| invalid("truncated USN delta"))?;
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn len(&mut self) -> io::Result<usize> {
        usize::try_from(self.u64()?).map_err(|_| invalid("length out of range"))
    }
}

#[inline]
fn u16_at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

#[inline]
fn u64_at(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Parses one buffer returned by `FSCTL_READ_USN_JOURNAL`: eight bytes with the next USN,
/// followed by V2 USN records. Records at or beyond `target` belong to the next refresh and are
/// left out. Returns whether a record at/after `target` was seen.
fn parse_usn_buffer(output: &[u8], target: i64, changes: &mut Vec<UsnChange>) -> io::Result<bool> {
    if output.len() < 8 {
        return Err(invalid("short USN journal read"));
    }
    let mut pos = 8;
    let mut reached = false;
    while pos < output.len() {
        if pos + 4 > output.len() {
            // The final bytes can be padding after the last complete record.
            if output[pos..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(invalid("truncated USN record header"));
        }
        let record_len = u32_at(output, pos) as usize;
        if record_len == 0 {
            break;
        }
        if record_len < 60 || pos + record_len > output.len() {
            return Err(invalid("bad USN record length"));
        }
        let rec = &output[pos..pos + record_len];
        let major = u16_at(rec, 4);
        if major != 2 {
            return Err(invalid("unsupported USN record version"));
        }
        let frn = u64_at(rec, 8);
        let parent_frn = u64_at(rec, 16);
        let usn = u64_at(rec, 24) as i64;
        let reason = u32_at(rec, 40);
        let attrs = u32_at(rec, 52);
        let name_len = u16_at(rec, 56) as usize;
        let name_off = u16_at(rec, 58) as usize;
        if usn >= target {
            reached = true;
            break;
        }
        if name_len == 0 || !name_len.is_multiple_of(2) {
            pos += record_len;
            continue;
        }
        let Some(end) = name_off.checked_add(name_len) else {
            return Err(invalid("bad USN name range"));
        };
        if end > rec.len() {
            return Err(invalid("bad USN name range"));
        }
        if (frn & REF_MASK) < FIRST_USER_RECORD {
            pos += record_len;
            continue;
        }
        let units: Vec<u16> = rec[name_off..end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        if changes.len() >= MAX_DELTA_RECORDS {
            return Err(io::Error::other(
                "the USN journal has too many changes for an incremental refresh",
            ));
        }
        changes.push(UsnChange {
            frn,
            parent_frn,
            usn,
            reason,
            attrs,
            name: String::from_utf16_lossy(&units),
        });
        pos += record_len;
    }
    Ok(reached)
}

#[cfg(windows)]
mod win {
    use super::*;

    #[derive(Clone, Copy)]
    pub struct JournalInfo {
        pub state: JournalState,
        pub first_usn: i64,
        pub lowest_valid_usn: i64,
    }

    fn query_journal_info(volume: &std::fs::File) -> io::Result<JournalInfo> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::IO::DeviceIoControl;
        use windows_sys::Win32::System::Ioctl::{FSCTL_QUERY_USN_JOURNAL, USN_JOURNAL_DATA_V0};

        // SAFETY: plain-old-data struct, fully written by the call on success.
        let mut out: USN_JOURNAL_DATA_V0 = unsafe { std::mem::zeroed() };
        let mut returned = 0u32;
        // SAFETY: valid volume handle and an output buffer of the advertised size.
        let ok = unsafe {
            DeviceIoControl(
                volume.as_raw_handle(),
                FSCTL_QUERY_USN_JOURNAL,
                std::ptr::null(),
                0,
                (&mut out as *mut USN_JOURNAL_DATA_V0).cast(),
                size_of::<USN_JOURNAL_DATA_V0>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if (returned as usize) < size_of::<USN_JOURNAL_DATA_V0>() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "short USN journal data",
            ));
        }
        Ok(JournalInfo {
            state: JournalState {
                id: out.UsnJournalID,
                next_usn: out.NextUsn,
            },
            first_usn: out.FirstUsn,
            lowest_valid_usn: out.LowestValidUsn,
        })
    }

    pub fn query_journal(volume: &std::fs::File) -> io::Result<JournalState> {
        query_journal_info(volume).map(|info| info.state)
    }

    pub fn open_volume(letter: char) -> io::Result<std::fs::File> {
        use std::fs::OpenOptions;
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        if !letter.is_ascii_uppercase() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "bad drive letter",
            ));
        }
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(format!(r"\\.\{letter}:"))
    }

    fn is_journal_gone(error: &io::Error) -> bool {
        // ERROR_JOURNAL_DELETE_IN_PROGRESS (1178), ERROR_JOURNAL_NOT_ACTIVE (1179),
        // ERROR_JOURNAL_ENTRY_DELETED (1181).
        matches!(error.raw_os_error(), Some(1178 | 1179 | 1181))
    }

    pub fn read_delta(
        volume: &std::fs::File,
        start: JournalState,
        progress: &AtomicUsize,
        cancel: &AtomicBool,
    ) -> anyhow::Result<Option<UsnDelta>> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::IO::DeviceIoControl;
        use windows_sys::Win32::System::Ioctl::{FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0};

        let info = match query_journal_info(volume) {
            Ok(info) => info,
            Err(e) if is_journal_gone(&e) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if start.id != info.state.id
            || start.next_usn < info.first_usn
            || start.next_usn < info.lowest_valid_usn
            || start.next_usn > info.state.next_usn
            || start.next_usn < 0
        {
            return Ok(None);
        }
        let target = info.state.next_usn;
        if target == start.next_usn {
            return Ok(Some(UsnDelta {
                state: JournalState {
                    id: info.state.id,
                    next_usn: target,
                },
                changes: Vec::new(),
            }));
        }
        let mut changes = Vec::new();
        let mut cursor = start.next_usn;
        let mut buf = vec![0u8; READ_BUFFER];
        while cursor < target {
            if cancel.load(Ordering::Relaxed) {
                anyhow::bail!("cancelled");
            }
            let input = READ_USN_JOURNAL_DATA_V0 {
                StartUsn: cursor,
                ReasonMask: u32::MAX,
                ReturnOnlyOnClose: 0,
                Timeout: 0,
                BytesToWaitFor: 0,
                UsnJournalID: info.state.id,
            };
            let mut returned = 0u32;
            // SAFETY: valid volume handle, plain-old-data input struct and a writable output
            // buffer of the length passed; `returned` is a writable u32.
            let ok = unsafe {
                DeviceIoControl(
                    volume.as_raw_handle(),
                    FSCTL_READ_USN_JOURNAL,
                    (&input as *const READ_USN_JOURNAL_DATA_V0).cast(),
                    size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                let e = io::Error::last_os_error();
                if is_journal_gone(&e) {
                    return Ok(None);
                }
                return Err(e.into());
            }
            if (returned as usize) < 8 || returned as usize > buf.len() {
                return Err(
                    io::Error::new(io::ErrorKind::InvalidData, "short USN journal read").into(),
                );
            }
            let output = &buf[..returned as usize];
            let next_usn = u64_at(output, 0) as i64;
            let reached = parse_usn_buffer(output, target, &mut changes)?;
            progress.store(changes.len(), Ordering::Relaxed);
            if reached || next_usn >= target {
                break;
            }
            if next_usn <= cursor {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "USN journal read made no progress",
                )
                .into());
            }
            cursor = next_usn;
        }
        Ok(Some(UsnDelta {
            state: JournalState {
                id: info.state.id,
                next_usn: target,
            },
            changes,
        }))
    }
}

/// Reads the volume's USN journal state, for a full MFT build to record its starting checkpoint.
#[cfg(windows)]
pub fn query_journal_handle(volume: &std::fs::File) -> io::Result<JournalState> {
    win::query_journal(volume)
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn query_journal_handle(_: &std::fs::File) -> io::Result<JournalState> {
    Err(io::Error::other(
        "the USN journal is only available on Windows",
    ))
}

/// Reads the changes written to drive `letter`'s USN journal since `start`.
///
/// Returns `Ok(None)` when the journal is missing, was recreated, or wrapped past the checkpoint:
/// the caller must rebuild from the MFT instead of applying a partial delta.
#[cfg(windows)]
pub fn read_delta(
    letter: char,
    start: JournalState,
    progress: &AtomicUsize,
    _total: &AtomicUsize,
    cancel: &AtomicBool,
) -> anyhow::Result<Option<UsnDelta>> {
    let volume = win::open_volume(letter)?;
    win::read_delta(&volume, start, progress, cancel)
}

#[cfg(not(windows))]
pub fn read_delta(
    _: char,
    _: JournalState,
    _: &AtomicUsize,
    _: &AtomicUsize,
    _: &AtomicBool,
) -> anyhow::Result<Option<UsnDelta>> {
    anyhow::bail!("the USN journal is only available on Windows")
}

/// Reads current metadata for a path touched by a USN journal record.
#[cfg(windows)]
pub fn metadata_for_path(path: &str) -> Option<FileMeta> {
    use crate::index::ATTR_DIRECTORY;
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let attrs = meta.file_attributes();
    Some(FileMeta {
        attrs,
        size: if attrs & ATTR_DIRECTORY != 0 {
            0
        } else {
            meta.file_size()
        },
        mtime: meta.last_write_time() as i64,
        ctime: meta.creation_time() as i64,
        atime: meta.last_access_time() as i64,
    })
}

#[cfg(not(windows))]
pub fn metadata_for_path(_: &str) -> Option<FileMeta> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{ATTR_DIRECTORY, Source, VolumeBuilder, VolumeIndex};
    use std::sync::atomic::AtomicBool;

    fn record(frn: u64, parent: u64, usn: i64, reason: u32, attrs: u32, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let len = 60 + units.len() * 2;
        let len = len.next_multiple_of(8);
        let mut rec = vec![0u8; len];
        rec[0..4].copy_from_slice(&(len as u32).to_le_bytes());
        rec[4..6].copy_from_slice(&2u16.to_le_bytes());
        rec[6..8].copy_from_slice(&0u16.to_le_bytes());
        rec[8..16].copy_from_slice(&frn.to_le_bytes());
        rec[16..24].copy_from_slice(&parent.to_le_bytes());
        rec[24..32].copy_from_slice(&usn.to_le_bytes());
        rec[40..44].copy_from_slice(&reason.to_le_bytes());
        rec[52..56].copy_from_slice(&attrs.to_le_bytes());
        rec[56..58].copy_from_slice(&((units.len() * 2) as u16).to_le_bytes());
        rec[58..60].copy_from_slice(&60u16.to_le_bytes());
        for (i, unit) in units.iter().enumerate() {
            rec[60 + i * 2..62 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        rec
    }

    #[test]
    fn delta_round_trips_and_rejects_malformed_bytes() {
        let delta = UsnDelta {
            state: JournalState {
                id: 7,
                next_usn: 900,
            },
            changes: vec![UsnChange {
                frn: (2u64 << 48) | 44,
                parent_frn: (1u64 << 48) | 5,
                usn: 800,
                reason: USN_REASON_FILE_CREATE,
                attrs: ATTR_DIRECTORY,
                name: "notes.txt".into(),
            }],
        };
        let mut bytes = Vec::new();
        delta.serialize(&mut bytes).unwrap();
        assert_eq!(UsnDelta::from_bytes(bytes.clone()).unwrap(), delta);
        assert!(UsnDelta::from_bytes(bytes[..bytes.len() - 1].to_vec()).is_err());
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(UsnDelta::from_bytes(bad).is_err());
        let mut trailing = bytes;
        trailing.push(0);
        assert!(UsnDelta::from_bytes(trailing).is_err());
    }

    #[test]
    fn usn_buffer_parses_v2_records_and_stops_at_target() {
        let mut output = 999i64.to_le_bytes().to_vec();
        output.extend(record((1u64 << 48) | 5, 0, 0, 0, 0, "system"));
        output.extend(record(
            (3u64 << 48) | 16,
            (2u64 << 48) | 5,
            100,
            USN_REASON_FILE_CREATE,
            ATTR_DIRECTORY,
            "dir",
        ));
        output.extend(record(
            (4u64 << 48) | 17,
            (2u64 << 48) | 5,
            200,
            USN_REASON_FILE_DELETE,
            0,
            "future",
        ));
        let mut changes = Vec::new();
        let mut target = 200;
        let reached = parse_usn_buffer(&output, target, &mut changes).unwrap();
        assert!(reached);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].name, "dir");
        assert_eq!(changes[0].frn, (3u64 << 48) | 16);
        assert_eq!(changes[0].parent_frn, (2u64 << 48) | 5);
        assert_eq!(changes[0].reason, USN_REASON_FILE_CREATE);

        // Everything below the target is returned when no later record is present.
        target = 201;
        changes.clear();
        let reached = parse_usn_buffer(
            &output[..output.len() - record(0, 0, 0, 0, 0, "abcd").len()],
            target,
            &mut changes,
        )
        .unwrap();
        assert!(!reached);
        assert_eq!(changes.len(), 1);

        // Truncated records and unsupported versions fail rather than silently skipping files.
        let mut bad = 0i64.to_le_bytes().to_vec();
        bad.extend_from_slice(&[1, 2, 3]);
        assert!(parse_usn_buffer(&bad, 10, &mut Vec::new()).is_err());
        let mut wrong_version = 0i64.to_le_bytes().to_vec();
        let mut rec = record((3u64 << 48) | 16, 5, 10, 0, 0, "x");
        rec[4..6].copy_from_slice(&3u16.to_le_bytes());
        wrong_version.extend(rec);
        assert!(parse_usn_buffer(&wrong_version, 100, &mut Vec::new()).is_err());
    }

    fn sample_mft() -> VolumeIndex {
        let mut b = VolumeBuilder::new('C');
        b.set_root_frn((1u64 << 48) | 5);
        let docs_frn = (1u64 << 48) | 20;
        let docs = b.push_record("docs", 0, ATTR_DIRECTORY, 0, 10, 10, 10, docs_frn);
        b.push_record("readme.md", docs, 0, 100, 20, 20, 20, (1u64 << 48) | 21);
        b.push_record("old.txt", docs, 0, 50, 30, 30, 30, (1u64 << 48) | 22);
        b.set_journal(Some(JournalState {
            id: 1,
            next_usn: 100,
        }));
        b.finish(Source::Mft, std::time::Duration::ZERO)
    }

    #[test]
    fn delta_applies_creates_renames_deletes_and_metadata() {
        let index = sample_mft();
        let root_frn = (1u64 << 48) | 5;
        let docs_frn = (1u64 << 48) | 20;
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 300,
            },
            changes: vec![
                // Rename docs\old.txt -> docs\new.txt: both records are replayed.
                UsnChange {
                    frn: (1u64 << 48) | 22,
                    parent_frn: docs_frn,
                    usn: 110,
                    reason: USN_REASON_RENAME_OLD_NAME,
                    attrs: 0,
                    name: "old.txt".into(),
                },
                UsnChange {
                    frn: (1u64 << 48) | 22,
                    parent_frn: docs_frn,
                    usn: 120,
                    reason: USN_REASON_RENAME_NEW_NAME,
                    attrs: 0,
                    name: "new.txt".into(),
                },
                // Create a file in docs.
                UsnChange {
                    frn: (1u64 << 48) | 23,
                    parent_frn: docs_frn,
                    usn: 130,
                    reason: USN_REASON_FILE_CREATE,
                    attrs: 0,
                    name: "fresh.bin".into(),
                },
                // Rename the folder itself: its children stay attached.
                UsnChange {
                    frn: docs_frn,
                    parent_frn: root_frn,
                    usn: 140,
                    reason: USN_REASON_RENAME_OLD_NAME,
                    attrs: ATTR_DIRECTORY,
                    name: "docs".into(),
                },
                UsnChange {
                    frn: docs_frn,
                    parent_frn: root_frn,
                    usn: 150,
                    reason: USN_REASON_RENAME_NEW_NAME,
                    attrs: ATTR_DIRECTORY,
                    name: "papers".into(),
                },
                // Delete readme.md.
                UsnChange {
                    frn: (1u64 << 48) | 21,
                    parent_frn: docs_frn,
                    usn: 160,
                    reason: USN_REASON_FILE_DELETE,
                    attrs: 0,
                    name: "readme.md".into(),
                },
            ],
        };
        let cancel = AtomicBool::new(false);
        let updated = index.apply_usn_delta(&delta, &|_| None, &cancel).unwrap();
        assert_eq!(updated.journal, Some(delta.state));
        assert_eq!(updated.source, Source::Mft);
        let names: Vec<String> = updated
            .by_path
            .iter()
            .map(|&i| updated.full_path(i))
            .collect();
        assert_eq!(
            names,
            vec![
                crate::util::native(r"C:\papers"),
                crate::util::native(r"C:\papers\fresh.bin"),
                crate::util::native(r"C:\papers\new.txt"),
            ]
        );
        let papers = updated
            .by_name
            .iter()
            .copied()
            .find(|&i| updated.name(i) == "papers")
            .unwrap();
        assert!(updated.entry(papers).is_dir());
        assert_eq!(updated.entry(papers).frn, docs_frn);
        assert_eq!(updated.entry(papers).parent, 0);
    }

    #[test]
    fn delta_updates_metadata_for_touched_files_only() {
        let index = sample_mft();
        let docs_frn = (1u64 << 48) | 20;
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 200,
            },
            changes: vec![UsnChange {
                frn: (1u64 << 48) | 21,
                parent_frn: docs_frn,
                usn: 150,
                reason: 0x0000_0002, // DATA_EXTEND
                attrs: 0,
                name: "readme.md".into(),
            }],
        };
        let meta_calls = std::cell::RefCell::new(Vec::new());
        let updated = index
            .apply_usn_delta(
                &delta,
                &|path| {
                    meta_calls.borrow_mut().push(path.to_string());
                    Some(FileMeta {
                        attrs: 0,
                        size: 777,
                        mtime: 1234,
                        ctime: 1000,
                        atime: 1200,
                    })
                },
                &AtomicBool::new(false),
            )
            .unwrap();
        let calls = meta_calls.into_inner();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].ends_with("readme.md"));
        let readme = updated
            .by_name
            .iter()
            .copied()
            .find(|&i| updated.name(i) == "readme.md")
            .unwrap();
        assert_eq!(updated.entry(readme).size, 777);
        assert_eq!(updated.entry(readme).mtime, 1234);
        assert_eq!(updated.entry(readme).ctime, 1000);
        assert_eq!(updated.entry(readme).atime, 1200);
        // Untouched entries keep their original metadata.
        let old = updated
            .by_name
            .iter()
            .copied()
            .find(|&i| updated.name(i) == "old.txt")
            .unwrap();
        assert_eq!(updated.entry(old).size, 50);
    }

    #[test]
    fn deleting_a_directory_drops_its_children() {
        let index = sample_mft();
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 200,
            },
            changes: vec![UsnChange {
                frn: (1u64 << 48) | 20,
                parent_frn: (1u64 << 48) | 5,
                usn: 150,
                reason: USN_REASON_FILE_DELETE,
                attrs: ATTR_DIRECTORY,
                name: "docs".into(),
            }],
        };
        let updated = index
            .apply_usn_delta(&delta, &|_| None, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(updated.len(), 0);
        assert!(updated.by_path.is_empty());
    }

    #[test]
    fn delta_refuses_an_index_without_ntfs_references() {
        let mut b = VolumeBuilder::new('C');
        b.push("plain", 0, 0, 1, 0);
        let walk = b.finish(Source::Walk, std::time::Duration::ZERO);
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 200,
            },
            changes: Vec::new(),
        };
        assert!(
            walk.apply_usn_delta(&delta, &|_| None, &AtomicBool::new(false))
                .is_err()
        );
    }

    #[test]
    fn cancellation_stops_delta_application() {
        let index = sample_mft();
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 200,
            },
            changes: vec![UsnChange {
                frn: (1u64 << 48) | 22,
                parent_frn: (1u64 << 48) | 20,
                usn: 150,
                reason: USN_REASON_FILE_DELETE,
                attrs: 0,
                name: "old.txt".into(),
            }],
        };
        let err = index
            .apply_usn_delta(&delta, &|_| None, &AtomicBool::new(true))
            .err()
            .expect("a cancelled update must fail");
        assert_eq!(err.to_string(), "cancelled");
    }

    #[test]
    fn pending_parent_resolves_to_a_directory_created_later() {
        let index = sample_mft();
        let new_dir_frn = (1u64 << 48) | 30;
        let delta = UsnDelta {
            state: JournalState {
                id: 1,
                next_usn: 300,
            },
            changes: vec![
                // Child record arrives before the directory's own create record.
                UsnChange {
                    frn: (1u64 << 48) | 31,
                    parent_frn: new_dir_frn,
                    usn: 110,
                    reason: USN_REASON_FILE_CREATE,
                    attrs: 0,
                    name: "inside.txt".into(),
                },
                UsnChange {
                    frn: new_dir_frn,
                    parent_frn: (1u64 << 48) | 5,
                    usn: 120,
                    reason: USN_REASON_FILE_CREATE,
                    attrs: ATTR_DIRECTORY,
                    name: "newdir".into(),
                },
            ],
        };
        let updated = index
            .apply_usn_delta(&delta, &|_| None, &AtomicBool::new(false))
            .unwrap();
        let paths: Vec<String> = updated
            .by_path
            .iter()
            .map(|&i| updated.full_path(i))
            .collect();
        assert!(
            paths.contains(&crate::util::native(r"C:\newdir\inside.txt")),
            "{paths:?}"
        );
    }
}
