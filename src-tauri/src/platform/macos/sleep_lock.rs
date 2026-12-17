//! macOS sleep lock: an IOKit power assertion prevents idle system sleep.
//!
//! Declared as plain C FFI so no objc bindings are needed; both frameworks are
//! always linked on macOS targets.

use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Mutex, OnceLock};

/// `kCFStringEncodingUTF8`
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
/// `kIOPMAssertionLevelOn`
const IOPM_ASSERTION_LEVEL_ON: u32 = 255;
/// `kIOPMAssertPreventUserIdleSystemSleep`: the display may still dim, but the
/// system will not idle-suspend (lid-close etc. still sleep).
const ASSERTION_TYPE: &str = "PreventUserIdleSystemSleep";

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *mut c_void;
    fn CFRelease(cf: *mut c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: *const c_void,
        level: u32,
        assertion_name: *const c_void,
        assertion_id: *mut u32,
    ) -> c_int;
    fn IOPMAssertionRelease(assertion_id: u32) -> c_int;
}

/// Create an owned `CFString` from a Rust string.
fn cf_string(value: &str) -> Result<*mut c_void, String> {
    let narrow = CString::new(value).map_err(|_| "NUL byte in sleep-lock string".to_string())?;
    // SAFETY: `narrow` outlives the call; the allocator is NULL (the default
    // allocator); the returned object is owned and released by the caller.
    let created = unsafe {
        CFStringCreateWithCString(std::ptr::null(), narrow.as_ptr(), K_CF_STRING_ENCODING_UTF8)
    };
    if created.is_null() {
        Err("CFStringCreateWithCString failed".to_string())
    } else {
        Ok(created)
    }
}

fn release_cf(value: *mut c_void) {
    unsafe { CFRelease(value) };
}

/// Live assertion id. Access is effectively serialized by the coordinator's
/// mutex, but a `Mutex` keeps this self-contained.
static ASSERTION: OnceLock<Mutex<Option<u32>>> = OnceLock::new();

pub(crate) fn apply(on: bool) -> Result<(), String> {
    let slot = ASSERTION.get_or_init(|| Mutex::new(None));
    let mut slot = crate::util::lock_recover(slot);
    if on {
        if slot.is_some() {
            return Ok(()); // already asserted
        }
        let assertion_type = cf_string(ASSERTION_TYPE)?;
        let name = match cf_string("rabbit-chat-studio long task") {
            Ok(name) => name,
            Err(err) => {
                release_cf(assertion_type);
                return Err(err);
            }
        };
        let mut id: u32 = 0;
        let status = unsafe {
            IOPMAssertionCreateWithName(assertion_type, IOPM_ASSERTION_LEVEL_ON, name, &mut id)
        };
        release_cf(name);
        release_cf(assertion_type);
        if status != 0 {
            return Err(format!(
                "IOPMAssertionCreateWithName failed (kern_return {status})"
            ));
        }
        *slot = Some(id);
        Ok(())
    } else {
        let Some(id) = slot.take() else {
            return Ok(());
        };
        let status = unsafe { IOPMAssertionRelease(id) };
        if status != 0 {
            Err(format!("IOPMAssertionRelease failed (kern_return {status})"))
        } else {
            Ok(())
        }
    }
}
