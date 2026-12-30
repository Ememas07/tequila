//! Windows 2 MB Large Pages (`SeLockMemoryPrivilege`) detection and opt-in
//! Win32 LSA grant (`LsaOpenPolicy` + `LsaAddAccountRights`) via UAC. The game takes large pages for its own allocator where it has the
//! privilege (`larp-core/src/large_pages.rs`, `LARP_LARGE_PAGES`).
//! From larp-more-better's launcher (GPL-3.0-or-later).

use anyhow::{Context, Result, ensure};

/// Windows privilege name required for `VirtualAlloc(..., MEM_LARGE_PAGES)` and
/// mimalloc large OS pages.
pub const PRIVILEGE_NAME: &str = "SeLockMemoryPrivilege";

/// Read-only status of `SeLockMemoryPrivilege` on the current process token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LargePageStatus {
    /// Current process token holds `SeLockMemoryPrivilege` (present in
    /// `TokenPrivileges`; `tequila.exe` / mimalloc can enable it at runtime).
    Available,
    /// Current process is running under a UAC-filtered local Administrator
    /// token (`TokenElevationTypeLimited`), which strips `SeLockMemoryPrivilege`
    /// even after the right is granted and Windows has rebooted.
    FilteredAdminToken,
    /// The launcher runs as administrator (`TokenElevationTypeFull`) without
    /// the right: once granted it is there again only while it runs so.
    ElevatedWithoutRight,
    /// Current process token does not hold `SeLockMemoryPrivilege`.
    NeedsPrivilege,
    /// Status could not be queried (non-Windows host or Win32 query error).
    Unknown,
}

/// Outcome of the opt-in UAC action to grant `SeLockMemoryPrivilege`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnableOutcome {
    /// Local Security Policy was updated; user must sign out or reboot once.
    EnabledNeedsSignOut,
    /// Local Security Policy was updated for a UAC-filtered local Administrator
    /// account; user must sign out/reboot once and launch as Administrator (or
    /// use a standard Windows user account for automatic 2 MB pages without UAC).
    GrantedRebootAndRunAsAdmin,
    /// Privilege was already present on the current process token.
    AlreadyAvailable,
    /// User canceled the UAC prompt; no system changes were made.
    Canceled,
}

/// Strictly validate a Windows SID string matching `^S-1-[0-9]+(-[0-9]+)*$`.
///
/// Rejects empty strings, non-ASCII characters, leading `*`, quotes, commas,
/// whitespace, newlines, and overly long inputs so no command-line or SID
/// injection is possible.
pub fn is_valid_sid(sid: &str) -> bool {
    if sid.len() > 184 {
        return false;
    }
    let Some(rest) = sid.strip_prefix("S-1-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    if first.is_empty() || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    for part in parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    true
}

/// Which half of an administrator's token that Windows splits (UAC) a process has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// `TokenElevationTypeDefault`: the token is not split.
    Whole,
    /// `TokenElevationTypeLimited`.
    Limited,
    /// `TokenElevationTypeFull`.
    Full,
}

/// Classify `LargePageStatus` from `TokenPrivileges` presence and the token's
/// elevation type.
pub fn classify_token_status(has_lock_memory_priv: bool, elevation: Elevation) -> LargePageStatus {
    match elevation {
        _ if has_lock_memory_priv => LargePageStatus::Available,
        Elevation::Limited => LargePageStatus::FilteredAdminToken,
        Elevation::Full => LargePageStatus::ElevatedWithoutRight,
        Elevation::Whole => LargePageStatus::NeedsPrivilege,
    }
}

/// Map a successful LSA grant to the honest post-UAC outcome based on the
/// caller's pre-UAC token status.
pub fn outcome_for_grant_success(pre_uac_status: LargePageStatus) -> EnableOutcome {
    match pre_uac_status {
        LargePageStatus::FilteredAdminToken | LargePageStatus::ElevatedWithoutRight => {
            EnableOutcome::GrantedRebootAndRunAsAdmin
        }
        _ => EnableOutcome::EnabledNeedsSignOut,
    }
}

/// The file that keeps the SID of the account this launcher was given the right for. It only decides what PC Setup
/// says: a UAC-filtered token does not show whether its account has the right.
static RECORD: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Says once, at the start, where that file is.
pub fn set_record(path: std::path::PathBuf) {
    let _ = RECORD.set(path);
}

fn recorded(record: &std::path::Path, sid: &str) -> bool {
    std::fs::read_to_string(record).is_ok_and(|kept| is_valid_sid(sid) && kept.trim() == sid)
}

/// Whether this launcher was given the right for the current account before.
pub fn granted() -> bool {
    #[cfg(windows)]
    {
        RECORD.get().is_some_and(|record| win::current_user_sid().is_ok_and(|sid| recorded(record, &sid)))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Build safe, injection-proof CLI arguments for self-elevated
/// `tequila-launcher.exe --grant-large-pages <SID>`.
pub fn format_runas_params(sid: &str) -> Result<String> {
    ensure!(is_valid_sid(sid), "Invalid Windows SID: {sid}");
    Ok(format!("--grant-large-pages {sid}"))
}

/// Encode a Windows privilege name for `LSA_UNICODE_STRING`.
///
/// Returns `(utf16_with_nul, length_bytes, max_length_bytes)` where
/// `length_bytes` excludes the terminating NUL and `max_length_bytes` includes
/// it, matching the Win32 `LSA_UNICODE_STRING` contract.
pub fn encode_lsa_privilege_utf16(name: &str) -> Result<(Vec<u16>, u16, u16)> {
    ensure!(
        !name.is_empty() && !name.contains('\0'),
        "Invalid LSA privilege name"
    );
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    let byte_len = wide
        .len()
        .checked_mul(2)
        .and_then(|n| u16::try_from(n).ok())
        .context("LSA privilege name exceeds u16 byte length")?;
    wide.push(0);
    let max_byte_len = wide
        .len()
        .checked_mul(2)
        .and_then(|n| u16::try_from(n).ok())
        .context("LSA privilege name exceeds u16 maximum byte length")?;
    Ok((wide, byte_len, max_byte_len))
}

/// Format a nonzero Win32 error code returned from the elevated LSA worker.
pub fn format_win32_error_code(code: u32) -> String {
    match code {
        5 => "Access denied (Win32 error 5)".into(),
        87 => "Invalid parameter (Win32 error 87)".into(),
        1317 => "Account does not exist (Win32 error 1317)".into(),
        1337 => "Invalid Windows SID (Win32 error 1337)".into(),
        other => format!("Win32 error {other} (0x{other:08X})"),
    }
}

/// Query whether the current process token holds `SeLockMemoryPrivilege` or is
/// half of an Administrator token split by UAC (`TokenElevationType`).
pub fn detect_status() -> LargePageStatus {
    #[cfg(windows)]
    {
        win::detect_status()
    }
    #[cfg(not(windows))]
    {
        LargePageStatus::Unknown
    }
}

/// Trigger opt-in UAC elevation to grant `SeLockMemoryPrivilege` to the
/// **current non-elevated user's SID** via direct Win32 LSA APIs.
#[cfg(windows)]
pub fn enable_for_current_user() -> Result<EnableOutcome> {
    win::enable_for_current_user()
}

/// Elevated worker entry point invoked via
/// `tequila-launcher.exe --grant-large-pages <SID>`.
///
/// Returns `0` on success or the exact Win32 error code (`LsaNtStatusToWinError`
/// / `GetLastError`) on failure so the parent process can report it cleanly
/// without any temp files or file-based error channels.
#[cfg(windows)]
pub fn apply_elevated_grant_exit_code(sid: &str) -> u32 {
    win::apply_elevated_grant_exit_code(sid)
}

#[cfg(not(windows))]
pub fn apply_elevated_grant_exit_code(sid: &str) -> u32 {
    if !is_valid_sid(sid) {
        return 87;
    }
    50 // ERROR_NOT_SUPPORTED
}

#[cfg(windows)]
mod win {
    use super::*;
    use anyhow::bail;
    use core::ffi::c_void;
    use windows::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_CANCELLED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
                HANDLE, HLOCAL, LUID, LocalFree, RPC_E_CHANGED_MODE, WAIT_OBJECT_0, WAIT_TIMEOUT,
            },
            Security::{
                Authentication::Identity::{
                    LSA_HANDLE, LSA_OBJECT_ATTRIBUTES, LSA_UNICODE_STRING, LsaAddAccountRights,
                    LsaClose, LsaNtStatusToWinError, LsaOpenPolicy, POLICY_CREATE_ACCOUNT,
                    POLICY_LOOKUP_NAMES,
                },
                Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW},
                GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSID,
                SE_LOCK_MEMORY_NAME, TOKEN_ELEVATION_TYPE, TOKEN_PRIVILEGES, TOKEN_QUERY,
                TOKEN_USER, TokenElevationType, TokenElevationTypeFull, TokenElevationTypeLimited,
                TokenPrivileges, TokenUser,
            },
            System::{
                Com::{
                    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
                    CoUninitialize,
                },
                Threading::{
                    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
                },
            },
            UI::{
                Shell::{
                    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
                },
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HSTRING, PCWSTR, PWSTR, w},
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct LocalMemGuard(*mut c_void);
    impl Drop for LocalMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0)));
                }
            }
        }
    }

    struct LsaPolicyGuard(LSA_HANDLE);
    impl Drop for LsaPolicyGuard {
        fn drop(&mut self) {
            if self.0.0 != 0 {
                unsafe {
                    let _ = LsaClose(self.0);
                }
            }
        }
    }

    struct ComApartmentGuard {
        uninit: bool,
    }
    impl ComApartmentGuard {
        fn init() -> Result<Self> {
            let hr =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            if hr.is_ok() {
                Ok(Self { uninit: true })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self { uninit: false })
            } else {
                Err(windows::core::Error::from_hresult(hr))
                    .context("CoInitializeEx failed before ShellExecuteExW")
            }
        }
    }
    impl Drop for ComApartmentGuard {
        fn drop(&mut self) {
            if self.uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn open_current_token() -> Result<HandleGuard> {
        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
                .context("OpenProcessToken failed")?;
        }
        Ok(HandleGuard(token))
    }

    pub fn detect_status() -> LargePageStatus {
        match detect_status_inner() {
            Ok(status) => status,
            Err(_) => LargePageStatus::Unknown,
        }
    }

    fn detect_status_inner() -> Result<LargePageStatus> {
        let token = open_current_token()?;
        let mut target_luid = LUID::default();
        unsafe {
            LookupPrivilegeValueW(None, SE_LOCK_MEMORY_NAME, &mut target_luid)
                .context("LookupPrivilegeValueW(SeLockMemoryPrivilege) failed")?;
        }

        let mut needed = 0u32;
        let probe = unsafe { GetTokenInformation(token.0, TokenPrivileges, None, 0, &mut needed) };
        if probe.is_ok() || needed == 0 {
            return Ok(LargePageStatus::Unknown);
        }
        if let Err(err) = probe
            && err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
        {
            return Err(err.into());
        }

        let words = (needed as usize).div_ceil(size_of::<u64>());
        let mut buf = vec![0u64; words];
        unsafe {
            GetTokenInformation(
                token.0,
                TokenPrivileges,
                Some(buf.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
            .context("GetTokenInformation(TokenPrivileges) failed")?;
        }

        let header_offset = std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges);
        ensure!(
            (needed as usize) >= header_offset,
            "Truncated TOKEN_PRIVILEGES buffer"
        );
        let tp = unsafe { &*(buf.as_ptr().cast::<TOKEN_PRIVILEGES>()) };
        let count = tp.PrivilegeCount as usize;
        let max_entries = (needed as usize - header_offset) / size_of::<LUID_AND_ATTRIBUTES>();
        ensure!(count <= max_entries, "Invalid TOKEN_PRIVILEGES count");

        let entries_ptr = unsafe {
            buf.as_ptr()
                .cast::<u8>()
                .add(header_offset)
                .cast::<LUID_AND_ATTRIBUTES>()
        };
        let entries = unsafe { std::slice::from_raw_parts(entries_ptr, count) };
        let has_priv = entries.iter().any(|entry| {
            entry.Luid.LowPart == target_luid.LowPart && entry.Luid.HighPart == target_luid.HighPart
        });
        if has_priv {
            return Ok(classify_token_status(true, Elevation::Whole));
        }

        // Check whether Windows UAC filtered this local Administrator token
        // (TokenElevationTypeLimited strips SeLockMemoryPrivilege even after
        // grant + reboot unless launched elevated).
        let mut elev_type = TOKEN_ELEVATION_TYPE::default();
        let mut elev_len = 0u32;
        let elev_ok = unsafe {
            GetTokenInformation(
                token.0,
                TokenElevationType,
                Some((&mut elev_type as *mut TOKEN_ELEVATION_TYPE).cast()),
                size_of::<TOKEN_ELEVATION_TYPE>() as u32,
                &mut elev_len,
            )
            .is_ok()
        };
        let known = elev_ok && (elev_len as usize) >= size_of::<TOKEN_ELEVATION_TYPE>();
        let elevation = if known && elev_type == TokenElevationTypeLimited {
            Elevation::Limited
        } else if known && elev_type == TokenElevationTypeFull {
            Elevation::Full
        } else {
            Elevation::Whole
        };
        Ok(classify_token_status(false, elevation))
    }

    pub fn current_user_sid() -> Result<String> {
        let token = open_current_token()?;
        let mut needed = 0u32;
        let probe = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) };
        if let Err(err) = probe
            && err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
        {
            return Err(err).context("GetTokenInformation(TokenUser) size query failed");
        }
        ensure!(
            needed as usize >= size_of::<TOKEN_USER>(),
            "Invalid TokenUser buffer size"
        );
        let words = (needed as usize).div_ceil(size_of::<u64>());
        let mut buf = vec![0u64; words];
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(buf.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
            .context("GetTokenInformation(TokenUser) failed")?;
        }
        let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
        let mut raw_sid = PWSTR::null();
        unsafe {
            ConvertSidToStringSidW(user.User.Sid, &mut raw_sid)
                .context("ConvertSidToStringSidW failed")?;
        }
        let _guard = LocalMemGuard(raw_sid.0.cast());
        let sid = unsafe { raw_sid.to_string() }.context("Invalid UTF-16 SID string")?;
        ensure!(is_valid_sid(&sid), "Resolved invalid Windows SID: {sid}");
        Ok(sid)
    }

    /// Grant `SeLockMemoryPrivilege` directly through Win32 LSA APIs on the
    /// validated SID. Zero temp files, zero `secedit`, additive by construction.
    pub fn apply_elevated_grant_exit_code(sid: &str) -> u32 {
        if !is_valid_sid(sid) {
            return ERROR_INVALID_PARAMETER.0;
        }
        let sid_h = HSTRING::from(sid);
        let mut psid = PSID::default();
        if let Err(err) = unsafe { ConvertStringSidToSidW(&sid_h, &mut psid) } {
            let code = (err.code().0 as u32) & 0xFFFF;
            return if code != 0 {
                code
            } else {
                ERROR_INVALID_PARAMETER.0
            };
        }
        let _sid_guard = LocalMemGuard(psid.0);

        let attrs = LSA_OBJECT_ATTRIBUTES {
            Length: size_of::<LSA_OBJECT_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        let desired = (POLICY_CREATE_ACCOUNT | POLICY_LOOKUP_NAMES) as u32;
        let mut policy = LSA_HANDLE::default();
        let open_status = unsafe { LsaOpenPolicy(None, &attrs, desired, &mut policy) };
        let open_err = unsafe { LsaNtStatusToWinError(open_status) };
        if open_err != 0 {
            return open_err;
        }
        let policy_guard = LsaPolicyGuard(policy);

        let Ok((mut wide, byte_len, max_byte_len)) = encode_lsa_privilege_utf16(PRIVILEGE_NAME)
        else {
            return ERROR_INVALID_PARAMETER.0;
        };
        let right = LSA_UNICODE_STRING {
            Length: byte_len,
            MaximumLength: max_byte_len,
            Buffer: PWSTR(wide.as_mut_ptr()),
        };
        let add_status = unsafe { LsaAddAccountRights(policy_guard.0, psid, &[right]) };
        unsafe { LsaNtStatusToWinError(add_status) }
    }

    pub fn enable_for_current_user() -> Result<EnableOutcome> {
        let pre_status = detect_status();
        if pre_status == LargePageStatus::Available {
            return Ok(EnableOutcome::AlreadyAvailable);
        }
        // CRITICAL: Resolve the real (non-elevated) user's SID BEFORE UAC so
        // elevating via a separate admin account still grants to this user.
        let sid = current_user_sid()?;
        let params = format_runas_params(&sid)?;
        let Some(exit_code) =
            run_self_elevated(&params, "Failed to start elevated Large Pages setup")?
        else {
            return Ok(EnableOutcome::Canceled);
        };
        if exit_code != 0 {
            bail!(
                "Failed to grant SeLockMemoryPrivilege: {}",
                format_win32_error_code(exit_code)
            );
        }
        if let Some(record) = RECORD.get()
            && let Err(error) = std::fs::write(record, &sid)
        {
            eprintln!("launcher: that large pages are allowed could not be kept: {error}");
        }
        Ok(outcome_for_grant_success(pre_status))
    }

    pub fn run_self_elevated(params: &str, start_failure: &'static str) -> Result<Option<u32>> {
        let exe = std::env::current_exe().context("Cannot locate launcher executable")?;
        let file_h = HSTRING::from(exe.as_path());
        let params_h = HSTRING::from(params);

        let _com = ComApartmentGuard::init()?;

        let mut op = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file_h.as_ptr()),
            lpParameters: PCWSTR(params_h.as_ptr()),
            lpDirectory: PCWSTR::null(),
            // Use SW_SHOWNORMAL (never SW_HIDE) on elevated runas to avoid AV/EDR heuristics.
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };

        let launch_res = unsafe { ShellExecuteExW(&mut op) };
        if let Err(err) = launch_res {
            if err.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(err).context(start_failure);
        }

        let proc_guard = HandleGuard(op.hProcess);
        let wait = unsafe { WaitForSingleObject(proc_guard.0, 120_000) };
        if wait == WAIT_TIMEOUT {
            return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
        }
        ensure!(wait == WAIT_OBJECT_0, "Elevated setup wait failed");

        let mut exit_code = 1u32;
        unsafe {
            GetExitCodeProcess(proc_guard.0, &mut exit_code)
                .context("GetExitCodeProcess failed")?;
        }
        Ok(Some(exit_code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-3623811015-3361044348-30300820-1001";

    #[test]
    fn only_a_plain_sid_reaches_the_elevated_program() {
        assert_eq!(format_runas_params(SID).unwrap(), format!("--grant-large-pages {SID}"));
        for bad in ["", "S-1-", "*S-1-5-32-544", "S-1-5-21 --x", "S-1-5-21\"", "S-1-5-21\n", "S-1-5--1", "s-1-5-21"] {
            assert!(format_runas_params(bad).is_err(), "{bad:?}");
            assert_eq!(apply_elevated_grant_exit_code(bad), 87);
        }
    }

    #[test]
    fn an_administrator_hears_that_the_right_alone_is_not_enough() {
        for elevation in [Elevation::Whole, Elevation::Limited, Elevation::Full] {
            assert_eq!(classify_token_status(true, elevation), LargePageStatus::Available);
        }
        assert_eq!(classify_token_status(false, Elevation::Limited), LargePageStatus::FilteredAdminToken);
        assert_eq!(classify_token_status(false, Elevation::Full), LargePageStatus::ElevatedWithoutRight);
        assert_eq!(classify_token_status(false, Elevation::Whole), LargePageStatus::NeedsPrivilege);
        for administrator in [LargePageStatus::FilteredAdminToken, LargePageStatus::ElevatedWithoutRight] {
            assert_eq!(outcome_for_grant_success(administrator), EnableOutcome::GrantedRebootAndRunAsAdmin);
        }
        assert_eq!(outcome_for_grant_success(LargePageStatus::NeedsPrivilege), EnableOutcome::EnabledNeedsSignOut);
    }

    #[test]
    fn a_grant_is_remembered_for_its_own_account_alone() {
        let temp = tempfile::tempdir().unwrap();
        let record = temp.path().join("large-pages-granted");
        assert!(!recorded(&record, SID));
        std::fs::write(&record, format!("{SID}\n")).unwrap();
        assert!(recorded(&record, SID));
        assert!(!recorded(&record, "S-1-5-21-1") && !recorded(&record, ""));
    }

    #[test]
    fn the_name_of_the_right_is_counted_in_bytes() {
        let (wide, bytes, room) = encode_lsa_privilege_utf16(PRIVILEGE_NAME).unwrap();
        assert_eq!((wide.len(), bytes, room), (22, 42, 44));
    }

    #[cfg(windows)]
    #[test]
    fn this_account_can_be_asked() {
        assert_ne!(detect_status(), LargePageStatus::Unknown);
        assert!(is_valid_sid(&win::current_user_sid().unwrap()));
    }
}
