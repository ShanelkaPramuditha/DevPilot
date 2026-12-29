//! The parts that call Windows.

use std::ffi::OsStr;
use std::fs::Metadata;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows_sys::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SPARSE_FILE, GetCompressedFileSizeW, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetLogicalDrives, INVALID_FILE_SIZE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, GetExitCodeProcess, INFINITE, WaitForSingleObject,
};
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION;
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};
use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    SHEmptyRecycleBinW, SHFILEOPSTRUCTW, SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW, ShellExecuteExW,
    ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_HIDE, SW_SHOWNORMAL};

use super::{Child, Command, Drive, InstallKind, NOT_ALLOWED, Pick, STARTED_BY_WINDOWS, Storage, windows_folder};

/// What GetTimeZoneInformation returns.
const TIME_ZONE_ID_STANDARD: u32 = 1;
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

pub fn without_window(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Ends a program and the programs it started.
pub fn kill_tree(child: &mut Child) {
    let mut command = Command::new(windows_folder().join(r"System32\taskkill.exe"));
    command.args(["/T", "/F", "/PID", &child.id().to_string()]);
    without_window(&mut command);
    let _ = command.output();
    let _ = child.kill();
}

/// Looks a distribution up in the list WSL keeps in the registry.
pub fn storage(name: &str) -> Storage {
    let find = || {
        let lxss = CURRENT_USER.open(LXSS).ok()?;
        let id = lxss.keys().ok()?.find(|id| {
            let key = lxss.open(id).and_then(|key| key.get_string("DistributionName"));
            key.is_ok_and(|found| found.eq_ignore_ascii_case(name))
        })?;
        let key = lxss.open(id).ok()?;
        let folder = key.get_string("BasePath").ok()?;
        let folder = folder.strip_prefix(r"\\?\").unwrap_or(&folder);
        let file = key.get_string("VhdFileName").unwrap_or("ext4.vhdx".into());
        let file = Path::new(folder).join(file);
        let (disk_bytes, sparse) = (size_on_drive(&file), is_sparse(&file));
        let disk_file = disk_bytes.is_some().then_some(file);
        Some(Storage { location: Some(folder.into()), disk_bytes, disk_file, sparse })
    };
    find().unwrap_or_default()
}

/// The folder of every distribution in that list, also when wsl.exe does not answer.
pub fn distro_folders() -> Vec<(String, PathBuf)> {
    let Ok(lxss) = CURRENT_USER.open(LXSS) else {
        return Vec::new();
    };
    let folder = |id: String| {
        let key = lxss.open(id).ok()?;
        let folder = key.get_string("BasePath").ok()?;
        Some((key.get_string("DistributionName").ok()?, folder.strip_prefix(r"\\?\").unwrap_or(&folder).into()))
    };
    lxss.keys().map(|ids| ids.filter_map(folder).collect()).unwrap_or_default()
}

/// Whether the list WSL keeps in the registry has any distribution.
pub fn has_distros() -> bool {
    let Ok(lxss) = CURRENT_USER.open(LXSS) else {
        return false;
    };
    let is_distro = |id: String| lxss.open(id).is_ok_and(|key| key.get_string("DistributionName").is_ok());
    lxss.keys().is_ok_and(|mut ids| ids.any(is_distro))
}

/// What a file takes on its drive: less than its length when it is sparse, compressed or only online.
/// `None` when there is no such file.
pub fn size_on_drive(file: &Path) -> Option<u64> {
    let length = std::fs::metadata(file).ok()?.len();
    let path = wide(file);
    let mut high = 0;
    // SAFETY: the path ends with a zero and `high` outlives the call.
    let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &mut high) };
    // This value is also the lower half of some real sizes, but then the length is close to it.
    Some(if low == INVALID_FILE_SIZE { length } else { u64::from(high) << 32 | u64::from(low) })
}

/// The same for a file whose details are known, which is quicker for many files.
pub fn space_of(file: &Path, metadata: &Metadata) -> u64 {
    // These take another space than their length says. Files that OneDrive keeps online are among them.
    const SPECIAL: u32 = FILE_ATTRIBUTE_SPARSE_FILE
        | FILE_ATTRIBUTE_COMPRESSED
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    if metadata.is_symlink() {
        0
    } else if metadata.file_attributes() & SPECIAL != 0 {
        size_on_drive(file).unwrap_or(0)
    } else {
        // Files are stored in blocks of this size on nearly every drive.
        metadata.len().next_multiple_of(4096)
    }
}

/// What the Recycle Bins of all drives hold.
pub fn recycle_bin_size() -> Option<u64> {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: without a path it looks at all drives; `info` has its size filled in and outlives the call.
    let result = unsafe { SHQueryRecycleBinW(null(), &mut info) };
    (result == 0).then_some(info.i64Size as u64)
}

/// Empties the Recycle Bins of all drives. DevPilot asked already.
pub fn empty_recycle_bin() -> Result<(), String> {
    let quietly = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: neither a window nor a path is given.
    let result = unsafe { SHEmptyRecycleBinW(null_mut(), null(), quietly) };
    if result == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(result).to_string()) }
}

/// Whether a disk file gives freed space back to Windows.
pub fn is_sparse(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|file| file.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE != 0)
}

/// The memory that the virtual machine of WSL takes from Windows, as Task Manager shows it for
/// "vmmemWSL". Its process cannot be opened, so this reads the list of all processes.
pub fn vm_memory() -> Option<u64> {
    const TOO_SMALL: i32 = STATUS_INFO_LENGTH_MISMATCH;
    // Counted in u64, because the entries need its alignment.
    let mut buffer = vec![0u64; 64 * 1024];
    loop {
        let (mut needed, size) = (0, (buffer.len() * 8) as u32);
        // SAFETY: the buffer is writable for `size` bytes and `needed` outlives the call.
        let status = unsafe {
            NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), size, &mut needed)
        };
        match status {
            0 => break,
            // More processes can start until the next try, so there is some room to spare.
            TOO_SMALL if needed < 64 << 20 => buffer.resize((needed.max(size) as usize + 64 * 1024) / 8, 0),
            _ => return None,
        }
    }

    let (mut total, mut wsl_only) = (None, None);
    let mut offset = 0;
    loop {
        // SAFETY: Windows filled the buffer with entries, each with the distance to the next; the
        // names point into the same buffer and their length is in bytes.
        let (entry, name) = unsafe {
            let entry = &*buffer.as_ptr().byte_add(offset).cast::<SYSTEM_PROCESS_INFORMATION>();
            let name = &entry.ImageName;
            let name: &[u16] = match name.Buffer.is_null() {
                true => &[],
                false => std::slice::from_raw_parts(name.Buffer, name.Length as usize / 2),
            };
            (entry, String::from_utf16_lossy(name))
        };
        let sum = match name.as_str() {
            "vmmemWSL" => Some(&mut wsl_only),
            // The name on Windows 10, which other virtual machines also use.
            "vmmem" => Some(&mut total),
            _ => None,
        };
        if let Some(sum) = sum {
            *sum = Some(sum.unwrap_or(0) + entry.WorkingSetSize as u64);
        }
        if entry.NextEntryOffset == 0 {
            return wsl_only.or(total);
        }
        offset += entry.NextEntryOffset as usize;
    }
}

/// The memory of the PC in bytes.
pub fn total_memory() -> Option<u64> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` has its size filled in and outlives the call.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullTotalPhys)
}

/// Lets the user choose a file or folder. It waits for them, so call it from a worker thread.
pub fn pick(pick: Pick, title: &str) -> Option<PathBuf> {
    let dialog = rfd::FileDialog::new().set_title(title);
    match pick {
        Pick::Folder => dialog.pick_folder(),
        Pick::Open((name, extensions)) => {
            dialog.add_filter(name, extensions).add_filter("All files", &["*"]).pick_file()
        }
        Pick::Save(file, (name, extensions)) => dialog.set_file_name(file).add_filter(name, extensions).save_file(),
    }
}

/// The drive that holds a folder, such as "C:", and its free space.
pub fn drive_space(folder: &str) -> Option<(String, u64)> {
    let Component::Prefix(prefix) = Path::new(folder).components().next()? else {
        return None;
    };
    let drive = prefix.as_os_str().to_str().filter(|drive| drive.ends_with(':'))?;
    let mut free = 0;
    let root = wide(format!("{drive}\\"));
    // SAFETY: the path ends with a zero and `free` outlives the call; the other results are optional.
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then(|| (drive.to_string(), free))
}

/// The drives of this PC, without those on the network.
pub fn drives() -> Vec<Drive> {
    // SAFETY: neither call takes a pointer that is used. Without the first one, Windows may ask for a
    // disk when a card reader is empty. It only counts for this thread, which ends afterwards.
    let letters = unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut());
        GetLogicalDrives()
    };
    let drive = |index: u8| {
        let root = format!("{}:\\", char::from(b'A' + index));
        let path = wide(&root);
        let (mut free, mut total) = (0, 0);
        // SAFETY: the path ends with a zero, and the numbers outlive the call; the last one is optional.
        let is_ready = unsafe {
            matches!(GetDriveTypeW(path.as_ptr()), DRIVE_FIXED | DRIVE_REMOVABLE)
                && GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, null_mut()) != 0
        };
        is_ready.then_some(Drive { root, total, free })
    };
    (0..26).filter(|index| letters & (1 << index) != 0).filter_map(drive).collect()
}

/// Administrators can point WSL at another catalog.
pub fn catalog_url() -> Option<String> {
    LOCAL_MACHINE.open(LXSS).ok()?.get_string("DistributionListUrl").ok().filter(|url| url.starts_with("http"))
}

/// Whether Windows itself is ARM64, also when DevPilot runs as x64 under emulation.
pub fn is_arm64() -> bool {
    LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .and_then(|key| key.get_string("PROCESSOR_ARCHITECTURE"))
        .is_ok_and(|architecture| architecture.eq_ignore_ascii_case("ARM64"))
}

/// Runs a console program in a new window.
pub fn open_console(program: &Path, args: &[impl AsRef<OsStr>]) -> Result<Child, String> {
    Command::new(program).args(args).creation_flags(CREATE_NEW_CONSOLE).spawn().map_err(|error| error.to_string())
}

/// Runs cmd.exe in a new window. It has its own quoting, so the arguments are passed on as written.
pub fn open_command_line(args: &str) -> Result<Child, String> {
    let mut command = Command::new(windows_folder().join(r"System32\cmd.exe"));
    command.raw_arg(args).creation_flags(CREATE_NEW_CONSOLE).spawn().map_err(|error| error.to_string())
}

/// Runs a program as administrator, after Windows asked the user, and waits for its exit code.
pub fn run_elevated(program: &Path, args: &str, visible: bool) -> Result<u32, String> {
    let process = shell_execute("runas", program, args, visible)?;
    let mut code = 0;
    // SAFETY: the process handle is open until CloseHandle.
    unsafe {
        WaitForSingleObject(process, INFINITE);
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
    }
    Ok(code)
}

/// Starts the setup of an update, which asks for administrator rights itself when it needs them.
pub fn start_setup(setup: &Path, args: &str) -> Result<(), String> {
    let process = shell_execute("open", setup, args, true)?;
    // SAFETY: the handle was just opened and is not used again.
    unsafe { CloseHandle(process) };
    Ok(())
}

fn shell_execute(verb: &str, program: &Path, args: &str, visible: bool) -> Result<HANDLE, String> {
    let (verb, program, args) = (wide(verb), wide(program), wide(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: program.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: if visible { SW_SHOWNORMAL } else { SW_HIDE },
        ..Default::default()
    };
    // SAFETY: the texts end with a zero and outlive the call, and `info` has its size filled in.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = std::io::Error::last_os_error();
        let refused = error.raw_os_error() == Some(ERROR_CANCELLED as i32);
        return Err(if refused { NOT_ALLOWED.into() } else { error.to_string() });
    }
    if info.hProcess.is_null() { Err("The program did not start.".into()) } else { Ok(info.hProcess) }
}

/// Selects a file in Explorer.
pub fn show_file(file: &Path) -> Result<(), String> {
    let mut command = Command::new(windows_folder().join("explorer.exe"));
    command.raw_arg(format!("/select,\"{}\"", file.display()));
    command.spawn().map(drop).map_err(|error| error.to_string())
}

/// Moves a file or folder to the Recycle Bin. Windows asks when it is too large for that.
pub fn recycle(file: &Path) -> Result<(), String> {
    // A list of paths: each ends with a zero, and so does the list.
    let mut paths = wide(file);
    paths.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: paths.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as u16,
        ..Default::default()
    };
    // SAFETY: `paths` ends with two zeros and outlives the call.
    match unsafe { SHFileOperationW(&mut operation) } {
        0 if operation.fAnyOperationsAborted == 0 => Ok(()),
        code => Err(format!("{} could not be moved to the Recycle Bin (error {code}).", file.display())),
    }
}

/// How far the local time is ahead of UTC, in seconds.
pub fn utc_offset() -> i64 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: `zone` outlives the call.
    let season = match unsafe { GetTimeZoneInformation(&mut zone) } {
        TIME_ZONE_ID_DAYLIGHT => zone.DaylightBias,
        TIME_ZONE_ID_STANDARD => zone.StandardBias,
        _ => 0,
    };
    -60 * i64::from(zone.Bias + season)
}

/// Stops Windows from sleeping on its idle timer. The request belongs to the calling thread, so
/// always call this from the same one. The screen can still turn off.
pub fn keep_awake(on: bool) {
    let state = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    // SAFETY: the call takes only a value.
    unsafe { SetThreadExecutionState(state) };
}

/// The per-user list of programs Windows starts; Task Manager shows it too.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "DevPilot";

/// Whether Windows starts this copy of DevPilot. An entry for another folder does not count.
pub fn starts_with_windows() -> bool {
    let command = CURRENT_USER.open(RUN).and_then(|key| key.get_string(RUN_NAME)).unwrap_or_default();
    let program = std::env::current_exe().unwrap_or_default();
    let program = program.to_string_lossy().to_lowercase();
    !program.is_empty() && command.to_lowercase().contains(&program)
}

pub fn set_starts_with_windows(on: bool) -> Result<(), String> {
    let key = CURRENT_USER.create(RUN).map_err(|error| error.message())?;
    if !on {
        // Nothing to remove is fine too.
        let _ = key.remove_value(RUN_NAME);
        return Ok(());
    }
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let command = format!("\"{}\" {STARTED_BY_WINDOWS}", program.display());
    key.set_string(RUN_NAME, command).map_err(|error| error.message())
}

/// The first test builds had an entry with a name of their own, which no option shows or removes.
pub fn remove_old_startup_entry() {
    if let Ok(key) = CURRENT_USER.options().read().write().open(RUN) {
        let _ = key.remove_value("DevPilot (Rust)");
    }
}

/// Whether the setup installed this copy, and for whom.
pub fn install_kind() -> InstallKind {
    // Inno Setup's entry for the AppId in installer/DevPilot.iss.
    const UNINSTALL: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{47391CDA-BB77-4575-9FB8-506AA03AACCE}_is1";
    let program = std::env::current_exe().unwrap_or_default();
    let is_here = |root: &windows_registry::Key| {
        let folder = root.open(UNINSTALL).and_then(|key| key.get_string("InstallLocation")).unwrap_or_default();
        let running = program.parent().map(|parent| parent.to_string_lossy().into_owned()).unwrap_or_default();
        !running.is_empty() && folder.trim_end_matches('\\').eq_ignore_ascii_case(running.trim_end_matches('\\'))
    };
    if is_here(CURRENT_USER) {
        InstallKind::CurrentUser
    } else if is_here(LOCAL_MACHINE) {
        InstallKind::AllUsers
    } else {
        InstallKind::Portable
    }
}

/// Shows a distribution's files. Explorer is its own program, so the window does not wait
/// while the distribution starts.
pub fn open_files(distro: &str) -> Result<Child, String> {
    open_folder(&format!(r"\\wsl.localhost\{distro}"))
}

pub fn open_folder(folder: &str) -> Result<Child, String> {
    Command::new(windows_folder().join("explorer.exe")).arg(folder).spawn().map_err(|error| error.to_string())
}

/// Opens a web address in the browser.
pub fn open(target: &str) -> Result<(), String> {
    let target = wide(target);
    let null = std::ptr::null_mut();
    // SAFETY: the target ends with a zero and outlives the call; the null values are optional.
    let result = unsafe { ShellExecuteW(null, null.cast(), target.as_ptr(), null.cast(), null.cast(), SW_SHOWNORMAL) };
    if result as isize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}

/// Shows an error when there is no window to show it in.
pub fn show_error(message: &str) {
    let (text, title) = (wide(message), wide("DevPilot"));
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

/// Text for Windows: UTF-16 with a zero at the end.
pub(super) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
