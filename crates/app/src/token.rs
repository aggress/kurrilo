//! Who this process runs as, for the Control API; shared by kurrilo and kurrilo-ctl.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, PSID, TOKEN_INFORMATION_CLASS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel, TokenUser,
};
use windows::Win32::System::SystemServices::SECURITY_MANDATORY_MEDIUM_RID;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PWSTR;

/// One of this process's token's facts, in a buffer aligned for its struct.
fn info(class: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    // SAFETY: a token of our own, closed when dropped; the second call gets a buffer of the size the first asked.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let token = OwnedHandle::from_raw_handle(token.0);
        let token = HANDLE(token.as_raw_handle());
        let mut len = 0;
        let _ = GetTokenInformation(token, class, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        GetTokenInformation(token, class, Some(buf.as_mut_ptr().cast()), len, &mut len).ok()?;
        Some(buf)
    }
}

/// This process's user, as a string SID.
pub fn user() -> Option<String> {
    let buf = info(TokenUser)?;
    // SAFETY: the buffer holds a TOKEN_USER whose SID points inside it.
    unsafe { sid_string((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// Whether this process runs at exactly medium integrity: not elevated, not lowered.
pub fn medium() -> bool {
    info(TokenIntegrityLevel).is_some_and(|buf| {
        // SAFETY: the buffer holds a TOKEN_MANDATORY_LABEL whose SID points inside it.
        let level = unsafe { rid((*buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid) };
        level == Some(SECURITY_MANDATORY_MEDIUM_RID as u32)
    })
}

/// A SID's last part: for an integrity label's SID, its level.
///
/// # Safety
/// `sid` is a valid SID.
pub unsafe fn rid(sid: PSID) -> Option<u32> {
    // SAFETY: as the caller promises; the index is below the count.
    unsafe {
        let count = *GetSidSubAuthorityCount(sid);
        (count > 0).then(|| *GetSidSubAuthority(sid, u32::from(count) - 1))
    }
}

/// # Safety
/// `sid` is a valid SID.
pub unsafe fn sid_string(sid: PSID) -> Option<String> {
    let mut text = PWSTR::null();
    // SAFETY: as the caller promises; the string Windows allocates is freed once copied.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text).ok()?;
        let out = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        out
    }
}
