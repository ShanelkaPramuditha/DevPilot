//! Harmless stand-ins for systems other than Windows.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Child, Command, Drive, InstallKind, Pick, Storage, TrayEvent};
use crate::wsl::Wsl;

const ONLY_WINDOWS: &str = "This only works on Windows.";

pub fn without_window(_: &mut Command) {}

pub fn kill_tree(child: &mut Child) {
    let _ = child.kill();
}

pub fn storage(_: &str) -> Storage {
    Storage::default()
}

pub fn size_on_drive(file: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(std::fs::metadata(file).ok()?.blocks() * 512)
}

pub fn space_of(_: &Path, metadata: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if metadata.is_symlink() { 0 } else { metadata.blocks() * 512 }
}

pub fn recycle_bin_size() -> Option<u64> {
    None
}

pub fn empty_recycle_bin() -> Result<(), String> {
    Err(ONLY_WINDOWS.into())
}

pub fn distro_folders() -> Vec<(String, PathBuf)> {
    Vec::new()
}

pub fn has_distros() -> bool {
    false
}

pub fn is_sparse(_: &Path) -> bool {
    false
}

pub fn vm_memory() -> Option<u64> {
    None
}

pub fn total_memory() -> Option<u64> {
    None
}

pub fn pick(_: Pick, _: &str) -> Option<PathBuf> {
    None
}

pub fn open_folder(_: &str) -> Result<Child, String> {
    Err(ONLY_WINDOWS.into())
}

pub fn drive_space(_: &str) -> Option<(String, u64)> {
    None
}

pub fn drives() -> Vec<Drive> {
    Vec::new()
}

pub fn catalog_url() -> Option<String> {
    None
}

pub fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

pub fn open_console(program: &Path, args: &[impl AsRef<OsStr>]) -> Result<Child, String> {
    Command::new(program).args(args).spawn().map_err(|error| error.to_string())
}

pub fn open_command_line(_: &str) -> Result<Child, String> {
    Err(ONLY_WINDOWS.into())
}

pub fn run_elevated(_: &Path, _: &str, _: bool) -> Result<u32, String> {
    Err(ONLY_WINDOWS.into())
}

pub fn start_setup(_: &Path, _: &str) -> Result<(), String> {
    Err(ONLY_WINDOWS.into())
}

pub fn show_file(_: &Path) -> Result<(), String> {
    Err(ONLY_WINDOWS.into())
}

pub fn recycle(_: &Path) -> Result<(), String> {
    Err(ONLY_WINDOWS.into())
}

pub fn utc_offset() -> i64 {
    0
}

pub fn keep_awake(_: bool) {}

thread_local! {
    /// Each test runs on its own thread, so they do not change it for each other.
    static STARTS_WITH_WINDOWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn starts_with_windows() -> bool {
    STARTS_WITH_WINDOWS.get()
}

pub fn set_starts_with_windows(on: bool) -> Result<(), String> {
    STARTS_WITH_WINDOWS.set(on);
    Ok(())
}

pub fn remove_old_startup_entry() {}

pub fn install_kind() -> InstallKind {
    InstallKind::Portable
}

pub fn open_files(_: &str) -> Result<Child, String> {
    Err(ONLY_WINDOWS.into())
}

pub fn open(_: &str) -> Result<(), String> {
    Err(ONLY_WINDOWS.into())
}

pub fn show_error(message: &str) {
    eprintln!("{message}");
}

pub fn open_running_instance() -> bool {
    false
}

/// There is no icon.
#[derive(Clone)]
pub struct Tray;

impl Tray {
    pub fn start(_: Arc<Wsl>, _: impl Fn(TrayEvent) + Send + Sync + 'static) -> Option<Self> {
        None
    }

    pub fn show(&self, _: bool) {}

    pub fn notify(&self, _: &str, _: &str) {}

    pub fn remove(&self) {}
}
