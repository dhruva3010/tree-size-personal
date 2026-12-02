//! The one thing asked of the desktop directly: showing an item in the file
//! manager, which on Windows is File Explorer.

/// Opens the folder that holds `path` in File Explorer, with the item
/// selected.
#[cfg(windows)]
pub(crate) fn reveal(path: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let wide: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain([0])
        .collect();
    // The shell is reached through COM, which is set up per thread. A thread
    // of our own cannot clash with whatever the calling thread has set up.
    let shown = std::thread::spawn(move || {
        // SAFETY: plain calls into the shell. `wide` is NUL terminated, the
        // id list is freed once, and COM is closed on the thread that opened
        // it.
        unsafe {
            let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
            if CoInitializeEx(std::ptr::null(), mode) < 0 {
                return Err("File Explorer could not be reached.".to_owned());
            }
            let item = ILCreateFromPathW(wide.as_ptr());
            let result = if item.is_null() {
                Err("File Explorer cannot find this item.".to_owned())
            } else {
                let status = SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0);
                ILFree(item);
                if status < 0 {
                    Err(format!(
                        "File Explorer could not be opened (error {status:#010x})."
                    ))
                } else {
                    Ok(())
                }
            };
            CoUninitialize();
            result
        }
    });
    shown
        .join()
        .unwrap_or_else(|_| Err("File Explorer could not be reached.".to_owned()))
}

/// Opens the folder that holds `path` in the file manager, with the item
/// selected if the file manager can do that.
#[cfg(not(windows))]
pub(crate) fn reveal(path: &str) -> Result<(), String> {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let quiet = |command: &mut Command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };

    // Most Linux file managers answer this call and select the item.
    let selected = quiet(Command::new("dbus-send").args([
        "--session",
        "--print-reply",
        "--dest=org.freedesktop.FileManager1",
        "--type=method_call",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1.ShowItems",
        &format!("array:string:{}", file_uri(path)),
        "string:",
    ]));
    if selected {
        return Ok(());
    }
    // Otherwise at least open the folder it is in.
    let folder = Path::new(path).parent().unwrap_or(Path::new(path));
    if quiet(Command::new("xdg-open").arg(folder)) {
        Ok(())
    } else {
        Err("The file manager could not be opened.".to_owned())
    }
}

/// `path` as a `file://` address, with everything outside plain letters,
/// digits and a few safe marks written as `%XX`.
#[cfg(not(windows))]
fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn file_addresses_are_escaped() {
        assert_eq!(super::file_uri("/home/me/a.txt"), "file:///home/me/a.txt");
        assert_eq!(
            super::file_uri("/tmp/a b,c/é#1"),
            "file:///tmp/a%20b%2Cc/%C3%A9%231"
        );
    }
}
