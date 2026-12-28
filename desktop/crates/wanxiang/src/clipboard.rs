use std::cell::{Cell, RefCell};

thread_local! {
    static IN_MEMORY_OVERRIDE: Cell<bool> = const { Cell::new(false) };
    static IN_MEMORY_CLIPBOARD: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Enable or disable in-memory clipboard mode (automatically enabled in [`crate::TestHarness`]
/// so automated tests never touch the user's OS clipboard).
pub fn set_in_memory_override(enabled: bool) {
    IN_MEMORY_OVERRIDE.with(|c| c.set(enabled));
}

/// Read plain text from the clipboard (native OS clipboard on Windows, or in-memory fallback).
pub fn get_text() -> Option<String> {
    if IN_MEMORY_OVERRIDE.with(|c| c.get()) {
        return IN_MEMORY_CLIPBOARD.with(|b| {
            let s = b.borrow();
            if s.is_empty() {
                None
            } else {
                Some(s.clone())
            }
        });
    }

    #[cfg(windows)]
    {
        if let Some(s) = win32::get_text() {
            return Some(s);
        }
    }

    IN_MEMORY_CLIPBOARD.with(|b| {
        let s = b.borrow();
        if s.is_empty() {
            None
        } else {
            Some(s.clone())
        }
    })
}

/// Write plain text to the clipboard.
pub fn set_text(text: &str) {
    IN_MEMORY_CLIPBOARD.with(|b| {
        let mut s = b.borrow_mut();
        s.clear();
        s.push_str(text);
    });

    if IN_MEMORY_OVERRIDE.with(|c| c.get()) {
        return;
    }

    #[cfg(windows)]
    {
        let _ = win32::set_text(text);
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::ptr;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    }

    pub fn get_text() -> Option<String> {
        unsafe {
            if OpenClipboard(ptr::null_mut()) == 0 {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            let result = if !handle.is_null() {
                let ptr = GlobalLock(handle) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let text = String::from_utf16_lossy(slice);
                    GlobalUnlock(handle);
                    Some(text)
                } else {
                    None
                }
            } else {
                None
            };
            CloseClipboard();
            result
        }
    }

    pub fn set_text(text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            if OpenClipboard(ptr::null_mut()) == 0 {
                return false;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if hmem.is_null() {
                CloseClipboard();
                return false;
            }
            let dst = GlobalLock(hmem) as *mut u16;
            if dst.is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return false;
            }
            ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
            GlobalUnlock(hmem);
            let ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
            if !ok {
                GlobalFree(hmem);
            }
            CloseClipboard();
            ok
        }
    }
}
