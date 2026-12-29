<img src="assets/logo.png" alt="DevPilot logo" width="96" align="right">

# DevPilot

DevPilot is a small, fast Windows desktop app (written in Rust) for developers who work with WSL:

- **WSL:** install WSL and Linux distributions; start, stop, restart, clone, export/import and configure them
  (wsl.conf, .wslconfig resource limits, disk size); mount Windows folders; live CPU, memory, disk and port usage;
  shrink disk files that only grow, and clean up caches in Linux and Windows.
- **Dev tools:** install and update Git, Docker, Node.js, Python, .NET, Go, Rust, Java and more, on Windows
  (winget) or inside a distribution (apt, dnf, pacman, zypper).
- **Docker:** see containers with their live figures and logs, and what images, volumes and the build cache take;
  remove what nothing uses.
- **SSH:** manage hosts in your SSH config, connect and test connections; generate and manage SSH keys and ssh-agent.
- **Remote access:** reach a distribution from other computers over SSH: on the same network (Windows port
  forward and firewall rules) or from anywhere with Tailscale, without opening ports on your router;
  optionally keeps the PC awake while someone is connected.
- **Everyday use:** command palette (Ctrl+K), notification-area icon with quick distribution actions,
  start with Windows (hidden, minimized or open), minimize or close to the notification area, light and dark theme,
  notifications for finished work, in-app updates; all on the Settings page (Ctrl+,).

## Install

You need Windows 10 version 2004 (build 19041) or later, or Windows 11. If WSL is missing, DevPilot can install it.

Download DevPilot from the [latest release](https://github.com/ShanelkaPramuditha/DevPilot/releases/latest):

| Your PC | Installer (recommended) | Portable, no install |
|---|---|---|
| Intel or AMD (most PCs) | `DevPilot-<version>-win-x64-setup.exe` | `DevPilot-<version>-win-x64-portable.zip` |
| ARM | `DevPilot-<version>-win-arm64-setup.exe` | `DevPilot-<version>-win-arm64-portable.zip` |

- The installer needs no admin rights. If Windows SmartScreen warns about an unrecognised app, choose **More info → Run anyway**.
- DevPilot is one small program that needs nothing else, no .NET or web view.
- An installed copy updates itself. A portable copy tells you about a new version, and you download it yourself.

## Using DevPilot

| Page | What you do there |
|---|---|
| **Installed** | Right-click a distribution for every action; double-click it to open a terminal; choose which distributions run after signing in to Windows |
| **Available** | Install a distribution from the WSL catalog |
| **Usage** | See live CPU, memory, disk, processes and ports; free cached memory |
| **Storage** | See what the disk file of each distribution takes, and shrink it to give free space back to Windows; clean up caches and old files in Windows or a distribution, with a list of what is deleted and a warning where it matters; explore what fills a drive, a folder or a distribution |
| **Remote Access** | Follow three steps: an SSH server, access from your network, Tailscale |
| **Dev Tools** | Choose Windows or a distribution at the top, then install, update or remove tools |
| **SSH**, **SSH Keys** | Manage the hosts in your SSH config, your key pairs and ssh-agent |
| **Docker** | See what Docker takes on the disk of a distribution and how much of it can be freed. A tab each lists its containers by project, with their live CPU, memory and ports, and its images, volumes and networks. Read logs, filter the lists, click a row to see its details and which containers use it, and remove stopped containers and unused images, volumes, networks and build cache, one or several at a time |
| **Settings** | Choose how DevPilot starts, minimizes, closes, looks and updates |

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+K or Ctrl+Shift+P | Command palette: find any page, action, distribution or SSH host |
| Ctrl+, | Settings |
| F5 | Refresh |
| Ctrl+1 to Ctrl+9 | The pages, in the order of the sidebar |
| Ctrl+F | Search available distributions |
| Enter | Open a terminal in the selected distribution (Installed page) |

### Files and settings DevPilot changes

Apart from its own preferences, DevPilot changes your PC and distributions only when you use the matching feature. These are the main changes. Where the table says Yes, the previous version of the file is kept next to it with `.devpilot.bak` added.

| Where | What | Backup |
|---|---|---|
| `%LocalAppData%\DevPilot\rust-settings.json` | DevPilot's own preferences; those of version 1 (`settings.json`) are taken over the first time | No |
| `%UserProfile%\.ssh\config`, or the file you chose | SSH hosts | Yes |
| `%UserProfile%\.ssh` | SSH keys you create; keys you delete go to the Recycle Bin | No |
| Windows `ssh-agent` service | Set to start automatically, if you turn it on from the SSH Keys page | No |
| `%UserProfile%\.wslconfig` | Settings shared by all distributions | Yes |
| `/etc/wsl.conf` in a distribution | Settings of that distribution | Yes |
| `/etc/fstab` in a distribution | Automatic folder mounts | Yes |
| `/etc/ssh/sshd_config.d/10-devpilot.conf` in a distribution | SSH server port (2022) for remote access | No |
| `/etc/ssh/sshd_config` in a distribution | An `Include` line for the folder above, if it is missing | No |
| `~/.ssh/authorized_keys` in a distribution | Keys you allow to log in | No |
| Packages and services in a distribution | Dev tools, the SSH server and Tailscale, when you install them | No |
| Windows Firewall and port forwards | Rules named "DevPilot remote access", and port 2222 forwarded to 2022 (not in mirrored networking mode) | No |
| Windows network settings | Network set to private, if you click **Make Private** on the Remote Access page | No |
| Windows startup apps | Entry that starts DevPilot when you sign in | No |

Uninstalling DevPilot removes the startup entry of the user who uninstalls it, and leaves the rest in place. Before you
uninstall, click **Remove** in step 2 of the Remote Access page if you allowed access from your network.
**Remove** does not undo **Make Private**: to do that, set the network back to public in Windows Settings.

If you turned on ssh-agent and no longer want it, run this in PowerShell as administrator:

```powershell
Stop-Service ssh-agent; Set-Service ssh-agent -StartupType Disabled
```

## Build, run and test

You need [Rust](https://rustup.rs) 1.92 or later, and on Windows the C++ build tools that its installer offers.

```powershell
cargo run
cargo test
cargo build --release     # target\release\devpilot.exe
```

The tests need neither Windows nor WSL. On Linux, `cargo run` also opens the interface; it uses a program called `wsl`
from `PATH`, which can be a script that prints example output.

Local builds do not check for DevPilot updates, because they do not know where releases are published. The Release
workflow sets `DEVPILOT_REPOSITORY` (such as `owner/name`) and `DEVPILOT_VERSION` when it builds.

In VS Code the same commands are available as tasks (**Terminal → Run Task**: `run`, `build`, `test`).

## Code quality checks

CI runs these for every pull request. Run them before you push:

```powershell
cargo fmt --check                                      # cargo fmt corrects it
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Repository layout

```
Cargo.toml                   The package and its dependencies
build.rs                     Gives DevPilot.exe its icon and version details
.cargo/config.toml           Makes the Visual C++ runtime part of the program
assets/                      The icon, the logo and the icon font
src/
  main.rs                    Opens the window
  core/                      Formatting, fuzzy search, versions and INI files
  wsl/                       Everything that talks to wsl.exe: distributions, settings, mounts, usage, storage, findings, the catalog
  cleanup/                   Caches and old files that can be deleted, in a distribution and in Windows
  explore/                   What fills a drive, a folder or a distribution
  docker.rs                  What Docker does in a distribution: containers, logs, sizes, details, and removing what is unused
  tools/                     Developer tools: the list, winget, and package managers in Linux
  ssh/                       The SSH config and keys
  remote/                    Remote access: the SSH server and Tailscale in Linux, the network of Windows
  platform/                  Everything that calls Windows, with stand-ins for other systems
  process.rs                 Runs programs
  http.rs                    Downloads
  updates.rs                 Finds, checks and starts new versions of DevPilot
  preferences.rs             The settings file
  ui/                        The interface: one file per page or dialog, plus actions, command palette, theme and widgets
tests/                       Tests through the public interface; support/ has the stand-in for wsl.exe
installer/                   Inno Setup script for the Windows installer
RELEASING.md                 Release guide
CLAUDE.md, docs/agents/      Instructions for coding agents
.claude/skills/              Skills for Claude Code (listed in its README.md)
.github/                     CI and release workflows, release-note categories, Dependabot
```

DevPilot 1 was a C# app. Its code is on the [`csharp`](https://github.com/ShanelkaPramuditha/DevPilot/tree/csharp) branch.

## Conventions

- **Only `src/platform/` calls Windows.** Everything else also builds and runs its tests on Linux.
- **New logic gets tests** in `tests/`, in the file named after the part it belongs to.
- Lists are made of `Item`s (`src/ui/widgets.rs`): a picture, a title with short labels, a line of details, and the
  actions at the right. Colours are in `src/ui/theme.rs`.
- Icons come from [Phosphor](https://phosphoricons.com) (MIT). `assets/icons.ttf` holds only the ones in use; to add one,
  run `pyftsubset Phosphor.ttf --unicodes=<codes> --no-hinting` with every code of `src/ui/icons.rs` and the new one.
- The interface uses [egui](https://github.com/emilk/egui), drawn with OpenGL. It needs no web view or runtime.
- The interface never waits: slow work runs in `App::work` on its own thread and sends a `Message` back.
- Work with output to follow, such as installing a tool, runs in `App::run_job` and shows a console.
- What happens without a page (notification area, closing, hourly checks) is in `src/ui/background.rs`.
- An action for a distribution is a variant of `Action` in `src/ui/actions.rs`. The buttons, the right-click menu and the
  command palette all come from there.

## Adding a dev tool

The **Dev Tools** page is driven by `src/tools/catalog.rs`. Add an entry with the tool's winget id (and a pattern for
other editions it should recognise), and/or its package names for `apt-get`, `dnf`, `pacman` and `zypper`. Leave a
package manager out when its distributions do not ship the tool; DevPilot then shows the tool as unavailable there.
Optional packages and a post-install script (run as root, `$1` is the distribution's default user) are supported too.

On Arch Linux, installing or updating a tool also updates the distribution's other packages
(`pacman -Syu`), because Arch does not support partial upgrades.

## Continuous integration and releases

| Workflow | Runs on | Does |
|---|---|---|
| `.github/workflows/ci.yml` | Every push to `main` and every pull request | Checks formatting, builds with warnings as errors, runs the tests, then builds the x64 and ARM64 installers (attached to the run for 14 days) |
| `.github/workflows/release.yml` | Pushing a `v*.*.*` tag | Tests, builds the installers and portable zips for x64 and ARM64, and publishes a GitHub Release |

**To release a version** (full guide, version rules and checklists: [RELEASING.md](RELEASING.md)):

```powershell
git tag -a v2.1.0 -m "DevPilot 2.1.0"
git push origin v2.1.0
```

- The version comes from the tag; there is nothing to edit in the code. `v1.3.0-beta.1` publishes a **pre-release**.
- Each release contains, for x64 and ARM64: `DevPilot-<version>-win-<arch>-setup.exe` (installer) and
  `DevPilot-<version>-win-<arch>-portable.zip`, plus `SHA256SUMS.txt`. Neither needs anything else installed.
- The release notes start with a "which file do I need" table, followed by the merged pull requests grouped by
  label (`feature`, `bug`, `ui`, `dependencies`, `maintenance`...; see `.github/release.yml`). Label pull requests
  before merging; `skip-changelog` leaves one out.
- To rebuild a release, run the **Release** workflow manually (Actions tab) with the tag.

The installer is built with [Inno Setup](https://jrsoftware.org/isinfo.php) from `installer/DevPilot.iss`. It installs
per user without admin rights (all users is optional), adds a Start menu entry and an uninstaller, and upgrades in place.
Dependabot (`.github/dependabot.yml`) opens weekly pull requests for Rust packages and GitHub Actions.
