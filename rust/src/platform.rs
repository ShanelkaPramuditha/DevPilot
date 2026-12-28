//! What DevPilot needs from the operating system. Everything Windows-only is here; other systems
//! get harmless stand-ins, so the tests and the interface also run on a developer's Linux PC.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

/// Where a distribution is stored.
#[derive(Default)]
pub struct Storage {
    pub location: Option<String>,
    pub disk_bytes: Option<u64>,
    /// The virtual disk; none for WSL 1.
    pub disk_file: Option<PathBuf>,
}

/// A window of the operating system in which the user chooses a file or folder.
pub enum Pick {
    Folder,
    Open(FileType),
    /// The suggested name.
    Save(String, FileType),
}

/// The name of a kind of file, and its extensions.
pub type FileType = (&'static str, &'static [&'static str]);

/// %LocalAppData%
pub fn local_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Finds a program in the folders of PATH.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|folder| folder.is_absolute()).map(|dir| dir.join(name)).find(|f| f.is_file())
}

/// Opens a Linux folder of a distribution in VS Code.
pub fn open_vs_code(distro: &str, linux_path: &str) -> Result<(), String> {
    let mut command = Command::new(vs_code().ok_or("VS Code was not found.")?);
    command.args(["--remote", &format!("wsl+{distro}"), linux_path]);
    without_window(&mut command);
    command.spawn().map(drop).map_err(|error| error.to_string())
}

/// VS Code's command-line launcher, when it is installed.
pub fn vs_code() -> Option<&'static Path> {
    static LAUNCHER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    LAUNCHER.get_or_init(|| find_program(if cfg!(windows) { "code.cmd" } else { "code" })).as_deref()
}

/// Programs that belong to Windows are started by their full path: with only a name, a file of
/// that name next to DevPilot.exe would run instead.
pub fn windows_folder() -> PathBuf {
    std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()).into()
}

/// Downloads a text file.
pub fn download(url: &str) -> Result<String, String> {
    let tls = ureq::tls::TlsConfig::builder();
    #[cfg(windows)]
    let tls = tls.provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier);
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("DevPilot")
        .tls_config(tls.build())
        .build()
        .new_agent();
    let mut response = agent.get(url).call().map_err(|error| error.to_string())?;
    response.body_mut().read_to_string().map_err(|error| error.to_string())
}

#[cfg(windows)]
pub use windows::*;

#[cfg(windows)]
mod windows {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Component, Path, PathBuf};

    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_SPARSE_FILE, GetDiskFreeSpaceExW};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL};

    use super::{Child, Command, Pick, Storage, windows_folder};
    use crate::wsl::{names, program};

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
            let disk = std::fs::metadata(&file).ok();
            let disk_file = disk.is_some().then_some(file);
            Some(Storage { location: Some(folder.into()), disk_bytes: disk.map(|disk| disk.len()), disk_file })
        };
        find().unwrap_or_default()
    }

    /// Whether a disk file gives freed space back to Windows.
    pub fn is_sparse(file: &Path) -> bool {
        std::fs::metadata(file).is_ok_and(|file| file.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE != 0)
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
        let root = wide(&format!("{drive}\\"));
        // SAFETY: the path ends with a zero and `free` outlives the call; the other results are optional.
        let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then(|| (drive.to_string(), free))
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

    /// Opens a terminal window in a Linux folder.
    pub fn open_terminal(distro: &str, folder: &str) -> Result<Child, String> {
        // Only quoted when needed: wsl.exe exits at once when the name is in quotes.
        let mut command = Command::new(program());
        command.args(["--distribution", distro, "--cd", folder]).creation_flags(CREATE_NEW_CONSOLE);
        command.spawn().map_err(|error| error.to_string())
    }

    /// Installs a distribution in a visible window, which stays open when that fails.
    pub fn install(distro: &str) -> Result<Child, String> {
        // cmd.exe would run what follows an "&" in a name.
        names::validate(distro)?;
        let mut command = Command::new(windows_folder().join(r"System32\cmd.exe"));
        command.raw_arg(format!("/c {} --install -d {distro} || pause", program().display()));
        command.creation_flags(CREATE_NEW_CONSOLE).spawn().map_err(|error| error.to_string())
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
        let result =
            unsafe { ShellExecuteW(null, null.cast(), target.as_ptr(), null.cast(), null.cast(), SW_SHOWNORMAL) };
        if result as isize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
    }

    /// Shows an error when there is no window to show it in.
    pub fn show_error(message: &str) {
        let (text, title) = (wide(message), wide("DevPilot"));
        // SAFETY: both texts end with a zero and outlive the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text).encode_wide().chain([0]).collect()
    }
}

#[cfg(not(windows))]
pub use stand_ins::*;

#[cfg(not(windows))]
mod stand_ins {
    use std::path::{Path, PathBuf};

    use super::{Child, Command, Pick, Storage};
    use crate::wsl::program;

    pub fn without_window(_: &mut Command) {}

    pub fn kill_tree(child: &mut Child) {
        let _ = child.kill();
    }

    pub fn storage(_: &str) -> Storage {
        Storage::default()
    }

    pub fn is_sparse(_: &Path) -> bool {
        false
    }

    pub fn total_memory() -> Option<u64> {
        None
    }

    pub fn pick(_: Pick, _: &str) -> Option<PathBuf> {
        None
    }

    pub fn open_folder(_: &str) -> Result<Child, String> {
        Err("This only works on Windows.".into())
    }

    pub fn drive_space(_: &str) -> Option<(String, u64)> {
        None
    }

    pub fn catalog_url() -> Option<String> {
        None
    }

    pub fn is_arm64() -> bool {
        cfg!(target_arch = "aarch64")
    }

    pub fn open_terminal(distro: &str, folder: &str) -> Result<Child, String> {
        let mut command = Command::new(program());
        command.args(["--distribution", distro, "--cd", folder]).spawn().map_err(|error| error.to_string())
    }

    pub fn install(distro: &str) -> Result<Child, String> {
        Command::new(program()).args(["--install", "-d", distro]).spawn().map_err(|error| error.to_string())
    }

    pub fn open_files(_: &str) -> Result<Child, String> {
        Err("This only works on Windows.".into())
    }

    pub fn open(_: &str) -> Result<(), String> {
        Err("This only works on Windows.".into())
    }

    pub fn show_error(message: &str) {
        eprintln!("{message}");
    }
}
