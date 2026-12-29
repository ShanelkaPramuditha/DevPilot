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
#[derive(Clone, Copy, PartialEq)]
pub enum Thing {
    Container,
    Image,
    Volume,
    Network,
    /// As a whole.
    BuildCache,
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
}

impl Docker {
    /// Whether no container has it, not even a stopped one, and it is not one of Docker's own.
    pub fn is_unused(&self, network: &Network) -> bool {
        const OWN: [&str; 5] = ["bridge", "host", "none", "docker_gwbridge", "ingress"];
        let has_it = |container: &Container| container.networks.split(',').any(|name| name == network.name);
        network.scope == "local" && !OWN.contains(&network.name.as_str()) && !self.containers.iter().any(has_it)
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

    /// The names of the containers that have a volume.
    pub fn users_of(&self, volume: &str) -> Vec<&str> {
        let users = self.containers.iter().filter(|c| c.mounts.iter().any(|mount| mount == volume));
        users.map(|container| container.name.as_str()).collect()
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
        let kind = match thing {
            Thing::Container => "container",
            Thing::Image => "image",
            Thing::Volume => "volume",
            Thing::Network => "network",
            Thing::BuildCache => "builder",
        };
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
