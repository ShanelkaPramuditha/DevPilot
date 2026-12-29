//! What DevPilot needs from the operating system. Everything Windows-only is here; other systems
//! get harmless stand-ins, so the tests and the interface also run on a developer's Linux PC.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::wsl::{names, program};

mod powershell;
pub use powershell::{run_powershell, run_powershell_elevated};

#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use tray::{Tray, open_running_instance};
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod stand_ins;
#[cfg(not(windows))]
pub use stand_ins::*;

/// Where a distribution is stored.
#[derive(Default)]
pub struct Storage {
    pub location: Option<String>,
    /// What the virtual disk takes on the drive.
    pub disk_bytes: Option<u64>,
    /// The virtual disk; none for WSL 1.
    pub disk_file: Option<PathBuf>,
    /// Whether the virtual disk gives freed space back to Windows.
    pub sparse: bool,
}

/// A drive with a letter, and its size and free space.
pub struct Drive {
    /// Such as "C:\\".
    pub root: String,
    pub total: u64,
    pub free: u64,
}

/// Folders of Windows and of installed programs.
pub fn system_folders() -> Vec<PathBuf> {
    let variables = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"];
    variables.iter().filter_map(std::env::var_os).map(PathBuf::from).filter(|folder| folder.is_absolute()).collect()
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

pub const ANY_FILE: FileType = ("All files", &["*"]);

/// %LocalAppData%
pub fn local_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// The name of this PC.
pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or(std::env::var("HOSTNAME")).unwrap_or("localhost".into())
}

/// The name of the user who is signed in.
pub fn user_name() -> String {
    std::env::var("USERNAME").or(std::env::var("USER")).unwrap_or("user".into())
}

/// What the user chose in the notification area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayEvent {
    Open,
    Exit,
    /// A distribution was started or stopped.
    Changed,
}

/// How DevPilot was installed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstallKind {
    CurrentUser,
    /// Updating asks for administrator rights.
    AllUsers,
    /// The portable zip or a local build, which the setup cannot update in place.
    Portable,
}

/// The argument that marks a start by Windows.
pub const STARTED_BY_WINDOWS: &str = "--minimized";

/// What `run_elevated` reports when the user says no.
pub const NOT_ALLOWED: &str = "Cancelled: this needs administrator rights.";

/// Finds a program in the folders of PATH.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|folder| folder.is_absolute()).map(|dir| dir.join(name)).find(|f| f.is_file())
}

/// Opens a text file in VS Code, or in Notepad without it.
pub fn edit_file(file: &Path) -> Result<(), String> {
    let mut command = Command::new(vs_code().map_or(windows_folder().join("notepad.exe"), Path::to_path_buf));
    without_window(command.arg(file));
    command.spawn().map(drop).map_err(|error| error.to_string())
}

/// Opens a Linux folder of a distribution in VS Code.
pub fn open_vs_code(distro: &str, linux_path: &str) -> Result<(), String> {
    let mut command = Command::new(vs_code().ok_or("VS Code was not found.")?);
    command.args(["--remote", &format!("wsl+{distro}"), linux_path]);
    without_window(&mut command);
    command.spawn().map(drop).map_err(|error| error.to_string())
}

/// Opens a terminal window in a Linux folder.
pub fn open_terminal(distro: &str, folder: &str) -> Result<Child, String> {
    // Only quoted when needed: wsl.exe exits at once when the name is in quotes.
    open_console(&program(), &["--distribution", distro, "--cd", folder])
}

/// Installs a distribution in a visible window, which stays open when that fails.
pub fn install(distro: &str) -> Result<Child, String> {
    // cmd.exe would run what follows an "&" in a name.
    names::validate(distro)?;
    open_command_line(&format!("/c {} --install -d {distro} || pause", program().display()))
}

/// Updates WSL in a visible window.
pub fn update_wsl() -> Result<Child, String> {
    open_command_line(&format!("/c {} --update & pause", program().display()))
}

/// Installs WSL without a distribution and waits for it. Windows asks for administrator rights.
pub fn install_wsl() -> Result<(), String> {
    if program().exists() {
        return check_install(run_elevated(&program(), "--install --no-distribution", true)?);
    }
    // Older versions of Windows 10 have no wsl.exe; there, these two features are WSL.
    let features = "/featurename:Microsoft-Windows-Subsystem-Linux /featurename:VirtualMachinePlatform";
    let args = format!("/online /enable-feature {features} /all /norestart");
    check_install(run_elevated(&windows_folder().join(r"System32\dism.exe"), &args, true)?)
}

/// Reads the exit code of a Windows installer: 3010 and 1641 mean that it worked, but needs a restart.
pub fn check_install(code: u32) -> Result<(), String> {
    match code {
        0 | 1641 | 3010 => Ok(()),
        // Windows writes its own error codes as hexadecimal numbers.
        code if code > 0xFFFF => Err(format!("WSL was not installed (error 0x{code:08X}).")),
        code => Err(format!("WSL was not installed (error {code}).")),
    }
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
