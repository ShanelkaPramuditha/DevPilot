//! Copies and backups of distributions, and changes to their disks.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{Distro, Wsl};
use crate::core::format;
use crate::core::ini::Ini;
use crate::core::progress::{Progress, part};
use crate::platform;

/// What `Wsl::clone_distro` does: worked out first, so the user can be told where the copy goes.
#[derive(Clone, Debug, PartialEq)]
pub struct ClonePlan {
    pub name: String,
    pub location: PathBuf,
}

impl ClonePlan {
    /// The copy goes next to the original, or to WSL's own folder when that is unknown. Windows deletes the
    /// folder of a Microsoft Store distribution with its app, so a copy does not go there.
    pub fn new(original: &Distro, name: &str) -> Self {
        let parent = original.location.as_deref().map(Path::new).and_then(Path::parent);
        let packages = platform::local_data().join("Packages").to_string_lossy().to_lowercase();
        let parent =
            parent.filter(|parent| !Path::new(&parent.to_string_lossy().to_lowercase()).starts_with(&packages));
        let parent = parent.map_or_else(|| platform::local_data().join("wsl"), Path::to_path_buf);
        Self { name: name.into(), location: parent.join(name) }
    }

    /// Checks the free space: the copy is written twice, first to a temporary file.
    pub fn check_space(&self, original: &Distro) -> Result<(), String> {
        let space = |folder: &Path| platform::drive_space(&folder.to_string_lossy());
        let (temp, target) = (space(&std::env::temp_dir()), space(&self.location));
        match copy_size(original).and_then(|size| shortage(temp, target, size)) {
            Some((drive, needed)) => Err(format!(
                "Not enough free disk space to clone {}: about {} is needed on {drive}",
                original.name,
                format::size(Some(needed))
            )),
            None => Ok(()),
        }
    }
}

/// What a copy of the disk file takes. WSL writes all of it, also the parts that a sparse one leaves out.
pub fn copy_size(original: &Distro) -> Option<u64> {
    Some(std::fs::metadata(original.disk_file.as_ref()?).ok()?.len())
}

type Drive = Option<(String, u64)>;

/// The first drive without enough free space, and what it needs. An unknown drive does not count.
pub fn shortage(temp: Drive, target: Drive, size: u64) -> Option<(String, u64)> {
    if let (Some((a, _)), Some((b, _))) = (&temp, &target)
        && a.eq_ignore_ascii_case(b)
    {
        return temp.filter(|(_, free)| *free < size * 2).map(|(drive, _)| (drive, size * 2));
    }
    [temp, target].into_iter().flatten().find(|(_, free)| *free < size).map(|(drive, _)| (drive, size))
}

fn is_disk_image(file: &Path) -> bool {
    file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("vhdx"))
}

/// Paths come from the user, so `Path` has to be text for wsl.exe.
fn text(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or_else(|| format!("{} contains characters that WSL cannot use.", path.display()))
}

/// Does something with a folder, which is made when it is missing. When that fails, a folder that was
/// made for it goes away again.
fn with_folder(folder: &Path, task: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let is_new = !folder.exists();
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let result = task();
    if result.is_err() && is_new {
        // Only an empty folder can be removed this way; WSL may have left something in it.
        let _ = std::fs::remove_dir(folder);
    }
    result
}

/// Does something that writes a file, and shows how much of it is written. The size of the finished
/// file is only known for a disk image.
fn while_writing<T>(file: &Path, total: Option<u64>, progress: &Progress, task: impl FnOnce() -> T) -> T {
    let (finished, wait) = channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            while wait.recv_timeout(Duration::from_millis(500)) == Err(RecvTimeoutError::Timeout) {
                let written = std::fs::metadata(file).map_or(0, |file| file.len());
                if written == 0 {
                    continue;
                }
                let size = format::size(Some(written));
                match total {
                    Some(total) => {
                        let text = format!("{size} of {} written", format::size(Some(total)));
                        progress.set(text, part(written, total));
                    }
                    None => progress.set(format!("{size} written"), None),
                }
            }
        });
        let result = task();
        drop(finished);
        result
    })
}

impl Wsl {
    /// Exports a distribution and shows how much is written.
    pub fn export_with_progress(&self, original: &Distro, file: &Path, progress: &Progress) -> Result<(), String> {
        let total = if is_disk_image(file) { copy_size(original) } else { None };
        while_writing(file, total, progress, || self.export(&original.name, file))
    }

    pub fn export(&self, distro: &str, file: &Path) -> Result<(), String> {
        let args = ["--export", distro, text(file)?, "--vhd"];
        self.command(if is_disk_image(file) { &args } else { &args[..3] })
    }

    pub fn import(&self, name: &str, location: &Path, file: &Path) -> Result<(), String> {
        let args = ["--import", name, text(location)?, text(file)?, "--vhd"];
        with_folder(location, || self.command(if is_disk_image(file) { &args } else { &args[..4] }))
    }

    /// Copies a distribution: exports it to a temporary file and imports that. The copy logs in as
    /// the same user. WSL 2 distributions are copied as a disk image, which is faster.
    pub fn clone_distro(&self, original: &Distro, plan: &ClonePlan, progress: &Progress) -> Result<(), String> {
        // Imported distributions log in as root unless wsl.conf says otherwise.
        let user = self.login_name(&original.name);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
        let extension = if original.version == 2 { "vhdx" } else { "tar" };
        let file = std::env::temp_dir().join(format!("devpilot-clone-{time:x}.{extension}"));

        let copied = self.export_with_progress(original, &file, progress).and_then(|()| {
            progress.set("The copy is written. WSL is adding it now.", None);
            self.import(&plan.name, &plan.location, &file)
        });
        let _ = std::fs::remove_file(&file);
        copied?;

        if matches!(user.as_str(), "" | "root") || self.login_name(&plan.name) == user {
            return Ok(());
        }
        let mut conf = Ini::parse(&self.read_conf(&plan.name)?);
        conf.set("user", "default", &user);
        self.write_conf(&plan.name, &conf.to_string())?;
        self.stop(&plan.name)
    }

    fn login_name(&self, distro: &str) -> String {
        self.user_script(distro, "id -un").unwrap_or_default().trim().into()
    }

    /// Deletes a distribution and everything in it.
    pub fn unregister(&self, distro: &str) -> Result<(), String> {
        self.command(&["--unregister", distro])
    }

    /// Converts a distribution to WSL 1 or 2.
    pub fn set_version(&self, distro: &str, version: u8) -> Result<(), String> {
        self.command(&["--set-version", distro, &version.to_string()])
    }

    /// Stops every distribution and the virtual machine.
    pub fn shutdown(&self) -> Result<(), String> {
        self.command(&["--shutdown"])
    }

    /// Lets the disk file give freed space back to Windows. Some WSL versions refuse without `force`;
    /// their message then contains "allow-unsafe".
    pub fn set_sparse(&self, distro: &str, sparse: bool, force: bool) -> Result<(), String> {
        self.stop(distro)?;
        let args = ["--manage", distro, "--set-sparse", if sparse { "true" } else { "false" }, "--allow-unsafe"];
        self.command(if force { &args } else { &args[..4] })
    }

    /// Sets the maximum size of the disk, such as "256GB".
    pub fn resize(&self, distro: &str, size: &str) -> Result<(), String> {
        self.stop(distro)?;
        self.command(&["--manage", distro, "--resize", size])
    }

    pub fn move_to(&self, distro: &str, folder: &Path) -> Result<(), String> {
        with_folder(folder, || {
            self.stop(distro)?;
            self.command(&["--manage", distro, "--move", text(folder)?])
        })
    }
}
