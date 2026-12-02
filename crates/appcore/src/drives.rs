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
/// Lists the mounted file systems that hold files, leaving out the many
/// that Linux mounts for its own use.
#[cfg(target_os = "linux")]
pub fn list() -> Vec<Drive> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut drives = parse_mounts(&mounts);
    for drive in &mut drives {
        (drive.total, drive.free) = space(&drive.path);
    }
    // A mount that reports no size holds nothing worth scanning.
    drives.retain(|d| d.total > 0 || d.path == "/");
    if drives.is_empty() {
        drives.push(Drive {
            path: "/".to_owned(),
            label: String::new(),
            kind: "fixed",
            file_system: String::new(),
            total: 0,
            free: 0,
        });
    }
    drives
}

/// Picks the drives out of the text of `/proc/self/mounts`.
#[cfg(any(target_os = "linux", test))]
fn parse_mounts(mounts: &str) -> Vec<Drive> {
    const DISK: [&str; 16] = [
        "ext2", "ext3", "ext4", "btrfs", "xfs", "zfs", "f2fs", "bcachefs", "jfs", "reiserfs",
        "ntfs", "ntfs3", "fuseblk", "vfat", "exfat", "overlay",
    ];
    const NETWORK: [&str; 5] = ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs"];
    // Places where systems mount many small things nobody wants listed.
    const HIDDEN: [&str; 6] = ["/boot", "/snap", "/var/lib", "/run/user", "/nix", "/efi"];

    let mut drives: Vec<Drive> = Vec::new();
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let (Some(_device), Some(mount), Some(kind)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = unescape_mount(mount);
        let network = NETWORK.contains(&kind);
        let listed = DISK.contains(&kind) || network;
        // An overlay is only of interest as the root, as inside a container.
        let wanted = listed && (kind != "overlay" || path == "/");
        let hidden = (HIDDEN.iter()).any(|h| path == *h || path.starts_with(&format!("{h}/")));
        if !wanted || hidden || drives.iter().any(|d| d.path == path) {
            continue;
        }
        // The path already says where it is. Only the root needs a name.
        let label = if path == "/" { "System" } else { "" }.to_owned();
        let removable = path.starts_with("/media/") || path.starts_with("/run/media/");
        drives.push(Drive {
            path,
            label,
            kind: if network {
                "network"
            } else if removable {
                "removable"
            } else {
                "fixed"
            },
            file_system: kind.to_owned(),
            total: 0,
            free: 0,
        });
    }
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives
}

/// Mount points are written with `\040` for a space and the like.
#[cfg(any(target_os = "linux", test))]
fn unescape_mount(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = (bytes[i] == b'\\' && i + 3 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[i + 1..i + 4]).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Capacity and free bytes of the file system at `path`, or zeros.
#[cfg(target_os = "linux")]
fn space(path: &str) -> (u64, u64) {
    let Ok(path) = std::ffi::CString::new(path) else {
        return (0, 0);
    };
    // SAFETY: `path` is NUL terminated and `stats` is a plain struct that
    // the call fills in. It is only read after the call reports success.
    unsafe {
        let mut stats: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut stats) != 0 {
            return (0, 0);
        }
        let block = stats.f_frsize as u64;
        (
            (stats.f_blocks as u64).saturating_mul(block),
            (stats.f_bavail as u64).saturating_mul(block),
        )
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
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

    #[test]
    fn linux_mounts_are_filtered() {
        let mounts = "\
sysfs /sys sysfs rw,nosuid 0 0
proc /proc proc rw 0 0
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
tmpfs /run tmpfs rw 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
/dev/loop3 /snap/core22/1122 squashfs ro 0 0
/dev/sda1 /media/me/USB\\040STICK exfat rw 0 0
/dev/sdb1 /mnt/data btrfs rw 0 0
/dev/sdb1 /mnt/data btrfs rw 0 0
nas:/export /mnt/nas nfs4 rw 0 0
overlay /var/lib/docker/overlay2/abc/merged overlay rw 0 0
broken line
";
        let drives = super::parse_mounts(mounts);
        let found: Vec<(&str, &str, &str)> = (drives.iter())
            .map(|d| (d.path.as_str(), d.kind, d.label.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("/", "fixed", "System"),
                ("/media/me/USB STICK", "removable", ""),
                ("/mnt/data", "fixed", ""),
                ("/mnt/nas", "network", ""),
            ]
        );
        // Inside a container the root is an overlay, and it is still listed.
        let drives = super::parse_mounts("overlay / overlay rw 0 0\n");
        assert_eq!(drives.len(), 1);
    }
}
