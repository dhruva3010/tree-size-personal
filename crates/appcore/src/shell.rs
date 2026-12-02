//! The one thing asked of the Windows shell directly: showing an item in
//! File Explorer.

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

#[cfg(not(windows))]
pub(crate) fn reveal(_path: &str) -> Result<(), String> {
    Err("File Explorer is only available on Windows.".to_owned())
}
