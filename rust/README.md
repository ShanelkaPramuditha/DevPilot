# DevPilot in Rust

A lighter DevPilot, in development. The released app is still the C# one in the repository root; the two can run side by
side, and this one keeps its settings in its own file (`%LocalAppData%\DevPilot\rust-settings.json`).

## What works

| Area | Here | Still only in the C# app |
|---|---|---|
| Installed | List, terminal, files, start, stop, restart, set as default | VS Code, folder mounts, settings, convert, clone, export, import, unregister |
| Available | Search, details, install | Sorting, download sizes |
| Usage | Findings, live CPU and memory, disk, programs, ports, free cached memory | Memory breakdown, refresh interval |
| Everywhere | Command palette, shortcuts, light and dark theme | Dev Tools, SSH, SSH Keys, Remote Access, Settings page, notification area, single instance, start with Windows, updates, installing WSL, installer |

What it does better:

- One program file of about 5 MB, with no .NET.
- A usage refresh starts `wsl.exe` once per running distribution, plus once for the list.
- Running distributions are recognised when Windows is not in English.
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
src/core/            Formatting and fuzzy search
src/wsl/             Everything that talks to wsl.exe: distributions, usage, health findings, the catalog
src/platform.rs      Everything that calls Windows, with stand-ins for other systems
src/preferences.rs   The settings file
src/ui/              The interface: one file per page, plus actions, command palette, theme and widgets
tests/               Tests through the public interface; support/ has the stand-in for wsl.exe
```

- The interface uses [egui](https://github.com/emilk/egui), drawn with OpenGL. It needs no web view or runtime.
- The interface never waits: slow work runs in `App::work` on its own thread and sends a `Message` back.
- An action for a distribution is a variant of `Action` in `src/ui/actions.rs`. The buttons, the right-click menu and the
  command palette all come from there.
