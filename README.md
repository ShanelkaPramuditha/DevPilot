<img src="Assets/DevPilot.png" alt="DevPilot logo" width="96" align="right">

# DevPilot

DevPilot is a Windows desktop app (WPF, .NET 10) for developers who work with WSL:

- **WSL:** install WSL and Linux distributions; start, stop, restart, clone, export/import and configure them
  (wsl.conf, .wslconfig resource limits, disk size); mount Windows folders; live CPU, memory, disk and port usage.
- **Dev tools:** install and update Git, Docker, Node.js, Python, .NET, Go, Rust, Java and more, on Windows
  (winget) or inside a distribution (apt, dnf, pacman, zypper).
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
- An installed copy updates itself. A portable copy tells you about a new version, and you download it yourself.

## Using DevPilot

| Page | What you do there |
|---|---|
| **Installed** | Right-click a distribution for every action; double-click it to open a terminal |
| **Available** | Install a distribution from the WSL catalog |
| **Usage** | See live CPU, memory, disk, processes and ports; free cached memory |
| **Remote Access** | Follow three steps: an SSH server, access from your network, Tailscale |
| **Dev Tools** | Choose Windows or a distribution at the top, then install, update or remove tools |
| **SSH**, **SSH Keys** | Manage the hosts in your SSH config, your key pairs and ssh-agent |
| **Settings** | Choose how DevPilot starts, minimizes, closes, looks and updates |

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+K or Ctrl+Shift+P | Command palette: find any page, action, distribution or SSH host |
| Ctrl+, | Settings |
| F5 | Refresh |
| Ctrl+1, Ctrl+2, Ctrl+3 | Installed, Available, Usage |
| Ctrl+F | Search available distributions |
| Enter | Open a terminal in the selected distribution (Installed page) |
| Shift+F10 | Actions menu for the selected row |

### Files and settings DevPilot changes

Apart from its own preferences, DevPilot changes your PC and distributions only when you use the matching feature. These are the main changes. Where the table says Yes, the previous version of the file is kept next to it with `.devpilot.bak` added.

| Where | What | Backup |
|---|---|---|
| `%LocalAppData%\DevPilot\settings.json` | DevPilot's own preferences | No |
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

Uninstalling DevPilot leaves all of these in place. Before you uninstall, turn off **Start DevPilot when I sign in to
Windows** on the Settings page, and click **Remove** in step 2 of the Remote Access page if you allowed access from your network.
**Remove** does not undo **Make Private**: to do that, set the network back to public in Windows Settings.

If you turned on ssh-agent and no longer want it, run this in PowerShell as administrator:

```powershell
Stop-Service ssh-agent; Set-Service ssh-agent -StartupType Disabled
```

## Build, run and test

You need Windows and the [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0), version 10.0.402 or a later 10.0
release (set in `global.json`).

```powershell
dotnet build DevPilot.sln
dotnet run
dotnet watch                   # run and restart on changes
dotnet test DevPilot.sln
```

Local builds do not check for DevPilot updates, because they do not know where releases are published. To turn the check on, set
`RepositoryUrl` in `Directory.Build.props`.

In VS Code the same commands are available as tasks (**Terminal → Run Task**: `watch`, `build`, `test`).

## Code quality checks

Every build runs the .NET analyzers and the code-style rules in `.editorconfig`. Git hooks
([Husky.Net](https://alirezanet.github.io/Husky.Net/), configured in `.husky/task-runner.json`) enforce them:

| When | What runs |
|---|---|
| `git commit` | Formats the staged `.cs` files with `dotnet format` and re-stages them, then, if code or project files are staged, builds the solution in Release with warnings as errors (compile errors, analyzer findings, code style) |
| `git push` | Runs all tests |

The hooks install themselves on the first build of a fresh clone (or run `dotnet tool restore` and `dotnet husky install`).
CI runs the same checks, so nothing is skipped by committing without them.

- Format everything by hand: `dotnet format DevPilot.sln`
- Skip the hooks once (for example a work-in-progress commit): `git commit --no-verify`, `git push --no-verify`
- Turn the hooks off on a machine: set the environment variable `HUSKY=0`

## Repository layout

```
DevPilot.sln
Directory.Build.props        Settings shared by both projects (framework, version, authors, code analysis)
.editorconfig                Formatting and code-style rules, enforced by the build
global.json                  .NET SDK version
dotnet-tools.json            .NET tools used by the repository (Husky.Net)
.husky/                      Git hooks: pre-commit (format, lint, build) and pre-push (tests)
.vscode/                     VS Code tasks and editor settings
installer/                   Inno Setup script for the Windows installer
RELEASING.md                 Release guide
CLAUDE.md, docs/agents/      Instructions for coding agents
.claude/skills/              Skills for Claude Code (listed in its README.md)
.github/                     CI and release workflows, release-note categories, Dependabot
DevPilot.csproj              The application (its folders are below)
App.xaml(.cs)                Startup: single instance, theme, opens Views/MainWindow.xaml
Assets/                      DevPilot.ico (app and window icon, 16–256 px) and DevPilot.png (512 px logo)
Core/                        Small building blocks with no WSL knowledge (Format, FuzzyMatcher, IniDocument,
                             ObservableObject, SemanticVersion)
Models/                      Data shown in the UI: distributions, usage, mounts, tools, SSH hosts and keys, releases
Services/
  Wsl/                       Everything that talks to wsl.exe or reads WSL data
  Tools/                     Dev tools: the catalog, winget on Windows, package managers in a distribution
  Ssh/                       SSH config file, connecting and testing, SSH keys and ssh-agent
  Remote/                    Remote access: SSH server and Tailscale in a distribution, Windows port forward and firewall
  Updates/                   In-app updates from GitHub Releases
  Platform/                  Windows-side helpers (running processes, system memory, startup, sleep, VS Code)
  AppPreferences.cs          Preferences saved in %LocalAppData%\DevPilot
Theming/                     Light/dark theme and the app's colour palette
Navigation/                  Sidebar: PageInfo attached properties and NavItem
Controls/                    Reusable controls (StatTile, HistoryChart, OutputLog)
Views/
  MainWindow.xaml            Shell (sidebar + page area) and the pages
  MainWindow.*.cs            One partial file per area:
                               pages: Catalog, DistroActions, Usage, Remote, Tools, Ssh, Keys, Settings
                               window: Shell, Sidebar, Palette, Updates, WslLifecycle
  TrayIcon.cs                Notification-area icon and its menu
  WindowAttention.cs         Flashes the taskbar button
  Dialogs/                   AddMount, CommandPalette, GenerateKey, Mounts, Settings (WSL and distribution), SshHost, Update
tests/                       xUnit tests (DevPilot.Tests.csproj); folders mirror the app
rust/                        A lighter version in Rust, in development and not released (see rust/README.md)
```

## Conventions

- **Namespaces match folders** (`Services/Wsl` is `DevPilot.Services.Wsl`). This is enforced by `.editorconfig`.
- **One top-level type per file**, named after the type.
- **Dependencies point downwards:** Views → Controls/Navigation/Theming → Services → Models → Core.
  Services and Models never reference WPF windows.
- **Colours come from the theme:** use `{DynamicResource Brush.*}` (see `Theming/ThemeManager.cs`), never hard-coded colours, so light and dark mode both work.
- **New logic gets tests** in `tests/`, in the folder matching the code under test.

## Adding a page

Pages are `TabItem`s inside `DistroTabs` in `Views/MainWindow.xaml`; the sidebar is built from them.

```xml
<TabItem x:Name="ToolsTab" Header="Dev Tools"
         nav:PageInfo.Glyph="&#xE90F;"
         nav:PageInfo.Group="Tools"
         nav:PageInfo.Subtitle="Install, update and remove developer tools on Windows or inside a WSL distribution.">
    <!-- page content -->
</TabItem>
```

Put the page's code in a new partial file such as `Views/MainWindow.Tools.cs`, and add it to the
`DependentUpon` list in `DevPilot.csproj` so it nests under `MainWindow.xaml`. Use
`PageInfo.SetBadge(ToolsTab, "3")` to show a count in the sidebar. Glyphs are Segoe Fluent Icons code points.

## Adding a dev tool

The **Dev Tools** page is driven by `Services/Tools/ToolCatalog.cs`. Add an entry with the tool's
winget id (and a pattern for other editions it should recognise), and/or its package names for
`apt-get`, `dnf`, `pacman` and `zypper`. Leave a package manager out when its distributions do not
ship the tool; DevPilot then shows the tool as unavailable there. Optional packages and a
post-install script (run as root, `$1` is the distribution's default user) are supported too.

On Arch Linux, installing or updating a tool also updates the distribution's other packages
(`pacman -Syu`), because Arch does not support partial upgrades.

## Continuous integration and releases

| Workflow | Runs on | Does |
|---|---|---|
| `.github/workflows/ci.yml` | Every push to `main` and every pull request | Checks formatting, builds with warnings as errors, runs the tests, then builds the x64 and ARM64 installers (attached to the run for 14 days); checks, tests and builds the Rust version |
| `.github/workflows/release.yml` | Pushing a `v*.*.*` tag | Tests, builds the installers and portable zips for x64 and ARM64, and publishes a GitHub Release |

**To release a version** (full guide, version rules and checklists: [RELEASING.md](RELEASING.md)):

```powershell
git tag -a v1.2.0 -m "DevPilot 1.2.0"
git push origin v1.2.0
```

- The version comes from the tag; there is nothing to edit in the code. `v1.3.0-beta.1` publishes a **pre-release**.
- Each release contains, for x64 and ARM64: `DevPilot-<version>-win-<arch>-setup.exe` (installer) and
  `DevPilot-<version>-win-<arch>-portable.zip`, plus `SHA256SUMS.txt`. Both are self-contained (no .NET install needed).
- The release notes start with a "which file do I need" table, followed by the merged pull requests grouped by
  label (`feature`, `bug`, `ui`, `dependencies`, `maintenance`...; see `.github/release.yml`). Label pull requests
  before merging; `skip-changelog` leaves one out.
- To rebuild a release, run the **Release** workflow manually (Actions tab) with the tag.

The installer is built with [Inno Setup](https://jrsoftware.org/isinfo.php) from `installer/DevPilot.iss`. It installs
per user without admin rights (all users is optional), adds a Start menu entry and an uninstaller, and upgrades in place.
Dependabot (`.github/dependabot.yml`) opens weekly pull requests for NuGet packages and GitHub Actions.
