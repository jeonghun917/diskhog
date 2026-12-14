//! OS-specific pieces: real on-disk size of a file, free space of a volume,
//! the list of drives, and the UI language.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

/// Sizes of one file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileSizes {
    /// Logical length, what "Size" shows in Explorer.
    pub apparent: u64,
    /// Space actually allocated on the local disk ("Size on disk").
    pub on_disk: u64,
    /// The file is a cloud placeholder (OneDrive "online-only" and the like):
    /// its content is not stored on this disk.
    pub cloud_only: bool,
}

/// Total and free bytes of the volume that holds a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeSpace {
    pub total: u64,
    /// Free bytes available to the current user.
    pub free: u64,
}

/// One drive (Windows) for the `--drives` overview.
#[derive(Clone, Debug)]
pub struct DriveInfo {
    pub root: String,
    pub kind: DriveKind,
    pub space: Option<VolumeSpace>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Unknown,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn round_up(bytes: u64, unit: u64) -> u64 {
    if unit <= 1 { bytes } else { bytes.div_ceil(unit).saturating_mul(unit) }
}

#[cfg(windows)]
pub use self::windows::*;

#[cfg(unix)]
pub use self::unix::*;

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{GetLastError, NO_ERROR};
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    use windows_sys::Win32::Storage::FileSystem::{
        GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW, GetLogicalDrives,
        GetVolumePathNameW, INVALID_FILE_SIZE,
    };

    // File attribute bits (winnt.h).
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    const FILE_ATTRIBUTE_SPARSE_FILE: u32 = 0x0000_0200;
    const FILE_ATTRIBUTE_COMPRESSED: u32 = 0x0000_0800;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

    // GetDriveTypeW results.
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;

    const LANG_KOREAN: u16 = 0x12;

    /// NUL-terminated UTF-16 path. Long absolute paths get the `\\?\` prefix
    /// so the Win32 calls are not limited to MAX_PATH.
    fn wide(path: &Path) -> Vec<u16> {
        let os: &OsStr = path.as_os_str();
        let units: Vec<u16> = os.encode_wide().collect();
        let starts = |p: &str| units.starts_with(&p.encode_utf16().collect::<Vec<_>>());
        let mut out = Vec::with_capacity(units.len() + 9);
        if units.len() >= 248 && path.is_absolute() && !starts(r"\\?\") {
            if starts(r"\\") {
                out.extend(r"\\?\UNC\".encode_utf16());
                out.extend_from_slice(&units[2..]);
            } else {
                out.extend(r"\\?\".encode_utf16());
                out.extend_from_slice(&units);
            }
        } else {
            out.extend_from_slice(&units);
        }
        out.push(0);
        out
    }

    /// Bytes per allocation unit (cluster) of the volume holding `path`.
    pub fn cluster_size(path: &Path) -> u64 {
        let mut root = [0u16; 512];
        let path_w = wide(path);
        // SAFETY: both buffers are valid; the length passed matches `root`.
        let ok = unsafe { GetVolumePathNameW(path_w.as_ptr(), root.as_mut_ptr(), root.len() as u32) };
        if ok == 0 {
            return 4096;
        }
        let (mut spc, mut bps, mut free, mut total) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: `root` is NUL-terminated by GetVolumePathNameW; out-pointers are valid.
        let ok = unsafe { GetDiskFreeSpaceW(root.as_ptr(), &mut spc, &mut bps, &mut free, &mut total) };
        if ok == 0 || spc == 0 || bps == 0 { 4096 } else { u64::from(spc) * u64::from(bps) }
    }

    /// Size of the file as stored on disk after NTFS compression, sparse
    /// ranges or WOF (CompactOS) compression.
    fn compressed_size(path: &Path) -> Option<u64> {
        let path_w = wide(path);
        let mut high = 0u32;
        // SAFETY: `path_w` is NUL-terminated; `high` is a valid out-pointer.
        let low = unsafe { GetCompressedFileSizeW(path_w.as_ptr(), &mut high) };
        // SAFETY: plain FFI call with no arguments.
        if low == INVALID_FILE_SIZE && unsafe { GetLastError() } != NO_ERROR {
            return None;
        }
        Some((u64::from(high) << 32) | u64::from(low))
    }

    /// Apparent and on-disk size of a regular file. `md` should come from a
    /// directory listing (free on Windows, and it carries the attributes).
    /// `path` is only called for compressed, sparse or reparse-point files.
    pub fn file_sizes(md: &Metadata, cluster: u64, path: impl FnOnce() -> PathBuf) -> FileSizes {
        let attrs = md.file_attributes();
        let len = md.file_size();
        let recall = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE;
        if attrs & recall != 0 {
            // Cloud placeholder: never open it, opening may download it.
            return FileSizes { apparent: len, on_disk: 0, cloud_only: true };
        }
        let mut allocated = len;
        let special = FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_REPARSE_POINT;
        if attrs & special != 0
            && let Some(size) = compressed_size(&path())
        {
            allocated = size;
        }
        FileSizes { apparent: len, on_disk: round_up(allocated, cluster), cloud_only: false }
    }

    /// Hard links are not de-duplicated on Windows: finding them needs a file
    /// handle per file, which would make the scan several times slower.
    pub fn hardlink_key(_md: &Metadata) -> Option<(u64, u64)> {
        None
    }

    /// Mount points are reparse points and are never followed, so every
    /// directory we descend into is on the same volume.
    pub fn device_id(_md: &Metadata) -> Option<u64> {
        None
    }

    pub fn volume_space(path: &Path) -> Option<VolumeSpace> {
        let path_w = wide(path);
        let (mut avail, mut total, mut total_free) = (0u64, 0u64, 0u64);
        // SAFETY: `path_w` is NUL-terminated; out-pointers are valid.
        let ok = unsafe { GetDiskFreeSpaceExW(path_w.as_ptr(), &mut avail, &mut total, &mut total_free) };
        (ok != 0).then_some(VolumeSpace { total, free: avail })
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        // SAFETY: plain FFI call with no arguments.
        let mask = unsafe { GetLogicalDrives() };
        let mut drives = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = char::from(b'A' + i as u8);
            let root = format!("{letter}:\\");
            let root_w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `root_w` is NUL-terminated.
            let kind = match unsafe { GetDriveTypeW(root_w.as_ptr()) } {
                DRIVE_FIXED => DriveKind::Fixed,
                DRIVE_REMOVABLE => DriveKind::Removable,
                DRIVE_REMOTE => DriveKind::Network,
                DRIVE_CDROM => DriveKind::Optical,
                DRIVE_RAMDISK => DriveKind::RamDisk,
                _ => DriveKind::Unknown,
            };
            let space = volume_space(Path::new(&root));
            drives.push(DriveInfo { root, kind, space });
        }
        drives
    }

    pub fn ui_language_is_korean() -> bool {
        // SAFETY: plain FFI call with no arguments.
        let langid = unsafe { GetUserDefaultUILanguage() };
        langid & 0x3ff == LANG_KOREAN
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    /// Unix reports allocated blocks directly, so no cluster rounding is needed.
    pub fn cluster_size(_path: &Path) -> u64 {
        1
    }

    pub fn file_sizes(md: &Metadata, _cluster: u64, _path: impl FnOnce() -> PathBuf) -> FileSizes {
        FileSizes { apparent: md.len(), on_disk: md.blocks().saturating_mul(512), cloud_only: false }
    }

    /// `(device, inode)` for files with more than one hard link.
    pub fn hardlink_key(md: &Metadata) -> Option<(u64, u64)> {
        (md.nlink() > 1).then(|| (md.dev(), md.ino()))
    }

    pub fn device_id(md: &Metadata) -> Option<u64> {
        Some(md.dev())
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn volume_space(path: &Path) -> Option<VolumeSpace> {
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: zeroed statvfs is a valid out-parameter; the path is NUL-terminated.
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
        if rc != 0 {
            return None;
        }
        let unit = st.f_frsize as u64;
        Some(VolumeSpace {
            total: (st.f_blocks as u64).saturating_mul(unit),
            free: (st.f_bavail as u64).saturating_mul(unit),
        })
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        let root = "/".to_string();
        let space = volume_space(Path::new("/"));
        vec![DriveInfo { root, kind: DriveKind::Fixed, space }]
    }

    pub fn ui_language_is_korean() -> bool {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty())
            .is_some_and(|v| v.to_ascii_lowercase().starts_with("ko"))
    }
}

#[cfg(test)]
mod tests {
    use super::round_up;

    #[test]
    fn rounds_to_allocation_unit() {
        assert_eq!(round_up(0, 4096), 0);
        assert_eq!(round_up(1, 4096), 4096);
        assert_eq!(round_up(4096, 4096), 4096);
        assert_eq!(round_up(4097, 4096), 8192);
        assert_eq!(round_up(123, 1), 123);
    }
}
