//! What Docker does in a distribution: containers with their live figures, logs, and what its data takes.
//! Only `docker_remove` changes anything, and a stopped distribution is never started just to look.

use regex_lite::Regex;
use serde_json::Value;

use crate::core::progress::{Progress, part};
use crate::wsl::Wsl;

/// Before each script: a Docker in rootless mode listens in a folder of its user, not where root looks.
/// Its installer also puts the program in the bin folder of that user.
pub const FIND: &str = r#"
if [ ! -S /var/run/docker.sock ]; then
    for socket in /run/user/*/docker.sock; do
        if [ -S "$socket" ]; then
            export DOCKER_HOST="unix://$socket"
            home=$(getent passwd "$(basename "${socket%/docker.sock}")" | cut -d: -f6)
            # Last, so that nothing else in it replaces a program of the system.
            if [ -n "$home" ]; then PATH="$PATH:$home/bin"; fi
            break
        fi
    done
fi
"#;

/// The docker of Docker Desktop on the Windows side is no use: without its integration it only explains itself.
const SCRIPT: &str = r#"
case "$(command -v docker)" in
    ''|/mnt/[a-z]/*|*/'Program Files'/*) echo '--- missing ---'; exit 0 ;;
esac
if ! answer=$(timeout 20 docker version --format '{{.Server.Version}}' 2>&1 >/dev/null); then
    printf '%s\n' '--- down ---' "$answer"
    exit 0
fi
echo '--- info ---'
timeout 20 docker info --format '{{.ServerVersion}}|{{.NCPU}}|{{.MemTotal}}|{{.OperatingSystem}}' 2>/dev/null
echo '--- containers ---'
timeout 20 docker ps --all --no-trunc --format '{{json .}}' || exit 1
echo '--- stats ---'
timeout 20 docker stats --no-stream --no-trunc --format '{{json .}}' 2>/dev/null
echo '--- networks ---'
timeout 20 docker network ls --no-trunc --format '{{json .}}' 2>/dev/null
exit 0
"#;

/// The totals count layers that images share only once, so they cannot be added up from the second list.
const SIZES: &str = r#"
docker system df --format '{{json .}}' && docker system df --verbose --format '{{json .}}'
"#;

const LOGS: &str = r#"timeout 30 docker logs --tail 1000 "$1" 2>&1"#;

/// $1 is the kind, the others are what to remove. Never by force, so Docker itself refuses what is in use.
const REMOVE: &str = r#"
kind=$1
shift
if [ "$kind" = builder ]; then docker builder prune --all --force; exit; fi
remove() {
    names=$1
    if [ "$kind" = image ]; then
        # Without this check, one with several names would lose all but the last of them.
        if [ -n "$(docker ps --all --quiet --filter "ancestor=$1")" ]; then
            echo 'A container uses it, or an image made from it.'
            return 1
        fi
        # By its ID, Docker does not remove one with several names.
        tags=$(docker image inspect --format '{{range .RepoTags}}{{.}} {{end}}' "$1") || { echo "$tags"; return 1; }
        names=${tags:-$1}
    fi
    # Names have no spaces.
    docker "$kind" rm $names
}
for id; do
    printf 'now %s\n' "$id"
    if why=$(remove "$id" 2>&1 </dev/null); then
        printf 'removed %s\n' "$id"
    else
        printf 'failed %s %s\n' "$id" "$(printf '%s' "$why" | tr '\n' ' ')"
    fi
done
"#;

/// $1 is the kind, $2 its ID or name. The containers come without their environment, which can hold passwords.
const DETAILS: &str = r#"
timeout 30 docker "$1" inspect --format '{{json .}}' "$2" || exit 1
if [ "$1" = container ]; then exit; fi
echo '--- containers ---'
timeout 30 docker ps --all --quiet --no-trunc | xargs timeout 30 docker container inspect --format \
    '{"Id":{{json .Id}},"Name":{{json .Name}},"Image":{{json .Image}},"State":{{json .State}},"Mounts":{{json .Mounts}},"Networks":{{json .NetworkSettings.Networks}},"Labels":{{json .Config.Labels}}}' 2>/dev/null
exit 0
"#;

/// Windows limits the length of a command, and names can have 255 characters.
const AT_ONCE: usize = 100;

/// Longer lines, such as a whole file as JSON, are cut: nobody reads them in a window.
const MAX_LINE: usize = 2000;

pub enum State {
    /// The distribution is stopped.
    Stopped,
    /// Docker is not installed in it.
    Missing,
    /// Docker does not answer, and what it says about it.
    Down(String),
    Ready(Docker),
}

#[derive(Default)]
pub struct Docker {
    pub version: String,
    /// The system it runs on, such as "Docker Desktop".
    pub system: String,
    pub cpus: u32,
    pub memory: u64,
    /// Those that run first.
    pub containers: Vec<Container>,
    pub networks: Vec<Network>,
}

pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub command: String,
    pub running: bool,
    /// In the words of Docker, such as "Up 3 hours (healthy)".
    pub status: String,
    pub ports: String,
    pub networks: String,
    /// Names of volumes, and folders.
    pub mounts: Vec<String>,
    /// Of Docker Compose; empty for one that was started by itself.
    pub project: String,
    service: String,
    /// Only while it runs.
    pub stats: Option<Stats>,
}

pub struct Stats {
    /// Of one core, so it can be more than 100.
    pub cpu_percent: f64,
    pub memory: u64,
    /// Received and sent, in the words of Docker.
    pub network: String,
    /// Read and written.
    pub disk: String,
    pub processes: u32,
}

pub struct Network {
    pub name: String,
    pub driver: String,
    pub scope: String,
}

/// What can be removed.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Thing {
    #[default]
    Container,
    Image,
    Volume,
    Network,
    /// As a whole.
    BuildCache,
}

impl Thing {
    fn command(self) -> &'static str {
        match self {
            Thing::Container => "container",
            Thing::Image => "image",
            Thing::Volume => "volume",
            Thing::Network => "network",
            Thing::BuildCache => "builder",
        }
    }
}

/// More about one thing.
pub struct Details {
    /// Titles and values, which can have several lines.
    pub facts: Vec<(String, String)>,
    /// The containers that use it, also stopped ones.
    pub users: Vec<User>,
}

pub struct User {
    pub id: String,
    pub name: String,
    /// Such as "running" or "exited".
    pub state: String,
    /// Where the container has it, and what it belongs to.
    pub place: String,
}

#[derive(Default)]
pub struct Removed {
    /// The ID or name of each that is gone.
    pub gone: Vec<String>,
    /// The same of each that is still there, and why.
    pub problems: Vec<(String, String)>,
}

pub struct Sizes {
    /// Images, containers, volumes and the build cache.
    pub kinds: Vec<Kind>,
    /// The largest first.
    pub images: Vec<Image>,
    pub volumes: Vec<Volume>,
}

/// What everything of one kind takes.
pub struct Kind {
    pub name: String,
    pub count: u32,
    /// How many are in use.
    pub active: u32,
    pub size: u64,
    pub reclaimable: u64,
}

pub struct Image {
    pub id: String,
    /// The first of its names, as Docker lists no others.
    pub name: String,
    pub size: Option<u64>,
    /// How many have it, also stopped ones. Unknown when Docker does not say.
    pub containers: Option<u32>,
    /// Such as "2 weeks ago".
    pub created: String,
}

pub struct Volume {
    pub name: String,
    pub driver: String,
    /// Unknown when the data is somewhere else.
    pub size: Option<u64>,
    pub containers: Option<u32>,
}

impl Container {
    /// Docker only removes those that do not run.
    pub fn has_ended(&self) -> bool {
        ["Exited", "Created", "Dead"].iter().any(|state| self.status.starts_with(state))
    }

    /// Its service, when the name is the one Compose made up: "shop-db-1" is "db" in the project "shop".
    fn service_name(&self) -> Option<String> {
        let rest = self.name.strip_prefix(&self.project)?.strip_prefix(['-', '_'])?;
        let number = rest.strip_prefix(&self.service)?.strip_prefix(['-', '_'])?;
        let is_made_up = !self.service.is_empty() && number.parse::<u32>().is_ok();
        is_made_up.then(|| if number == "1" { self.service.clone() } else { format!("{}-{number}", self.service) })
    }
}

impl Docker {
    /// Whether no container has it, not even a stopped one, and it is not one of Docker's own.
    pub fn is_unused(&self, network: &Network) -> bool {
        const OWN: [&str; 5] = ["bridge", "host", "none", "docker_gwbridge", "ingress"];
        network.scope == "local"
            && !OWN.contains(&network.name.as_str())
            && self.users_of_network(&network.name).is_empty()
    }

    /// The name without its project, unless another container would have the same one.
    pub fn short_name(&self, container: &Container) -> String {
        let short = |container: &Container| container.service_name().unwrap_or_else(|| container.name.clone());
        let name = short(container);
        let others = self.containers.iter().filter(|other| other.id != container.id);
        if others.map(short).any(|other| other == name) { container.name.clone() } else { name }
    }

    /// The use of all cores together, 0 to 100.
    pub fn cpu_percent(&self) -> f64 {
        // The sum of nothing is -0.
        self.stats().map(|stats| stats.cpu_percent).fold(0.0, |sum, percent| sum + percent)
            / f64::from(self.cpus.max(1))
    }

    pub fn memory_used(&self) -> u64 {
        self.stats().map(|stats| stats.memory).sum()
    }

    /// The containers that have a volume, also stopped ones.
    pub fn users_of_volume(&self, volume: &str) -> Vec<&Container> {
        self.containers.iter().filter(|container| container.mounts.iter().any(|mount| mount == volume)).collect()
    }

    pub fn users_of_network(&self, network: &str) -> Vec<&Container> {
        self.containers.iter().filter(|container| container.networks.split(',').any(|name| name == network)).collect()
    }

    /// Those whose image can be recognised: Docker lists it as it was written when the container was made.
    pub fn users_of_image(&self, image: &Image) -> Vec<&Container> {
        let digest = |id: &str| id.trim_start_matches("sha256:").to_string();
        let is_it = |written: &str| {
            let has_tag = written.rsplit('/').next().is_some_and(|name| name.contains(':'));
            let is_id = written.len() >= 6 && digest(written).bytes().all(|b| b.is_ascii_hexdigit());
            written == image.name
                || !has_tag && format!("{written}:latest") == image.name
                || is_id && digest(&image.id).starts_with(&digest(written))
        };
        self.containers.iter().filter(|container| is_it(&container.image)).collect()
    }

    fn stats(&self) -> impl Iterator<Item = &Stats> {
        self.containers.iter().filter_map(|container| container.stats.as_ref())
    }
}

impl Sizes {
    pub fn total(&self) -> u64 {
        self.kinds.iter().map(|kind| kind.size).sum()
    }

    pub fn reclaimable(&self) -> u64 {
        self.kinds.iter().map(|kind| kind.reclaimable).sum()
    }
}

impl Wsl {
    pub fn docker(&self, distro: &str) -> Result<State, String> {
        if !self.runs(distro)? {
            return Ok(State::Stopped);
        }
        let output = self.script(distro, &format!("{FIND}{SCRIPT}"), &[])?;
        if let Some(why) = output.split_once("--- down ---\n") {
            return Ok(State::Down(why.1.trim().into()));
        }
        // A whole line: the command of a container can have any text in it.
        let missing = output.lines().any(|line| line == "--- missing ---");
        Ok(if missing { State::Missing } else { State::Ready(parse(&output)) })
    }

    /// Docker measures every volume for this, which can take long.
    pub fn docker_sizes(&self, distro: &str) -> Result<Sizes, String> {
        if !self.runs(distro)? {
            return Err(format!("{distro} is stopped."));
        }
        let output = self.long_script(distro, true, &format!("{FIND}{SIZES}"), &[], &|_| {})?;
        let (mut kinds, mut images, mut volumes) = (Vec::new(), Vec::new(), Vec::new());
        for value in objects(output.lines()) {
            if value["Type"].is_string() {
                kinds.push(Kind {
                    name: text(&value, "Type")
                        .replace("Local Volumes", "Volumes")
                        .replace("Build Cache", "Build cache"),
                    count: number(&value, "TotalCount"),
                    active: number(&value, "Active"),
                    size: size(&value, "Size").unwrap_or(0),
                    reclaimable: size(&value, "Reclaimable").unwrap_or(0),
                });
            }
            images.extend(value["Images"].as_array().into_iter().flatten().map(image));
            volumes.extend(value["Volumes"].as_array().into_iter().flatten().map(|volume| Volume {
                name: text(volume, "Name"),
                driver: text(volume, "Driver"),
                size: size(volume, "Size"),
                containers: text(volume, "Links").parse().ok(),
            }));
        }
        images.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        volumes.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        Ok(Sizes { kinds, images, volumes })
    }

    /// The last lines a container wrote, without colours.
    pub fn docker_logs(&self, distro: &str, container: &str) -> Result<Vec<String>, String> {
        if !self.runs(distro)? {
            return Err(format!("{distro} is stopped."));
        }
        let output = self.script(distro, &format!("{FIND}{LOGS}"), &[container])?;
        let codes = Regex::new("\u{1b}(\\[[0-?]*[ -/]*[@-~]|\\][^\u{7}\u{1b}]*(\u{7}|\u{1b}\\\\)|[@-Z\\\\^_])")
            .expect("the pattern is valid");
        let plain = |line: &str| {
            let line = codes.replace_all(line, "");
            // A progress bar writes over its own line.
            let shown = line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default();
            shown.chars().filter(|c| *c == '\t' || !c.is_control()).take(MAX_LINE).collect()
        };
        Ok(output.split_terminator('\n').map(plain).collect())
    }

    /// What there is to know about one thing, and which containers use it.
    pub fn docker_details(&self, distro: &str, thing: Thing, id: &str) -> Result<Details, String> {
        if !self.runs(distro)? {
            return Err(format!("{distro} is stopped."));
        }
        let output = self.script(distro, &format!("{FIND}{DETAILS}"), &[thing.command(), id])?;
        let value = objects(output.lines().take_while(|line| !line.starts_with("--- "))).next();
        let value = value.ok_or("Docker gave an answer that DevPilot does not understand.")?;
        let mut users: Vec<User> =
            objects(section(&output, "containers")).filter_map(|container| user(&container, thing, id)).collect();
        users.sort_by_key(|user| (user.state != "running", user.name.to_lowercase()));
        Ok(Details { facts: facts(&value, thing), users })
    }

    /// Removes what was chosen by ID or name, and nothing else. The build cache has no parts to choose.
    pub fn docker_remove(
        &self,
        distro: &str,
        thing: Thing,
        ids: &[String],
        progress: &Progress,
    ) -> Result<Removed, String> {
        if !self.runs(distro)? {
            return Err(format!("{distro} is stopped."));
        }
        let kind = thing.command();
        let script = format!("{FIND}{REMOVE}");
        if thing == Thing::BuildCache {
            return self.long_script(distro, true, &script, &[kind], &|_| {}).map(|_| Removed::default());
        }

        let mut removed = Removed::default();
        for (round, some) in ids.chunks(AT_ONCE).enumerate() {
            let args: Vec<&str> = std::iter::once(kind).chain(some.iter().map(String::as_str)).collect();
            let on_line = |line: &str| {
                let at = line.strip_prefix("now ").and_then(|id| some.iter().position(|other| other == id));
                if let Some(at) = at {
                    let done = round * AT_ONCE + at;
                    progress.set(format!("{} of {}", done + 1, ids.len()), part(done as u64, ids.len() as u64));
                }
            };
            let output = self.long_script(distro, true, &script, &args, &on_line)?;
            removed.gone.extend(output.lines().filter_map(|line| line.strip_prefix("removed ")).map(String::from));
            let problems = output.lines().filter_map(|line| line.strip_prefix("failed ")?.split_once(' '));
            removed.problems.extend(problems.map(|(id, why)| (id.to_string(), why.trim().to_string())));
        }
        Ok(removed)
    }

    fn runs(&self, distro: &str) -> Result<bool, String> {
        Ok(self.list()?.iter().any(|d| d.running && d.name == distro))
    }
}

fn parse(output: &str) -> Docker {
    let info = section(output, "info").next().unwrap_or_default();
    let mut info = info.splitn(4, '|');
    let mut docker = Docker {
        version: info.next().unwrap_or_default().into(),
        cpus: info.next().and_then(|cpus| cpus.parse().ok()).unwrap_or(0),
        memory: info.next().and_then(|memory| memory.parse().ok()).unwrap_or(0),
        system: info.next().unwrap_or_default().into(),
        containers: objects(section(output, "containers")).map(|value| container(&value)).collect(),
        networks: objects(section(output, "networks"))
            .map(|value| Network {
                name: text(&value, "Name"),
                driver: text(&value, "Driver"),
                scope: text(&value, "Scope"),
            })
            .collect(),
    };
    for value in objects(section(output, "stats")) {
        let id = text(&value, "ID");
        if let Some(container) = docker.containers.iter_mut().find(|container| container.running && container.id == id)
        {
            container.stats = Some(Stats {
                cpu_percent: text(&value, "CPUPerc").trim_end_matches('%').parse().unwrap_or(0.0),
                // "628KiB / 15.71GiB": what it uses, and what it may use.
                memory: size(&value, "MemUsage").unwrap_or(0),
                network: text(&value, "NetIO"),
                disk: text(&value, "BlockIO"),
                processes: number(&value, "PIDs"),
            });
        }
    }
    docker.containers.sort_by_key(|container| (!container.running, container.name.to_lowercase()));
    docker.networks.sort_by_key(|network| network.name.to_lowercase());
    docker
}

fn container(value: &Value) -> Container {
    let status = text(value, "Status");
    let labels = text(value, "Labels");
    // A value can have commas as well, but none of these two has.
    let label = |name: &str| {
        let mut parts = labels.split(',').filter_map(|part| part.strip_prefix("com.docker.compose."));
        parts.find_map(|part| part.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default().to_string()
    };
    Container {
        id: text(value, "ID"),
        name: text(value, "Names"),
        image: text(value, "Image"),
        command: text(value, "Command").trim_matches('"').into(),
        // Older versions have no state of their own. A paused one is up too.
        running: status.starts_with("Up "),
        status,
        ports: text(value, "Ports"),
        networks: text(value, "Networks"),
        mounts: text(value, "Mounts").split(',').filter(|mount| !mount.is_empty()).map(String::from).collect(),
        project: label("project"),
        service: label("service"),
        stats: None,
    }
}

fn image(value: &Value) -> Image {
    let (repository, tag) = (text(value, "Repository"), text(value, "Tag"));
    let id = text(value, "ID");
    let short: String = id.trim_start_matches("sha256:").chars().take(12).collect();
    Image {
        id,
        name: match (repository.as_str(), tag.as_str()) {
            ("<none>", _) => format!("(no name) {short}"),
            (_, "<none>") => repository,
            _ => format!("{repository}:{tag}"),
        },
        size: size(value, "Size"),
        containers: text(value, "Containers").parse().ok(),
        created: text(value, "CreatedSince"),
    }
}

/// A container, if it uses the thing.
fn user(container: &Value, thing: Thing, id: &str) -> Option<User> {
    let place = match thing {
        Thing::Image => (container["Image"] == id).then(String::new)?,
        Thing::Volume => {
            let mounts = container["Mounts"].as_array()?.iter().filter(|mount| mount["Name"] == id);
            let places: Vec<String> = mounts.map(mounted).collect();
            (!places.is_empty()).then(|| places.join(", "))?
        }
        Thing::Network => container["Networks"].get(id).map(|network| text(network, "IPAddress"))?,
        Thing::Container | Thing::BuildCache => return None,
    };
    let service = match (label(container, "service"), label(container, "project")) {
        (_, project) if project.is_empty() => String::new(),
        (service, project) if service.is_empty() => format!("project {project}"),
        (service, project) => format!("service {service} of project {project}"),
    };
    Some(User {
        id: text(container, "Id"),
        name: text(container, "Name").trim_start_matches('/').into(),
        state: text(&container["State"], "Status"),
        place: joined([place, service], ", "),
    })
}

fn facts(value: &Value, thing: Thing) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    let mut add = |title: &str, value: String| {
        if !value.is_empty() {
            facts.push((title.to_string(), value));
        }
    };
    match thing {
        Thing::Container => {
            let (state, config) = (&value["State"], &value["Config"]);
            let mut now = text(state, "Status");
            if now == "exited" || state["ExitCode"].as_i64().is_some_and(|code| code != 0) {
                now += &format!(", exit code {}", state["ExitCode"]);
            }
            if state["OOMKilled"] == true {
                now += ", as it ran out of memory";
            }
            add("State", joined([now, text(state, "Error")], ": "));
            add("Health", text(&state["Health"], "Status"));
            let service = label(config, "service");
            let service = if service.is_empty() { service } else { format!("service {service}") };
            let folder = label(config, "project.working_dir");
            let folder = if folder.is_empty() { folder } else { format!("in {folder}") };
            add("Project", joined([label(config, "project"), service, folder], ", "));
            add("Image", text(config, "Image"));
            add("Command", joined([text(value, "Path"), words(&value["Args"])], " "));
            let mounts = |is_volume: bool| {
                let all = value["Mounts"].as_array().into_iter().flatten();
                let some = all.filter(|mount| (mount["Type"] == "volume") == is_volume);
                let source = |mount: &Value| text(mount, if is_volume { "Name" } else { "Source" });
                joined(some.map(|mount| joined([source(mount), mounted(mount)], " ")), "\n")
            };
            add("Volumes", mounts(true));
            add("Folders", mounts(false));
            let networks = value["NetworkSettings"]["Networks"].as_object().into_iter().flatten();
            add(
                "Networks",
                joined(networks.map(|(name, network)| joined([name.clone(), text(network, "IPAddress")], ", ")), "\n"),
            );
            let ports = value["NetworkSettings"]["Ports"].as_object().into_iter().flatten();
            let ports = ports.flat_map(|(port, hosts)| match hosts.as_array() {
                Some(hosts) => hosts
                    .iter()
                    .map(|host| format!("{} to {port}", joined([text(host, "HostIp"), text(host, "HostPort")], ":")))
                    .collect(),
                None => vec![format!("{port}, only inside Docker")],
            });
            add("Ports", joined(ports, "\n"));
            add("Restarts", text(&value["HostConfig"]["RestartPolicy"], "Name"));
            add("Created", time(value, "Created"));
            add("Started", time(state, "StartedAt"));
            add("Ended", time(state, "FinishedAt"));
            add("ID", text(value, "Id"));
        }
        Thing::Image => {
            let config = &value["Config"];
            add("Names", list(&value["RepoTags"], "\n"));
            add("Command", joined([words(&config["Entrypoint"]), words(&config["Cmd"])], " "));
            let ports = config["ExposedPorts"].as_object().into_iter().flatten();
            add("Ports", joined(ports.map(|(port, _)| port.clone()), ", "));
            add("System", joined([text(value, "Os"), text(value, "Architecture")], "/"));
            add("Created", time(value, "Created"));
            add("ID", text(value, "Id"));
        }
        Thing::Volume => {
            add("Project", label(value, "project"));
            add("Folder", text(value, "Mountpoint"));
            add("Driver", text(value, "Driver"));
            add("Created", time(value, "CreatedAt"));
        }
        Thing::Network => {
            add("Project", label(value, "project"));
            add("Driver", text(value, "Driver"));
            let ranges = value["IPAM"]["Config"].as_array().into_iter().flatten().map(|range| {
                let gateway = text(range, "Gateway");
                let gateway = if gateway.is_empty() { gateway } else { format!("gateway {gateway}") };
                joined([text(range, "Subnet"), gateway], ", ")
            });
            add("Addresses", joined(ranges, "\n"));
            add("Internet", if value["Internal"] == true { "No, it is internal".into() } else { String::new() });
            add("Created", time(value, "Created"));
            add("ID", text(value, "Id"));
        }
        Thing::BuildCache => {}
    }
    facts
}

/// Where a volume or folder is inside a container.
fn mounted(mount: &Value) -> String {
    let place = format!("at {}", text(mount, "Destination"));
    if mount["RW"] == false { place + ", read only" } else { place }
}

/// What Docker Compose noted about a thing.
fn label(value: &Value, name: &str) -> String {
    text(&value["Labels"], &format!("com.docker.compose.{name}"))
}

fn words(value: &Value) -> String {
    list(value, " ")
}

fn list(value: &Value, between: &str) -> String {
    let texts = value.as_array().into_iter().flatten();
    joined(texts.map(|text| text.as_str().unwrap_or_default().to_string()), between)
}

/// Those that are not empty.
fn joined(parts: impl IntoIterator<Item = String>, between: &str) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(between)
}

/// "2026-12-29T11:44:07.6Z" to the minute. Docker writes the year 1 for never.
fn time(value: &Value, name: &str) -> String {
    let time = text(value, name);
    match (time.get(..10), time.get(11..16)) {
        (Some(day), Some(minute)) if !time.starts_with("0001-") => {
            let zone = if time.ends_with('Z') { " UTC" } else { "" };
            format!("{day} {minute}{zone}")
        }
        _ => String::new(),
    }
}

/// The lines between "--- name ---" and the next such line.
fn section<'a>(output: &'a str, name: &str) -> impl Iterator<Item = &'a str> + use<'a> {
    let title = format!("--- {name} ---");
    output.lines().skip_while(move |line| *line != title).skip(1).take_while(|line| !line.starts_with("--- "))
}

fn objects<'a>(lines: impl Iterator<Item = &'a str>) -> impl Iterator<Item = Value> {
    lines.filter_map(|line| serde_json::from_str(line).ok())
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().into()
}

fn number(value: &Value, name: &str) -> u32 {
    text(value, name).parse().unwrap_or(0)
}

/// The bytes of a text that begins with a size, such as "3.79MB", "628KiB / 15.71GiB" or "1.5GB (40%)".
fn size(value: &Value, name: &str) -> Option<u64> {
    let text = text(value, name);
    let word = text.split_whitespace().next()?;
    let (number, unit) = word.split_at(word.find(|c: char| c.is_ascii_alphabetic())?);
    let base: f64 = if unit.ends_with("iB") { 1024.0 } else { 1000.0 };
    let power = "BKMGTP".find(unit.chars().next()?.to_ascii_uppercase())?;
    Some((number.parse::<f64>().ok()? * base.powi(power as i32)).round() as u64)
}
