//! The drives a scan can start from.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// The path to scan, such as `C:\`.
    pub path: String,
    /// The volume label. May be empty.
    pub label: String,
    /// `fixed`, `removable`, `network`, `optical` or `other`.
    pub kind: &'static str,
    pub file_system: String,
    /// Capacity in bytes.
    pub total: u64,
    /// Free bytes.
    pub free: u64,
}

/// Lists the drives that are present and readable.
#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use std::ptr;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;

    fn text(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    // SAFETY: takes no arguments and returns a bit per drive letter.
    let present = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for letter in 0..26u8 {
        if present & (1 << letter) == 0 {
            continue;
        }
        let path = format!("{}:\\", char::from(b'A' + letter));
        let root: Vec<u16> = path.encode_utf16().chain([0]).collect();

        // SAFETY: `root` is NUL terminated.
        let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
            DRIVE_FIXED => "fixed",
            DRIVE_REMOVABLE => "removable",
            DRIVE_REMOTE => "network",
            DRIVE_CDROM => "optical",
            _ => "other",
        };

        let (mut total, mut free) = (0u64, 0u64);
        // SAFETY: `root` is NUL terminated and the outputs are writable.
        let ok =
            unsafe { GetDiskFreeSpaceExW(root.as_ptr(), ptr::null_mut(), &mut total, &mut free) };
        if ok == 0 {
            // No disc in the drive, or a network drive that is offline.
            continue;
        }

        let mut label = [0u16; 261];
        let mut file_system = [0u16; 261];
        // SAFETY: `root` is NUL terminated, both buffers are writable for the
        // lengths given and the other outputs are optional.
        unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                file_system.as_mut_ptr(),
                file_system.len() as u32,
            )
        };

        drives.push(Drive {
            path,
            label: text(&label),
            kind,
            file_system: text(&file_system),
            total,
            free,
        });
    }
    drives
}

/// Lists the drives that are present and readable.
///
/// The app targets Windows. Elsewhere this offers the root folder, without
/// capacity figures, so the app can still be run during development.
#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    vec![Drive {
        path: "/".to_owned(),
        label: String::new(),
        kind: "fixed",
        file_system: String::new(),
        total: 0,
        free: 0,
    }]
}

#[cfg(test)]
mod tests {
    #[test]
    fn at_least_one_drive_is_found() {
        let drives = super::list();
        assert!(!drives.is_empty());
        assert!(drives.iter().all(|d| !d.path.is_empty()));
    }
}
