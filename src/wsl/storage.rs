//! The disk files of the distributions: what they take from Windows, and shrinking them. Linux gives
//! deleted space back to its own disk only, so without that the file just grows.

use std::path::{Path, PathBuf};
use std::thread;

use super::version::{self, WslVersion};
use super::{Distro, Wsl};
use crate::core::format;
use crate::core::progress::Progress;
use crate::platform;

/// The first WSL that can shrink a disk file; 3.0.1 is the first one that is not a preview.
const CAN_SHRINK: WslVersion = [2, 9, 8, 0];

/// From here on it is worth telling the user.
const MUCH: u64 = 5 << 30;

/// What the disk files take, read at one moment.
pub struct Disks {
    /// The largest first.
    pub rows: Vec<Disk>,
    /// The data of Docker Desktop, which is not in the disk of a distribution.
    pub docker: Option<(PathBuf, u64)>,
    /// Whether the installed WSL can shrink them.
    pub can_shrink: bool,
}

/// The disk of one distribution.
#[derive(Clone, Debug, Default)]
pub struct Disk {
    pub distro: Distro,
    /// What its files take inside; only known while it runs.
    pub used: Option<u64>,
    /// Windows drive that holds the disk file, and its free space.
    pub drive: Option<(String, u64)>,
}

impl Disk {
    /// About how much Windows gets back when the disk file is shrunk.
    pub fn reclaimable(&self) -> Option<u64> {
        (!self.distro.sparse).then_some(self.distro.disk_bytes?.saturating_sub(self.used?))
    }

    pub fn has_much_to_reclaim(&self) -> bool {
        self.reclaimable().is_some_and(|bytes| bytes >= MUCH)
    }

    /// WSL 1 has no disk file, and a sparse one gives its space back by itself.
    pub fn can_shrink(&self) -> bool {
        self.distro.version == 2 && !self.distro.sparse
    }
}

/// Why a disk file was not shrunk.
#[derive(Debug, PartialEq)]
pub enum ShrinkError {
    /// WSL has to be updated first.
    TooOld,
    /// Something still uses the disk; shutting down WSL helps.
    InUse,
    Failed(String),
}

impl From<String> for ShrinkError {
    fn from(error: String) -> Self {
        // WSL's error codes are the same in every language.
        let in_use = ["ERROR_SHARING_VIOLATION", "WSL_E_DISTRO_NOT_STOPPED"].iter().any(|code| error.contains(code));
        if in_use { Self::InUse } else { Self::Failed(error) }
    }
}

impl Wsl {
    /// Reads the size of every disk file, and how full the disks of running distributions are.
    /// Stopped ones are not started for it.
    pub fn disks(&self) -> Result<Disks, String> {
        let mut distros = self.list()?;
        // Docker Desktop's own distributions hold only its program.
        distros.retain(|distro| !distro.name.starts_with("docker-desktop"));
        let mut rows: Vec<Disk> = thread::scope(|scope| {
            let measure = |distro: Distro| {
                scope.spawn(move || Disk {
                    used: if distro.running && distro.version == 2 { self.used_space(&distro.name) } else { None },
                    drive: distro.location.as_deref().and_then(platform::drive_space),
                    distro,
                })
            };
            let tasks: Vec<_> = distros.into_iter().map(measure).collect();
            tasks.into_iter().filter_map(|task| task.join().ok()).collect()
        });
        rows.sort_by_key(|row| std::cmp::Reverse(row.distro.disk_bytes));
        Ok(Disks { rows, docker: docker_disk(&platform::local_data()), can_shrink: self.can_shrink() })
    }

    fn used_space(&self, distro: &str) -> Option<u64> {
        let output = self.script(distro, "df -kP / | awk 'NR == 2 { print $3 }'\n", &[]).ok()?;
        Some(output.trim().parse::<u64>().ok()? * 1024)
    }

    /// Whether the installed WSL can shrink a disk file.
    pub fn can_shrink(&self) -> bool {
        let version = self.version_details().ok().and_then(|details| version::installed(&details));
        version.is_some_and(|version| version >= CAN_SHRINK)
    }

    /// Stops a distribution and shrinks its disk file to what its files need. Returns how many bytes
    /// Windows got back. With `shut_down`, all of WSL is stopped for it. The distributions in `keep`
    /// that ran before are started again, also when it fails.
    pub fn shrink(
        &self,
        distro: &str,
        shut_down: bool,
        keep: &[String],
        progress: &Progress,
    ) -> Result<u64, ShrinkError> {
        if !self.can_shrink() {
            return Err(ShrinkError::TooOld);
        }
        self.keeping((!shut_down).then_some(distro), keep, |wsl| {
            let size = || wsl.runner.storage(distro).disk_bytes.unwrap_or(0);
            let before = size();
            progress.set(if shut_down { "Shutting down WSL".into() } else { format!("Stopping {distro}") }, None);
            if shut_down { wsl.shutdown() } else { wsl.stop(distro) }?;
            let text = format!("Shrinking {}. WSL does not tell how far it is.", format::size(Some(before)));
            progress.set(text, None);
            wsl.command(&["--manage", distro, "--compact"])?;
            progress.set("", None);
            Ok(before.saturating_sub(size()))
        })
    }
}

/// Where Docker Desktop keeps images, containers and volumes, unless it was told another place.
/// The second one is from older versions.
pub fn docker_disk(local_data: &Path) -> Option<(PathBuf, u64)> {
    [["disk", "docker_data.vhdx"], ["data", "ext4.vhdx"]].iter().find_map(|parts| {
        let file = local_data.join("Docker").join("wsl").join(parts[0]).join(parts[1]);
        let size = platform::size_on_drive(&file)?;
        Some((file, size))
    })
}
