use std::cmp::Ordering;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt as _;

use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::PCWSTR;

/// Compares two names the way Windows Explorer sorts them, so "page 2" comes before "page 10".
pub(crate) fn compare(a: impl AsRef<OsStr>, b: impl AsRef<OsStr>) -> Ordering {
    let to_wide =
        |name: &OsStr| -> Vec<u16> { name.encode_wide().chain(std::iter::once(0)).collect() };
    let a = to_wide(a.as_ref());
    let b = to_wide(b.as_ref());

    // SAFETY: both buffers are NUL-terminated and stay alive for the duration of the call.
    let result = unsafe { StrCmpLogicalW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())) };

    result.cmp(&0)
}
