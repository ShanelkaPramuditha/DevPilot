# DevPilot in Rust

A lighter DevPilot, in development. The released app is still the C# one in the repository root; the two can run side by
side, and this one keeps its settings in its own file (`%LocalAppData%\DevPilot\rust-settings.json`).

## What works

Everything the C# app does:

| Area | What it has |
|---|---|
| Installed | Terminal, VS Code, files, start, stop, restart, default, settings, folder mounts, clone, export, import, move, convert, unregister |
| Available | Search, sorting, details, download sizes, install |
| Usage | Findings with fixes, live CPU and memory, what the memory is used for, disks, programs, ports |
| Remote Access | SSH server, port forward and firewall, Tailscale, keep running, keep the PC awake |
| Dev Tools | Install, update and remove tools on Windows (winget) or in a distribution |
| SSH and SSH Keys | Edit the SSH config, connect, test, generate keys, ssh-agent |
| Everywhere | Command palette, shortcuts, light and dark theme, notification area, single instance, start with Windows, notifications, installing and updating WSL |

It has no installer yet, and only downloads its own updates when it was installed by one. Release builds must set
`DEVPILOT_REPOSITORY` (such as `owner/name`) and `DEVPILOT_VERSION`; without the first, update checks are off. Leave it
out until the Rust version is what the repository releases: it would offer the C# app as an update.

What it does better:

- One program file of about 6 MB, with no .NET.
- A usage refresh starts `wsl.exe` once per running distribution, plus once for the list.
- Running distributions are recognised when Windows is not in English.
- Every distribution, tool, host and key has its own buttons, so nothing has to be selected first.
- The interface itself has tests, including names for screen readers.

## Build, run and test

You need [Rust](https://rustup.rs) 1.92 or later. In this folder:

```powershell
cargo run
cargo test
cargo build --release     # target\release\devpilot.exe
```

The tests need neither Windows nor WSL. On Linux, `cargo run` also opens the interface; it uses a program called `wsl`
from `PATH`, which can be a script that prints example output.

## Layout

```
src/main.rs          Opens the window
src/core/            Formatting, fuzzy search, versions and INI files
src/wsl/             Everything that talks to wsl.exe: distributions, settings, mounts, usage, findings, the catalog
src/tools/           Developer tools: the list, winget, and package managers in Linux
src/ssh/             The SSH config and keys
src/remote/          Remote access: the SSH server and Tailscale in Linux, the network of Windows
src/platform/        Everything that calls Windows, with stand-ins for other systems
src/process.rs       Runs programs
src/http.rs          Downloads
src/updates.rs       Finds, checks and starts new versions of DevPilot
src/preferences.rs   The settings file
src/ui/              The interface: one file per page or dialog, plus actions, command palette, theme and widgets
tests/               Tests through the public interface; support/ has the stand-in for wsl.exe
```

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
