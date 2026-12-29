//! Cleaning up inside a distribution. Its own files are cleaned as root, those in the home folder as
//! the user they belong to.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Cleaned, DOWNLOADS, Found, Kind, WORTH_SHOWING};
use crate::core::progress::{Progress, part};
use crate::docker::FIND;
use crate::wsl::Wsl;

static SYSTEM: &[Kind] = &[
    Kind {
        id: "packages",
        title: "Package downloads",
        detail: "Installed already; downloaded again if needed",
        about: "Installed programs stay as they are. Going back to an older version of one needs its download again.",
        safe: true,
    },
    Kind {
        id: "logs",
        title: "Old logs",
        detail: "Closed log files older than a week",
        about: "After this you cannot look up what happened earlier than about a week ago. The logs in use are kept.",
        safe: true,
    },
    Kind {
        id: "docker-images",
        title: "Unused Docker images",
        detail: "Images without a container; volumes are never touched",
        about: "All images without a container are deleted. One that you built or loaded yourself and did not push anywhere is gone for good. Containers and volumes are kept.",
        safe: false,
    },
    Kind {
        id: "docker-cache",
        title: "Docker build cache",
        detail: "The next builds take longer",
        about: "The next builds start from the beginning, which can take long and downloads a lot. Images, containers and volumes are kept.",
        safe: false,
    },
];

static USER: &[Kind] = &[
    Kind { id: "npm", title: "npm cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "yarn", title: "Yarn cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "pip", title: "pip cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "uv", title: "uv cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "cargo", title: "Cargo packages", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind {
        id: "go-build",
        title: "Go build cache",
        detail: "The next builds take longer",
        about: "Go makes these again. Your code and your programs are not in here.",
        safe: true,
    },
    Kind { id: "go-modules", title: "Go modules", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "gradle", title: "Gradle caches", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "nuget", title: "NuGet packages", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind {
        id: "composer",
        title: "Composer cache",
        detail: "Downloaded again if needed",
        about: DOWNLOADS,
        safe: true,
    },
    Kind {
        id: "huggingface",
        title: "Hugging Face models",
        detail: "Large downloads that programs may still use",
        about: "Programs that use these models and datasets have to download them again, which can take hours. One that is no longer offered, or that you put there yourself, is gone for good. Your login is kept.",
        safe: false,
    },
    Kind {
        id: "trash",
        title: "Trash",
        detail: "Files you deleted in a Linux file manager",
        about: "Files you deleted in Linux cannot be restored after this. Look through the largest ones first.",
        safe: false,
    },
];

/// $1 is "measure" or "clean", the others are what to look at. Prints "found <id> <kilobytes>",
/// "docker <type>|<size>" and "failed <id> <why>", after "now <id>". What is found is also listed: "folder <id> <path>" is
/// emptied, "item <id> <kilobytes> <path>" is one of the largest things in it, and "image <size>|<name>"
/// is an unused Docker image.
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
    trash) printf '%s/.local/share/Trash/%s\n' "$HOME" files "$HOME" info "$HOME" expunged ;;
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
# Lines of du that begin with the kilobytes, the largest first.
items() {
    sort -rn | head -n 11 | while IFS='	' read -r size path; do
        if [ "$path" = "$2" ]; then echo "found $1 $size"; else printf '%s\n' "item $1 $size $path"; fi
    done
}
images() {
    used=$(timeout 30 docker ps -aq --no-trunc | while read -r id; do timeout 30 docker inspect --format '{{.Image}}' "$id"; done)
    timeout 30 docker image ls --no-trunc --format '{{.ID}} {{.Size}}|{{.Repository}}:{{.Tag}}' | while read -r id image; do
        case "$used" in *"$id"*) ;; *) printf '%s\n' "image $image" ;; esac
    done
}
measure() {
    case $1 in
    docker-images) if has_docker; then
        timeout 30 docker system df --format 'docker {{.Type}}|{{.Reclaimable}}'
        images
    fi ;;
    docker-cache) ;;
    logs)
        echo "found logs $(old_logs du -k | awk '{ sum += $1 } END { print sum + 0 }')"
        old_logs du -k | items logs ;;
    *)
        echo "found $1 0"
        folders "$1" | while IFS= read -r folder; do
            printf '%s\n' "folder $1 $folder"
            du -akx -d 1 "$folder" | items "$1" "$folder"
        done ;;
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
    echo "now $id"
    if [ "$task" = clean ]; then
        error=$(clean "$id" 2>&1 >/dev/null) || echo "failed $id $(printf '%s' "$error" | tail -n 1)"
    else
        measure "$id"
    fi
done
exit 0
"#;

/// How the lines begin that the script writes for `parse` and `run`.
const REPORTS: [&str; 7] = ["now ", "found ", "folder ", "item ", "docker ", "image ", "failed "];

/// The script reads nothing from the pipe it comes from.
pub fn script() -> String {
    format!("{{\n{FIND}{SCRIPT}\n}} </dev/null\n")
}

/// Everything the script can look at, for root and for the user.
pub fn kinds() -> [&'static [Kind]; 2] {
    [SYSTEM, USER]
}

/// Finds what can be cleaned up, the largest first. This starts the distribution.
pub fn find(wsl: &Wsl, distro: &str, progress: &Progress) -> Result<Vec<Found>, String> {
    let mut found = Vec::new();
    let total = SYSTEM.len() + USER.len();
    let looked = AtomicUsize::new(0);
    let on_kind = |kind: &Kind| {
        let before = looked.fetch_add(1, Ordering::Relaxed);
        progress.set(format!("Looking at: {}", kind.title), part(before as u64, total as u64));
    };
    for kinds in kinds() {
        found.extend(measure(wsl, distro, kinds, &on_kind)?);
    }
    found.retain(|found| found.bytes >= WORTH_SHOWING);
    found.sort_by_key(|found| std::cmp::Reverse(found.bytes));
    Ok(found)
}

fn measure(
    wsl: &Wsl,
    distro: &str,
    kinds: &'static [Kind],
    on_kind: &(dyn Fn(&Kind) + Sync),
) -> Result<Vec<Found>, String> {
    let output = run(wsl, distro, kinds, "measure", kinds.iter().map(|kind| kind.id), on_kind)?;
    Ok(parse(&output, kinds))
}

fn run<'a>(
    wsl: &Wsl,
    distro: &str,
    kinds: &[Kind],
    task: &'a str,
    ids: impl Iterator<Item = &'a str>,
    on_kind: &(dyn Fn(&Kind) + Sync),
) -> Result<String, String> {
    let args: Vec<&str> = std::iter::once(task).chain(ids).collect();
    // The script says which kind it comes to.
    let on_line = |line: &str| {
        let id = line.strip_prefix("now ");
        if let Some(kind) = id.and_then(|id| kinds.iter().find(|kind| kind.id == id)) {
            on_kind(kind);
        }
    };
    wsl.long_script(distro, kinds.as_ptr() == SYSTEM.as_ptr(), &script(), &args, &on_line).map_err(|error| {
        // What the script reported before it failed is not for the user.
        let is_report = |line: &&str| REPORTS.iter().any(|word| line.starts_with(word));
        let error: Vec<&str> = error.lines().filter(|line| !is_report(line)).collect();
        if error.is_empty() { format!("The cleanup of {distro} stopped before it was done.") } else { error.join("\n") }
    })
}

/// Deletes what was found and measures again how much that freed.
pub fn clean(wsl: &Wsl, distro: &str, chosen: &[Found], progress: &Progress) -> Result<Cleaned, String> {
    let mut cleaned = Cleaned::default();
    let total = chosen.iter().map(|found| found.bytes).sum();
    let mut before = 0;
    for kinds in kinds() {
        let chosen: Vec<&Found> = chosen.iter().filter(|c| kinds.iter().any(|kind| kind.id == c.kind.id)).collect();
        if chosen.is_empty() {
            continue;
        }
        let on_kind = |kind: &Kind| {
            let earlier = chosen.iter().take_while(|found| found.kind.id != kind.id);
            let done = before + earlier.map(|found| found.bytes).sum::<u64>();
            progress.set(format!("Deleting: {}", kind.title), part(done, total));
        };
        let output = run(wsl, distro, kinds, "clean", chosen.iter().map(|found| found.kind.id), &on_kind)?;
        before += chosen.iter().map(|found| found.bytes).sum::<u64>();
        progress.set("Checking how much was freed", part(before, total));
        for line in output.lines().filter_map(|line| line.strip_prefix("failed ")) {
            let (id, why) = line.split_once(' ').unwrap_or((line, ""));
            let title = kinds.iter().find(|kind| kind.id == id).map_or(id, |kind| kind.title);
            cleaned.problems.push(format!("{title}: {why}"));
        }
        let left = measure(wsl, distro, kinds, &|_| {})?;
        for before in chosen {
            let after = left.iter().find(|after| after.kind.id == before.kind.id).map_or(0, |after| after.bytes);
            cleaned.freed += before.bytes.saturating_sub(after);
        }
    }
    Ok(cleaned)
}

/// Reads what the script measured.
pub fn parse(output: &str, kinds: &'static [Kind]) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for line in output.lines() {
        // A line that is not understood says nothing.
        let _ = parse_line(line, kinds, &mut all);
    }
    all.iter_mut().for_each(Found::sort);
    all
}

/// What was found of a kind so far.
fn found_in<'a>(all: &'a mut Vec<Found>, kinds: &'static [Kind], id: &str) -> Option<&'a mut Found> {
    let kind = kinds.iter().find(|kind| kind.id == id)?;
    let index = all.iter().position(|found| found.kind.id == id).unwrap_or_else(|| {
        all.push(Found::new(kind));
        all.len() - 1
    });
    all.get_mut(index)
}

fn parse_line(line: &str, kinds: &'static [Kind], all: &mut Vec<Found>) -> Option<()> {
    let kilobytes = |text: &str| Some(text.trim().parse::<u64>().ok()? * 1024);
    let (what, rest) = line.split_once(' ')?;
    match what {
        "docker" => {
            let (what, size) = rest.split_once('|')?;
            let id = match what {
                "Images" => "docker-images",
                "Build Cache" => "docker-cache",
                _ => return None,
            };
            found_in(all, kinds, id)?.bytes += docker_size(size)?;
        }
        "image" => {
            let (size, name) = rest.split_once('|')?;
            found_in(all, kinds, "docker-images")?.largest.push((name.into(), docker_size(size)?));
        }
        "found" => {
            let (id, size) = rest.split_once(' ')?;
            found_in(all, kinds, id)?.bytes += kilobytes(size)?;
        }
        "folder" => {
            let (id, path) = rest.split_once(' ')?;
            found_in(all, kinds, id)?.folders.push(path.into());
        }
        "item" => {
            let (id, rest) = rest.split_once(' ')?;
            let (size, path) = rest.split_once(' ')?;
            found_in(all, kinds, id)?.largest.push((path.into(), kilobytes(size)?));
        }
        _ => {}
    }
    Some(())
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
