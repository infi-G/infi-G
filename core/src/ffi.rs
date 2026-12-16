//! Minimal C ABI surface for the desktop binding spike (U1).
//!
//! One call is enough to prove the path (Rust cdylib → Kotlin/JNA):
//! `infi_g_version` returns a process-static C string. The frozen
//! facade proper stays Rust-side; whatever binding the spike picks
//! (JNA now, UniFFI later by DECISION) wraps these entry points.

use std::ffi::CString;
use std::sync::OnceLock;

/// `infi-G core <version>` as a static C string (never freed).
#[no_mangle]
pub extern "C" fn infi_g_version() -> *const std::ffi::c_char {
    static VERSION: OnceLock<CString> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            CString::new(format!("infi-G core {}", crate::APP_VERSION))
                .expect("version string has no interior NUL")
        })
        .as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_pointer_reads_back() {
        let ptr = infi_g_version();
        assert!(!ptr.is_null());
        let text = unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_str()
            .expect("utf8 version");
        assert_eq!(text, format!("infi-G core {}", crate::APP_VERSION));
        // Stable across calls (static storage).
        assert_eq!(infi_g_version(), ptr);
    }
}
