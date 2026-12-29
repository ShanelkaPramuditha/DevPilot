//! Cleaning up inside a distribution. Its own files are cleaned as root, those in the home folder as
//! the user they belong to.

use super::{Cleaned, Found, Kind, WORTH_SHOWING};
use crate::wsl::Wsl;

static SYSTEM: &[Kind] = &[
    Kind {
        id: "packages",
        title: "Package downloads",
        detail: "Installed already; downloaded again if needed",
        safe: true,
    },
    Kind { id: "logs", title: "Old logs", detail: "Closed log files older than a week", safe: true },
    Kind {
        id: "docker-images",
        title: "Unused Docker images",
        detail: "Images without a container; volumes are never touched",
        safe: false,
    },
    Kind { id: "docker-cache", title: "Docker build cache", detail: "The next builds take longer", safe: false },
];

static USER: &[Kind] = &[
    Kind { id: "npm", title: "npm cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "yarn", title: "Yarn cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "pip", title: "pip cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "uv", title: "uv cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "cargo", title: "Cargo packages", detail: "Downloaded again if needed", safe: true },
    Kind { id: "go-build", title: "Go build cache", detail: "The next builds take longer", safe: true },
    Kind { id: "go-modules", title: "Go modules", detail: "Downloaded again if needed", safe: true },
    Kind { id: "gradle", title: "Gradle caches", detail: "Downloaded again if needed", safe: true },
    Kind { id: "nuget", title: "NuGet packages", detail: "Downloaded again if needed", safe: true },
    Kind { id: "composer", title: "Composer cache", detail: "Downloaded again if needed", safe: true },
    Kind {
        id: "huggingface",
        title: "Hugging Face models",
        detail: "Large downloads that programs may still use",
        safe: false,
    },
    Kind { id: "trash", title: "Trash", detail: "Files you deleted in a Linux file manager", safe: false },
];

/// $1 is "measure" or "clean", the others are what to look at. Prints "found <id> <kilobytes>",
/// "docker <type>|<size>" and "failed <id> <why>".
const SCRIPT: &str = r#"
folders() {
    case $1 in
    packages)
        printf '%s\n' /var/cache/apt/archives /var/cache/dnf /var/cache/libdnf5 /var/cache/yum \
            /var/cache/pacman/pkg /var/cache/zypp/packages /var/cache/apk ;;
    npm) echo "$HOME/.npm/_cacache" ;;
    yarn) printf '%s\n' "$HOME/.cache/yarn" "$HOME/.yarn/berry/cache" ;;
    pip) echo "$HOME/.cache/pip" ;;
    uv) echo "$HOME/.cache/uv" ;;
    cargo) printf '%s\n' "$HOME/.cargo/registry/cache" "$HOME/.cargo/registry/src" ;;
    go-build) echo "$HOME/.cache/go-build" ;;
    go-modules) echo "$HOME/go/pkg/mod" ;;
    gradle) echo "$HOME/.gradle/caches" ;;
    nuget) echo "$HOME/.nuget/packages" ;;
    composer) echo "$HOME/.cache/composer" ;;
    # The login is stored next to these.
    huggingface) printf '%s/.cache/huggingface/%s\n' "$HOME" hub "$HOME" xet "$HOME" datasets ;;
    trash) echo "$HOME/.local/share/Trash" ;;
    esac | while IFS= read -r folder; do
        # A link may lead to files that are no cache.
        if [ -d "$folder" ] && [ ! -L "$folder" ]; then printf '%s\n' "$folder"; fi
    done
}
old_logs() {
    find /var/log -xdev -type f -mtime +7 \( -name '*.gz' -o -name '*.xz' -o -name '*.[0-9]' -o -name '*.old' \
        -o -path '/var/log/journal/*@*' \) -exec "$@" {} +
}
has_docker() {
    case "$(command -v docker)" in ''|/mnt/[a-z]/*|*/'Program Files'/*) return 1 ;; esac
    # Its data is in a disk of its own, not in this distribution.
    system=$(timeout 30 docker info --format '{{.OperatingSystem}}') && [ "$system" != 'Docker Desktop' ]
}
measure() {
    case $1 in
    docker-images) if has_docker; then timeout 30 docker system df --format 'docker {{.Type}}|{{.Reclaimable}}'; fi ;;
    docker-cache) ;;
    logs) echo "found logs $(old_logs du -k | awk '{ sum += $1 } END { print sum + 0 }')" ;;
    *) echo "found $1 $(folders "$1" | while IFS= read -r folder; do du -skx "$folder"; done |
        awk '{ sum += $1 } END { print sum + 0 }')" ;;
    esac 2>/dev/null
}
clean() {
    case $1 in
    docker-images) docker image prune --all --force ;;
    docker-cache) docker builder prune --all --force ;;
    logs) old_logs rm -f ;;
    packages)
        if command -v apt-get >/dev/null; then apt-get clean || return; fi
        folders packages | grep -v '^/var/cache/apt/' | {
            result=0
            while IFS= read -r folder; do find "$folder" -xdev -type f ! -name '*lock*' -delete || result=1; done
            exit $result
        } ;;
    *)
        folders "$1" | {
            result=0
            while IFS= read -r folder; do
                # Go makes the folders of its modules read-only.
                if [ "$1" = go-modules ]; then chmod -R u+w "$folder"; fi
                find "$folder" -xdev -mindepth 1 -delete || result=1
            done
            exit $result
        } ;;
    esac
}
task=$1
shift
for id; do
    if [ "$task" = clean ]; then
        error=$(clean "$id" 2>&1 >/dev/null) || echo "failed $id $(printf '%s' "$error" | tail -n 1)"
    else
        measure "$id"
    fi
done
exit 0
"#;

/// The script reads nothing from the pipe it comes from.
pub fn script() -> String {
    format!("{{\n{SCRIPT}\n}} </dev/null\n")
}

/// Everything the script can look at, for root and for the user.
pub fn kinds() -> [&'static [Kind]; 2] {
    [SYSTEM, USER]
}

/// Finds what can be cleaned up, the largest first. This starts the distribution.
pub fn find(wsl: &Wsl, distro: &str) -> Result<Vec<Found>, String> {
    let mut found = Vec::new();
    for kinds in kinds() {
        found.extend(measure(wsl, distro, kinds)?);
    }
    found.retain(|found| found.bytes >= WORTH_SHOWING);
    found.sort_by_key(|found| std::cmp::Reverse(found.bytes));
    Ok(found)
}

fn measure(wsl: &Wsl, distro: &str, kinds: &'static [Kind]) -> Result<Vec<Found>, String> {
    let output = run(wsl, distro, kinds, "measure", kinds.iter().map(|kind| kind.id))?;
    Ok(parse(&output, kinds))
}

fn run<'a>(
    wsl: &Wsl,
    distro: &str,
    kinds: &[Kind],
    task: &'a str,
    ids: impl Iterator<Item = &'a str>,
) -> Result<String, String> {
    let args: Vec<&str> = std::iter::once(task).chain(ids).collect();
    wsl.long_script(distro, kinds.as_ptr() == SYSTEM.as_ptr(), &script(), &args)
}

/// Deletes what was found and measures again how much that freed.
pub fn clean(wsl: &Wsl, distro: &str, chosen: &[Found]) -> Result<Cleaned, String> {
    let mut cleaned = Cleaned::default();
    for kinds in kinds() {
        let chosen: Vec<&Found> = chosen.iter().filter(|c| kinds.iter().any(|kind| kind.id == c.kind.id)).collect();
        if chosen.is_empty() {
            continue;
        }
        let output = run(wsl, distro, kinds, "clean", chosen.iter().map(|found| found.kind.id))?;
        for line in output.lines().filter_map(|line| line.strip_prefix("failed ")) {
            let (id, why) = line.split_once(' ').unwrap_or((line, ""));
            let title = kinds.iter().find(|kind| kind.id == id).map_or(id, |kind| kind.title);
            cleaned.problems.push(format!("{title}: {why}"));
        }
        let left = measure(wsl, distro, kinds)?;
        for before in chosen {
            let after = left.iter().find(|after| after.kind.id == before.kind.id).map_or(0, |after| after.bytes);
            cleaned.freed += before.bytes.saturating_sub(after);
        }
    }
    Ok(cleaned)
}

/// Reads what the script measured.
pub fn parse(output: &str, kinds: &'static [Kind]) -> Vec<Found> {
    let read = |line: &str| {
        let (id, bytes) = if let Some(docker) = line.strip_prefix("docker ") {
            let (what, size) = docker.split_once('|')?;
            let id = match what {
                "Images" => "docker-images",
                "Build Cache" => "docker-cache",
                _ => return None,
            };
            (id, docker_size(size)?)
        } else {
            let (id, size) = line.strip_prefix("found ")?.split_once(' ')?;
            (id, size.trim().parse::<u64>().ok()? * 1024)
        };
        Some(Found { kind: kinds.iter().find(|kind| kind.id == id)?, bytes })
    };
    output.lines().filter_map(read).collect()
}

/// "1.234GB (56%)", in units of 1000.
fn docker_size(text: &str) -> Option<u64> {
    let text = text.split_whitespace().next()?;
    let unit = text.find(|c: char| c.is_ascii_alphabetic())?;
    let factor = match &text[unit..] {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((text[..unit].parse::<f64>().ok()? * factor) as u64)
}
