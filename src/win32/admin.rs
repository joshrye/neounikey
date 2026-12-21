//! Administrator elevation and Task Scheduler management for "Run as admin".
//!
//! Creates/updates/deletes an on-demand root Task Scheduler task (`\NeoUnikey`) with
//! `RunLevel=HighestAvailable` and `LogonType=InteractiveToken` (no logon trigger; startup is
//! always handled by `HKCU\...\Run`), using `%SystemRoot%\System32\schtasks.exe` with a UTF-16LE
//! XML definition. Changing the task while un-elevated prompts UAC once via
//! `ShellExecuteExW("runas")` to invoke a hidden helper instance of this executable.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, GetLastError, HWND, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SW_HIDE,
};

use crate::win32::{bring_window_to_front, from_wide, to_wide};

pub const TASK_NAME: &str = r"\NeoUnikey";

const ARG_REGISTER: &str = "--admin-register";
const ARG_DELETE: &str = "--admin-delete";
const ARG_FROM_TASK: &str = "--from-task";

static RELAUNCH_VIA_TASK: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminCommand {
    Register,
    Delete,
}

impl AdminCommand {
    fn as_arg(self) -> &'static str {
        match self {
            Self::Register => ARG_REGISTER,
            Self::Delete => ARG_DELETE,
        }
    }

    fn from_args(args: &[String]) -> Option<Self> {
        if args.len() != 1 {
            return None;
        }
        match args[0].as_str() {
            ARG_REGISTER => Some(Self::Register),
            ARG_DELETE => Some(Self::Delete),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminOpResult {
    Ok,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminLaunchOutcome {
    /// Proceed starting the current process normally.
    Continue,
    /// Elevated instance was started via Task Scheduler; caller should exit.
    LaunchedTask,
    /// Task setup was cancelled or failed, or the task points to a different executable;
    /// caller should persist `run_as_admin = false`.
    FallbackToStandard { error: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskState {
    Missing,
    MatchesCurrentExe,
    DifferentExe,
    Unknown,
}

pub fn request_relaunch_via_task() {
    allow_set_foreground_any();
    RELAUNCH_VIA_TASK.store(true, Ordering::SeqCst);
}

fn allow_set_foreground_any() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

pub fn take_relaunch_via_task() -> bool {
    RELAUNCH_VIA_TASK.swap(false, Ordering::SeqCst)
}

pub fn launched_from_task() -> bool {
    std::env::args().skip(1).any(|a| a == ARG_FROM_TASK)
}

/// Runs an elevated Task Scheduler helper CLI command if present and returns the exit code.
pub fn handle_cli_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = AdminCommand::from_args(&args)?;
    if !is_elevated() {
        return Some(2);
    }
    // Hand UAC-granted foreground rights back to the waiting un-elevated window.
    allow_set_foreground_any();
    let res = match cmd {
        AdminCommand::Register => register_task(),
        AdminCommand::Delete => delete_task(),
    };
    Some(if res.is_ok() { 0 } else { 1 })
}

/// Returns `true` if the current process token is elevated.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

/// Enables or updates the on-demand `\NeoUnikey` scheduled task, prompting UAC if not currently elevated.
pub fn enable_admin_task(owner: HWND) -> AdminOpResult {
    if is_elevated() {
        return match register_task() {
            Ok(()) => AdminOpResult::Ok,
            Err(e) => AdminOpResult::Failed(e),
        };
    }
    elevate_and_run(owner, AdminCommand::Register)
}

/// Deletes the `\NeoUnikey` scheduled task, prompting UAC if not currently elevated.
pub fn disable_admin_task(owner: HWND) -> AdminOpResult {
    if is_elevated() {
        return match delete_task() {
            Ok(()) => AdminOpResult::Ok,
            Err(e) => AdminOpResult::Failed(e),
        };
    }
    elevate_and_run(owner, AdminCommand::Delete)
}

/// Ensures the `\NeoUnikey` scheduled task exists (registering it via UAC if missing)
/// and attempts to hand off an un-elevated startup to the elevated task instance.
///
/// Persists standard mode (`run_as_admin = false`) without relaunching when the task is
/// readable and points to a different executable path.
pub fn try_launch_task_for_current_exe() -> AdminLaunchOutcome {
    if launched_from_task() || is_elevated() {
        return AdminLaunchOutcome::Continue;
    }
    let exe_str = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    match query_task_state(exe_str.as_deref()) {
        TaskState::MatchesCurrentExe => {
            if run_task().is_ok() {
                AdminLaunchOutcome::LaunchedTask
            } else {
                AdminLaunchOutcome::Continue
            }
        }
        TaskState::Missing => match enable_admin_task(ptr::null_mut()) {
            AdminOpResult::Ok => {
                if run_task().is_ok() {
                    AdminLaunchOutcome::LaunchedTask
                } else {
                    AdminLaunchOutcome::Continue
                }
            }
            AdminOpResult::Cancelled => AdminLaunchOutcome::FallbackToStandard { error: None },
            AdminOpResult::Failed(e) => AdminLaunchOutcome::FallbackToStandard { error: Some(e) },
        },
        TaskState::DifferentExe => AdminLaunchOutcome::FallbackToStandard { error: None },
        TaskState::Unknown => AdminLaunchOutcome::Continue,
    }
}

/// Triggers the `\NeoUnikey` scheduled task via `schtasks.exe /Run`.
pub fn run_task() -> Result<(), String> {
    // Pass foreground activation rights to the elevated task instance when allowed.
    allow_set_foreground_any();
    let out = schtasks_cmd()
        .args(["/Run", "/TN", TASK_NAME])
        .output()
        .map_err(|e| format!("Failed to start schtasks.exe: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format_schtasks_error("run", out.status.code(), &out.stderr, &out.stdout))
    }
}

fn register_task() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Failed to resolve exe path: {e}"))?;
    let exe_str = exe.to_string_lossy();
    let work_dir = exe
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());
    let sid = current_user_sid()?;
    let xml = build_task_xml(&sid, &exe_str, &work_dir);
    let xml_bytes = encode_utf16le_with_bom(&xml);
    let tmp = TempXmlFile::create(&xml_bytes)?;

    let out = schtasks_cmd()
        .arg("/Create")
        .arg("/TN")
        .arg(TASK_NAME)
        .arg("/XML")
        .arg(&tmp.path)
        .arg("/F")
        .output()
        .map_err(|e| format!("Failed to start schtasks.exe: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format_schtasks_error("create", out.status.code(), &out.stderr, &out.stdout))
    }
}

fn delete_task() -> Result<(), String> {
    if !task_exists_elevated() {
        return Ok(());
    }
    let out = schtasks_cmd()
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .output()
        .map_err(|e| format!("Failed to start schtasks.exe: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format_schtasks_error("delete", out.status.code(), &out.stderr, &out.stdout))
    }
}

fn task_exists_elevated() -> bool {
    schtasks_cmd()
        .args(["/Query", "/TN", TASK_NAME])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn classify_task_query(
    query_succeeded: bool,
    stdout: &[u8],
    current_exe: Option<&str>,
) -> TaskState {
    if !query_succeeded {
        return TaskState::Missing;
    }
    let Some(xml) = decode_schtasks_xml(stdout) else {
        return TaskState::Unknown;
    };
    let Some(task_cmd) = extract_xml_command(&xml) else {
        return TaskState::Unknown;
    };
    match current_exe {
        Some(exe) if paths_equal_windows(&task_cmd, exe) => TaskState::MatchesCurrentExe,
        Some(_) => TaskState::DifferentExe,
        None => TaskState::MatchesCurrentExe,
    }
}

fn query_task_state(current_exe: Option<&str>) -> TaskState {
    let Ok(out) = schtasks_cmd()
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .output()
    else {
        return TaskState::Unknown;
    };
    classify_task_query(out.status.success(), &out.stdout, current_exe)
}

fn elevate_and_run(owner: HWND, cmd: AdminCommand) -> AdminOpResult {
    let Ok(exe) = std::env::current_exe() else {
        return AdminOpResult::Failed("Failed to resolve executable path.".into());
    };
    let dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let wverb = to_wide("runas");
    let wfile = to_wide(&exe.to_string_lossy());
    let wparams = to_wide(cmd.as_arg());
    let wdir = to_wide(&dir.to_string_lossy());

    let mut sei = SHELLEXECUTEINFOW::default();
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.hwnd = owner;
    sei.lpVerb = wverb.as_ptr();
    sei.lpFile = wfile.as_ptr();
    sei.lpParameters = wparams.as_ptr();
    sei.lpDirectory = wdir.as_ptr();
    sei.nShow = SW_HIDE;

    if unsafe { ShellExecuteExW(&mut sei) } == 0 {
        let err = unsafe { GetLastError() };
        bring_window_to_front(owner);
        return if err == ERROR_CANCELLED {
            AdminOpResult::Cancelled
        } else {
            AdminOpResult::Failed(format!("ShellExecuteExW failed (error {err})."))
        };
    }
    if sei.hProcess.is_null() {
        bring_window_to_front(owner);
        return AdminOpResult::Failed("Elevated helper did not return a process handle.".into());
    }

    let wait = unsafe { WaitForSingleObject(sei.hProcess, 30_000) };
    let mut exit_code = 1u32;
    let got_code =
        wait == WAIT_OBJECT_0 && unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) } != 0;
    unsafe { CloseHandle(sei.hProcess) };
    bring_window_to_front(owner);

    if !got_code {
        return AdminOpResult::Failed("Timed out waiting for Task Scheduler helper.".into());
    }
    if exit_code == 0 {
        AdminOpResult::Ok
    } else {
        AdminOpResult::Failed(format!("Task Scheduler helper exited with code {exit_code}."))
    }
}

fn schtasks_path() -> PathBuf {
    let mut buf = vec![0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len > 0 && (len as usize) < buf.len() {
        PathBuf::from(from_wide(&buf[..len as usize])).join("schtasks.exe")
    } else if (len as usize) >= buf.len() {
        let mut big = vec![0u16; len as usize + 1];
        let len2 = unsafe { GetSystemDirectoryW(big.as_mut_ptr(), big.len() as u32) };
        if len2 > 0 && (len2 as usize) < big.len() {
            return PathBuf::from(from_wide(&big[..len2 as usize])).join("schtasks.exe");
        }
        PathBuf::from("schtasks.exe")
    } else {
        PathBuf::from("schtasks.exe")
    }
}

fn schtasks_cmd() -> Command {
    let mut cmd = Command::new(schtasks_path());
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn current_user_sid() -> Result<String, String> {
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(format!("OpenProcessToken failed (error {}).", GetLastError()));
        }
        let mut needed = 0u32;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            let err = GetLastError();
            CloseHandle(token);
            return Err(format!("GetTokenInformation size query failed (error {err})."));
        }
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let byte_len = buf.len() * 8;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            byte_len as u32,
            &mut needed,
        );
        let err = if ok == 0 { GetLastError() } else { 0 };
        CloseHandle(token);
        if ok == 0 {
            return Err(format!("GetTokenInformation failed (error {err})."));
        }
        let min_size = std::mem::size_of::<TOKEN_USER>();
        if byte_len < min_size || (needed as usize) < min_size {
            return Err(format!(
                "GetTokenInformation returned short TOKEN_USER buffer ({needed} bytes)."
            ));
        }
        const { assert!(std::mem::align_of::<TOKEN_USER>() <= std::mem::align_of::<u64>()) };
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut sid_str = ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_str) == 0 || sid_str.is_null() {
            return Err(format!("ConvertSidToStringSidW failed (error {}).", GetLastError()));
        }
        struct LocalFreeGuard(*mut u16);
        impl Drop for LocalFreeGuard {
            fn drop(&mut self) {
                unsafe { LocalFree(self.0.cast()) };
            }
        }
        let _free_sid = LocalFreeGuard(sid_str);
        let mut len = 0usize;
        while *sid_str.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str, len));
        Ok(sid)
    }
}

fn format_schtasks_error(op: &str, code: Option<i32>, stderr: &[u8], stdout: &[u8]) -> String {
    let raw = if !stderr.is_empty() { stderr } else { stdout };
    let msg = String::from_utf8_lossy(raw).trim().to_string();
    if msg.is_empty() {
        format!("schtasks /{op} failed (exit code {:?}).", code)
    } else {
        format!("schtasks /{op} failed (exit code {:?}): {msg}", code)
    }
}

struct TempXmlFile {
    path: PathBuf,
}

impl TempXmlFile {
    fn create(bytes: &[u8]) -> Result<Self, String> {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for attempt in 0..16u32 {
            let path = dir.join(format!("neounikey_task_{pid}_{nanos}_{attempt}.xml"));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(bytes) {
                        drop(f);
                        let _ = std::fs::remove_file(&path);
                        return Err(format!("Failed to write task XML: {e}"));
                    }
                    return Ok(Self { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Failed to create temp task XML: {e}")),
            }
        }
        Err("Failed to allocate unique temp task XML path.".into())
    }
}

impl Drop for TempXmlFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn build_task_xml(user_sid: &str, exe_path: &str, working_dir: &str) -> String {
    let sid_esc = xml_escape(user_sid);
    let exe_esc = xml_escape(exe_path);
    let dir_esc = xml_escape(working_dir);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>Run NeoUnikey with administrator privileges</Description>\r\n\
  </RegistrationInfo>\r\n\
  <Triggers />\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <UserId>{sid_esc}</UserId>\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>true</AllowHardTerminate>\r\n\
    <StartWhenAvailable>false</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <IdleSettings>\r\n\
      <StopOnIdleEnd>false</StopOnIdleEnd>\r\n\
      <RestartOnIdle>false</RestartOnIdle>\r\n\
    </IdleSettings>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <WakeToRun>false</WakeToRun>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>4</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>&quot;{exe_esc}&quot;</Command>\r\n\
      <Arguments>{ARG_FROM_TASK}</Arguments>\r\n\
      <WorkingDirectory>{dir_esc}</WorkingDirectory>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

fn encode_utf16le_with_bom(s: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + s.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in s.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    bytes
}

fn decode_schtasks_xml(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    if bytes.contains(&0) && bytes.len() % 2 == 0 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn extract_xml_command(xml: &str) -> Option<String> {
    let start = xml.find("<Command>")? + "<Command>".len();
    let end = xml[start..].find("</Command>")? + start;
    let raw = xml[start..end].trim();
    Some(xml_unescape(raw))
}

fn normalize_windows_path(s: &str) -> String {
    let trimmed = s.trim().trim_matches('"');
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    stripped.replace('/', "\\").to_lowercase()
}

fn paths_equal_windows(a: &str, b: &str) -> bool {
    normalize_windows_path(a) == normalize_windows_path(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_command_parses_strict_single_flags() {
        assert_eq!(
            AdminCommand::from_args(&[ARG_REGISTER.into()]),
            Some(AdminCommand::Register)
        );
        assert_eq!(
            AdminCommand::from_args(&[ARG_DELETE.into()]),
            Some(AdminCommand::Delete)
        );
        assert_eq!(
            AdminCommand::from_args(&["--admin-register-autostart".into()]),
            None
        );
        assert_eq!(AdminCommand::from_args(&[ARG_FROM_TASK.into()]), None);
        assert_eq!(
            AdminCommand::from_args(&[ARG_REGISTER.into(), "extra".into()]),
            None
        );
        assert_eq!(AdminCommand::from_args(&[]), None);
    }

    #[test]
    fn task_xml_escapes_unicode_paths_and_has_no_logon_trigger() {
        let exe = r"C:\Apps\A&B <Test>\Tiếng Việt\neounikey.exe";
        let dir = r"C:\Apps\A&B <Test>\Tiếng Việt";
        let sid = "S-1-5-21-1000-2000-3000-1001";

        let xml = build_task_xml(sid, exe, dir);
        assert!(xml.contains("<Triggers />"));
        assert!(!xml.contains("<LogonTrigger>"));
        assert!(xml.contains(&format!("<UserId>{sid}</UserId>")));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<AllowStartOnDemand>true</AllowStartOnDemand>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains("<Arguments>--from-task</Arguments>"));
        assert!(xml.contains(r"A&amp;B &lt;Test&gt;\Tiếng Việt\neounikey.exe"));

        let extracted = extract_xml_command(&xml).expect("command extracted");
        assert!(paths_equal_windows(&extracted, exe));

        let encoded = encode_utf16le_with_bom(&xml);
        assert_eq!(&encoded[..2], &[0xFF, 0xFE]);
        let decoded = decode_schtasks_xml(&encoded).expect("decode utf16le");
        assert_eq!(decoded, xml);
    }

    #[test]
    fn windows_path_comparison_ignores_quotes_slashes_and_case() {
        assert!(paths_equal_windows(
            r#""C:\Program Files\NeoUnikey\neounikey.exe""#,
            r"c:/program files/neounikey/NEOUNIKEY.EXE"
        ));
        assert!(!paths_equal_windows(
            r"C:\Old\neounikey.exe",
            r"C:\New\neounikey.exe"
        ));
    }

    #[test]
    fn classify_task_query_distinguishes_missing_matching_different_and_unknown() {
        let xml = build_task_xml(
            "S-1-5-21-1000-2000-3000-1001",
            r"C:\Apps\NeoUnikey\neounikey.exe",
            r"C:\Apps\NeoUnikey",
        );
        let encoded = encode_utf16le_with_bom(&xml);

        assert_eq!(
            classify_task_query(false, &[], Some(r"C:\Apps\NeoUnikey\neounikey.exe")),
            TaskState::Missing
        );
        assert_eq!(
            classify_task_query(true, &encoded, Some(r"c:/apps/neounikey/NEOUNIKEY.EXE")),
            TaskState::MatchesCurrentExe
        );
        assert_eq!(
            classify_task_query(true, &encoded, Some(r"C:\Other\neounikey.exe")),
            TaskState::DifferentExe
        );
        assert_eq!(
            classify_task_query(true, b"<Task />", Some(r"C:\Apps\NeoUnikey\neounikey.exe")),
            TaskState::Unknown
        );
    }

    #[test]
    fn is_elevated_executes_without_panic() {
        let _ = is_elevated();
    }
}
