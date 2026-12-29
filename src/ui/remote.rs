//! The Remote Access page: three steps that let other computers reach a distribution.

use std::time::Duration;

use eframe::egui::{self, Align2, Button, Color32, Response, RichText, ScrollArea, Sense, Ui, vec2};

use super::console::{Console, Job};
use super::{App, Message, icons, keys, theme, widgets};
use crate::core::ini::Ini;
use crate::platform;
use crate::remote::network::{self, Network};
use crate::remote::{self, FORWARDED_PORT, SSH_PORT, Status};
use crate::wsl::{Wsl, program, settings};

#[derive(Default)]
pub struct RemotePage {
    distro: Option<String>,
    loading: bool,
    /// Nothing until it is read.
    access: Option<Result<Access, String>>,
    console: Console,
    /// The open sessions, while DevPilot keeps the PC awake for them.
    pub sessions: Option<Vec<(String, u32)>>,
}

impl RemotePage {
    pub fn needs_loading(&self) -> bool {
        self.access.is_none() && !self.loading
    }

    pub fn is_working(&self) -> bool {
        self.console.is_running()
    }
}

/// Both sides: the distribution, and Windows in front of it.
struct Access {
    status: Status,
    network: Result<Network, String>,
    /// The distribution shares the network of Windows, so nothing is forwarded.
    mirrored: bool,
    /// What the SSH server said when asked through Windows.
    greeting: Option<String>,
}

impl Access {
    fn port(&self) -> u16 {
        if self.mirrored { SSH_PORT } else { FORWARDED_PORT }
    }

    fn allowed(&self) -> bool {
        self.network.as_ref().is_ok_and(|network| network.firewall && (self.mirrored || network.forwarded))
    }

    fn host(&self) -> &str {
        let adapter = self.network.as_ref().ok().and_then(|network| network.adapters.first());
        adapter.map_or("127.0.0.1", |adapter| &adapter.address)
    }

    /// The adapters whose network Windows does not trust.
    fn public(&self) -> Vec<String> {
        let adapters = self.network.iter().flat_map(|network| &network.adapters).filter(|adapter| adapter.public);
        let mut names: Vec<String> = adapters.map(|adapter| adapter.name.clone()).collect();
        names.dedup();
        names
    }
}

fn read(wsl: &Wsl, distro: &str, mirrored: bool) -> Result<Access, String> {
    std::thread::scope(|scope| {
        let network = scope.spawn(network::status);
        let status = remote::status(wsl, distro)?;
        let network = network.join().unwrap_or_else(|_| Err("Windows could not be asked.".into()));
        let mut access = Access { status, network, mirrored, greeting: None };
        if access.allowed() && access.status.ssh_running {
            access.greeting = network::probe_ssh(access.host(), access.port(), Duration::from_secs(3));
        }
        Ok(access)
    })
}

/// What the buttons of the steps do.
enum Step {
    SetUpSsh,
    AllowKeys,
    AllowNetwork,
    RemoveNetwork,
    MakePrivate,
    Tailscale,
}

impl App {
    pub(super) fn load_remote(&mut self, ctx: &egui::Context) {
        if self.remote.loading || self.remote.console.is_running() {
            return;
        }
        if !self.own_distros().any(|d| Some(&d.name) == self.remote.distro.as_ref()) {
            let first = self.own_distros().find(|d| d.is_default).or(self.own_distros().next());
            self.remote.distro = first.map(|d| d.name.clone());
            self.remote.access = None;
        }
        let Some(distro) = self.remote.distro.clone() else {
            return;
        };

        self.remote.loading = true;
        let config = self.shared_config.as_deref().and_then(|path| settings::read_shared(path).ok());
        let config = Ini::parse(&config.unwrap_or_default());
        let mirrored = config.get("wsl2", "networkingMode").is_some_and(|mode| mode.eq_ignore_ascii_case("mirrored"));
        self.work(ctx, move |wsl| {
            let access = read(wsl, &distro, mirrored);
            Message::Then(Box::new(move |app, ctx| {
                app.remote.loading = false;
                if app.remote.distro.as_ref() != Some(&distro) {
                    // Another one was chosen meanwhile.
                    return app.load_remote(ctx);
                }
                app.remote.access = Some(access);
            }))
        });
    }

    pub(super) fn remote_page(&mut self, ui: &mut Ui) {
        self.remote.console.show(ui);

        if self.own_distros().next().is_none() {
            return widgets::placeholder(
                ui,
                icons::CUBE,
                "Install a distribution first",
                "Choose one on the Available page.",
            );
        }

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.remote_steps(ui));
    }

    fn remote_steps(&mut self, ui: &mut Ui) {
        self.remote_options(ui);
        let Some(distro) = self.remote.distro.clone() else {
            return;
        };
        let access = match &self.remote.access {
            Some(Ok(access)) => access,
            Some(Err(error)) => {
                return widgets::placeholder(ui, icons::WARNING, &format!("{distro} could not be read"), error);
            }
            None => {
                let text = "This starts the distribution, and asks Windows about its network.";
                return widgets::placeholder(ui, "", &format!("Checking {distro}..."), text);
            }
        };

        let idle = !self.remote.loading && !self.remote.console.is_running();
        let mut step = None;
        let mut copied = None;
        if self.distros().iter().any(|d| d.name == distro && !d.running) {
            ui.weak(format!("{distro} is stopped now. This is how it was when it was last checked."));
        }
        ui.add_enabled_ui(idle, |ui| {
            widgets::card(ui, |ui| ssh_step(ui, access, &mut step));
            widgets::card(ui, |ui| network_step(ui, access, &mut step, &mut copied));
            widgets::card(ui, |ui| tailscale_step(ui, access, &mut step, &mut copied));
        });
        if let Some(command) = copied {
            self.status = format!("Copied: {command}");
            ui.ctx().copy_text(command);
        }
        if let Some(step) = step {
            self.request_step(ui.ctx(), step, distro);
        }
    }

    fn remote_options(&mut self, ui: &mut Ui) {
        let mut distro = self.remote.distro.clone();
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Distribution");
            ui.add_enabled_ui(!self.remote.console.is_running(), |ui| {
                let shown = distro.clone().unwrap_or_default();
                let choice = egui::ComboBox::from_id_salt("remote distro").width(180.0).selected_text(shown);
                let choice = choice.show_ui(ui, |ui| {
                    for choice in self.own_distros() {
                        ui.selectable_value(&mut distro, Some(choice.name.clone()), &choice.name);
                    }
                });
                choice.response.labelled_by(label.id);
            });
        });
        if distro != self.remote.distro {
            self.remote.distro = distro.clone();
            self.remote.access = None;
            self.load_remote(ui.ctx());
        }

        widgets::card(ui, |ui| {
            if let Some(distro) = distro {
                let mut keep = self.settings.keep_running.contains(&distro);
                let title = format!("Keep {distro} running");
                let hint = "WSL stops idle distributions. DevPilot starts this one and keeps it running.";
                if widgets::switch(ui, &mut keep, &title, hint) {
                    self.keep_running(ui.ctx(), distro, keep);
                }
            }
            self.keep_awake_option(ui);
            let colors = theme::palette(ui);
            if let Some(sessions) = self.remote.sessions.as_ref().filter(|_| self.settings.keep_awake) {
                let total: u32 = sessions.iter().map(|(_, count)| count).sum();
                let names: Vec<&str> = sessions.iter().map(|(name, _)| name.as_str()).collect();
                let plural = if total == 1 { "" } else { "s" };
                let (color, text) = match total {
                    0 => (colors.muted, "No one is connected · Windows sleeps as usual".into()),
                    _ => (
                        colors.success,
                        format!("{total} remote session{plural} in {} · this PC stays awake", names.join(", ")),
                    ),
                };
                ui.horizontal(|ui| {
                    widgets::dot(ui, color);
                    ui.label(RichText::new(text).color(colors.secondary));
                });
            }
        });
    }

    /// The same option is on the Settings page.
    pub(super) fn keep_awake_option(&mut self, ui: &mut Ui) {
        let hint = "Windows does not sleep while an SSH session is open. The screen can still turn off, and closing the \
                    lid still sleeps.";
        if widgets::switch(ui, &mut self.settings.keep_awake, "Stay awake while someone is connected", hint) {
            self.save_settings();
            self.update_keep_awake(ui.ctx());
        }
    }

    pub(super) fn keep_running(&mut self, ctx: &egui::Context, distro: String, keep: bool) {
        self.settings.keep_running.retain(|name| *name != distro);
        if keep {
            self.settings.keep_running.push(distro.clone());
        }
        self.save_settings();
        // Also when it runs already: without a program in it, WSL stops it after a few seconds.
        if keep {
            let done = format!("{distro} is kept running");
            self.change(ctx, format!("Starting {distro}..."), done, move |wsl| wsl.start(&distro));
        }
    }

    /// Runs a step, after a question when it changes Windows or more than its button says.
    fn request_step(&mut self, ctx: &egui::Context, step: Step, distro: String) {
        let Some(Ok(access)) = &self.remote.access else {
            return;
        };
        // Arch does not support updating only some of its packages.
        let updates_all = access.status.manager == "pacman";
        let update = format!("This can also update all other packages in {distro}, because it uses Arch Linux.");
        let (title, text, button) = match step {
            Step::SetUpSsh if updates_all => ("Set up the SSH server?".into(), update, "Set Up SSH Server"),
            Step::Tailscale if updates_all && !access.status.tailscale => {
                ("Install Tailscale?".into(), update, "Install Tailscale")
            }
            Step::AllowKeys => {
                let keys = keys::public_keys();
                if keys.is_empty() {
                    self.error = Some(
                        "There are no public keys on this PC yet. Generate one on the SSH Keys page first.".into(),
                    );
                    return;
                }
                let names: Vec<String> = keys.iter().map(|(name, _)| format!("• {name}")).collect();
                let title = format!("Allow these keys to log in to {distro} as {}?", access.status.user);
                (title, names.join("\n"), "Allow Keys")
            }
            Step::AllowNetwork => {
                let port = access.port();
                let what = if access.mirrored {
                    format!("DevPilot adds firewall rules that allow port {port}.")
                } else {
                    format!(
                        "DevPilot adds a port forward (port {port} of Windows to port {SSH_PORT} of the distribution) and a \
                         firewall rule for port {port}."
                    )
                };
                let text = format!(
                    "{what}\n\nThe rules apply to private and work networks only, not public ones. Windows asks for \
                     administrator rights."
                );
                ("Let computers on your network connect?".into(), text, "Allow from My Network")
            }
            Step::MakePrivate => {
                let text = "Do this only for networks you trust, such as your home or office: other devices on a private \
                            network can find this PC and use what it shares. Windows asks for administrator rights.";
                let names = access.public().join(" and ");
                (format!("Treat {names} as a private network?"), text.into(), "Make Private")
            }
            Step::SetUpSsh | Step::RemoveNetwork | Step::Tailscale => return self.run_step(ctx, step, distro),
        };
        self.ask(&title, &text, button, move |app, ctx| app.run_step(ctx, step, distro));
    }

    fn run_step(&mut self, ctx: &egui::Context, step: Step, distro: String) {
        let Some(Ok(access)) = &self.remote.access else {
            return;
        };
        let status = access.status.clone();
        let (mirrored, port, public) = (access.mirrored, access.port(), access.public());
        type Task = Box<dyn FnOnce(&Wsl, &Job) -> Result<String, String> + Send>;
        let failed = |code| Ok(format!("It failed (exit code {code}). See the output below."));
        let (title, can_cancel, task): (String, bool, Task) = match step {
            Step::SetUpSsh => (
                format!("Setting up the SSH server in {distro}..."),
                true,
                Box::new(move |wsl, job| {
                    match remote::set_up_ssh(wsl, &distro, &status, &|line| job.line(line), &job.cancel)? {
                        0 => Ok(format!("The SSH server in {distro} is running on port {SSH_PORT}.")),
                        code => failed(code),
                    }
                }),
            ),
            Step::AllowKeys => (
                format!("Allowing your SSH keys in {distro}..."),
                true,
                Box::new(move |wsl, job| {
                    let keys: Vec<String> = keys::public_keys().into_iter().map(|(_, text)| text).collect();
                    let args = [status.user.as_str(), &remote::encode_keys(&keys)];
                    let on_line = |line| job.line(line);
                    match wsl.stream_script(&distro, remote::AUTHORIZE_KEYS, &args, &on_line, &job.cancel)? {
                        0 => Ok(format!("Your SSH keys can log in to {distro} as {}.", status.user)),
                        code => failed(code),
                    }
                }),
            ),
            Step::AllowNetwork => (
                "Adding the port forward and firewall rules...".into(),
                false,
                Box::new(move |_, _| {
                    platform::run_powershell_elevated(&network::allow_script(mirrored))?;
                    Ok(if status.ssh_running {
                        format!("Computers on your network can now connect on port {port}.")
                    } else {
                        format!("Windows now lets other computers in on port {port}. Next, set up the SSH server.")
                    })
                }),
            ),
            Step::RemoveNetwork => (
                "Removing the port forward and firewall rules...".into(),
                false,
                Box::new(|_, _| {
                    platform::run_powershell_elevated(&network::remove_script())?;
                    Ok("Other computers can no longer connect through Windows.".into())
                }),
            ),
            Step::MakePrivate => (
                "Making the network private...".into(),
                false,
                Box::new(move |_, _| {
                    platform::run_powershell_elevated(&network::make_private_script(&public))?;
                    Ok(format!("{} is now a private network.", public.join(" and ")))
                }),
            ),
            Step::Tailscale => (
                format!("Setting up Tailscale in {distro}: follow the terminal window to sign in..."),
                false,
                Box::new(move |_, job| {
                    let host = remote::tailscale_host_name(&distro, &platform::computer_name());
                    job.line(format!(
                        "A terminal window installs Tailscale and shows a sign-in link. This machine will be called {host}."
                    ));
                    let script = remote::tailscale_script(&status.manager);
                    let args =
                        ["--distribution", &distro, "--user", "root", "--exec", "sh", "-c", &script, "sh", &host];
                    let mut window = platform::open_console(&program(), &args)?;
                    window.wait().map_err(|error| error.to_string())?;
                    Ok("The terminal window was closed. The status above shows whether Tailscale is connected.".into())
                }),
            ),
        };
        let console: fn(&mut App) -> &mut Console = |app| &mut app.remote.console;
        self.run_job(ctx, console, ("Remote access", title), can_cancel, task, |app, ctx| {
            app.load_remote(ctx);
            app.list(ctx);
        });
    }
}

/// The number, title and state of a step. The number turns into a check mark when it is done.
fn heading(ui: &mut Ui, number: &str, title: &str, color: Color32, state: &str) {
    let colors = theme::palette(ui);
    ui.horizontal(|ui| {
        let (circle, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        let done = color == colors.success;
        let (text, font) = if done { (icons::CHECK, theme::icon(19.0)) } else { (number, theme::semibold(16.0)) };
        ui.painter().circle_filled(circle.center(), 18.0, color.gamma_multiply(0.15));
        ui.painter().text(circle.center(), Align2::CENTER_CENTER, text, font, color);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).font(theme::semibold(16.0)));
            ui.label(RichText::new(state).size(13.0).color(color));
        });
    });
}

fn ssh_step(ui: &mut Ui, access: &Access, step: &mut Option<Step>) {
    let colors = theme::palette(ui);
    let status = &access.status;
    let (color, state) = match status.ssh_port {
        _ if !status.ssh_installed => (colors.muted, "Not set up".into()),
        _ if !status.ssh_running => (colors.warning, "Installed, but not running".into()),
        None => (colors.warning, "Running, but its port could not be read. Repair it if nobody can connect.".into()),
        Some(port) if port != SSH_PORT => (
            colors.warning,
            format!("Running on port {port}. Repair it to use port {SSH_PORT}, which DevPilot expects."),
        ),
        _ => (colors.success, format!("Running on port {SSH_PORT} · log in as {}", status.user)),
    };
    heading(ui, "1", "Turn on the SSH server", color, &state);
    ui.weak(
        "Other computers connect with SSH. Sign in with your Linux user's password, or allow your SSH keys to log in \
         without one.",
    );
    ui.horizontal_wrapped(|ui| {
        let text = if status.ssh_installed { "Repair and Restart" } else { "Set Up SSH Server" };
        if step_button(ui, text, !status.ssh_running).clicked() {
            *step = Some(Step::SetUpSsh);
        }
        let hint = "Let the public keys on this PC (SSH Keys page) log in without a password";
        if ui.add_enabled(status.ssh_installed, Button::new("Allow My SSH Keys")).on_hover_text(hint).clicked() {
            *step = Some(Step::AllowKeys);
        }
    });
}

fn network_step(ui: &mut Ui, access: &Access, step: &mut Option<Step>, copied: &mut Option<String>) {
    let colors = theme::palette(ui);
    let (status, allowed, public) = (&access.status, access.allowed(), access.public());
    let (host, port) = (access.host(), access.port());
    let (color, state) = match (&access.network, &access.greeting) {
        (Err(error), _) => (colors.warning, format!("Windows could not be asked: {error}")),
        _ if !allowed => (colors.muted, "Not allowed yet".into()),
        _ if !status.ssh_running => {
            (colors.warning, "Windows lets other computers in, but the SSH server of step 1 is not running".into())
        }
        (_, None) => (
            colors.warning,
            format!("Allowed, but nothing answers on {host}:{port}. Repair step 1, or restart the distribution."),
        ),
        _ if !public.is_empty() => {
            (colors.warning, format!("Answers on {host}:{port}, but Windows blocks others on a public network"))
        }
        (_, Some(greeting)) => (colors.success, format!("Ready: answers on {host}:{port} ({greeting})")),
    };
    heading(ui, "2", "Let computers on your network connect", color, &state);
    ui.weak(if access.mirrored {
        format!("WSL shares the network of Windows (mirrored), so a firewall rule for port {port} is enough.")
    } else {
        format!("Windows forwards port {port} to the SSH server of the distribution.")
    });
    if !public.is_empty() {
        ui.label(format!(
            "Windows treats {} as a public network, so it blocks connections from other computers. If this is your home or \
             office network, make it private. On networks you don't trust, leave it public and use Tailscale instead.",
            public.join(" and ")
        ));
    }
    ui.horizontal_wrapped(|ui| {
        let text = if allowed { "Allow Again" } else { "Allow from My Network" };
        if step_button(ui, text, !allowed).on_hover_text("Asks for administrator rights").clicked() {
            *step = Some(Step::AllowNetwork);
        }
        if !public.is_empty() && ui.button("Make Private").clicked() {
            *step = Some(Step::MakePrivate);
        }
        let there = access.network.as_ref().is_ok_and(|network| network.firewall || network.forwarded);
        let hint = "Remove DevPilot's port forward and firewall rules";
        if there && ui.button("Remove").on_hover_text(hint).clicked() {
            *step = Some(Step::RemoveNetwork);
        }
    });
    if allowed {
        let adapters = access.network.iter().flat_map(|network| &network.adapters);
        for adapter in adapters {
            command(ui, format!("ssh -p {port} {}@{}", status.user, adapter.address), &adapter.name, copied);
        }
        command(ui, format!("ssh -p {port} {}@{}", status.user, platform::computer_name()), "by PC name", copied);
    }
}

fn tailscale_step(ui: &mut Ui, access: &Access, step: &mut Option<Step>, copied: &mut Option<String>) {
    let colors = theme::palette(ui);
    let status = &access.status;
    let connected = status.tailscale_connected();
    let name = status.tailscale_name.as_ref().or(status.tailscale_address.as_ref());
    let (color, state) = if !status.tailscale {
        (colors.muted, "Not set up".into())
    } else if connected {
        (colors.success, format!("Connected as {}", name.map_or("this machine", String::as_str)))
    } else {
        let state = status.tailscale_state.as_deref().unwrap_or("stopped");
        (colors.warning, format!("Installed, not signed in ({state})"))
    };
    heading(ui, "3", "Connect from anywhere (optional)", color, &state);
    ui.weak(
        "Tailscale connects your devices into a private network over the internet, without opening ports on your router. \
         Install it on the other computer and sign in with the same account; Tailscale SSH then needs no keys or passwords.",
    );
    let text = if connected { "Sign In Again" } else { "Set Up Tailscale" };
    if step_button(ui, text, !connected).on_hover_text("Opens a terminal window").clicked() {
        *step = Some(Step::Tailscale);
    }
    if connected {
        if let Some(name) = status.tailscale_name.as_deref().and_then(|name| name.split('.').next()) {
            command(ui, format!("ssh {}@{name}", status.user), "Tailscale name", copied);
        }
        if let Some(address) = &status.tailscale_address {
            command(ui, format!("ssh {}@{address}", status.user), "Tailscale address", copied);
        }
    }
}

/// The accent colour is for what is still to do.
fn step_button(ui: &mut Ui, text: &str, to_do: bool) -> Response {
    if to_do { widgets::primary_button(ui, "", text, "", true) } else { widgets::icon_button(ui, "", text, "", true) }
}

/// A command for the other computer, with a button that copies it.
fn command(ui: &mut Ui, command: String, label: &str, copied: &mut Option<String>) {
    ui.horizontal_wrapped(|ui| {
        let clicked = widgets::icon_button(ui, icons::COPY, "", &format!("Copy {command}"), true).clicked();
        ui.monospace(&command);
        ui.weak(label);
        if clicked {
            *copied = Some(command);
        }
    });
}
