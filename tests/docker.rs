//! What docker prints inside a distribution. The texts are from Docker 29.

mod support;

use devpilot::core::progress::Progress;
use devpilot::docker::{Docker, State, Thing};
use devpilot::wsl::Wsl;
use support::{failed, ok, wsl};

const LIST: &str = "  NAME STATE VERSION\n* Ubuntu Running 2\n  Debian Stopped 2\n";

const READY: &str = r#"--- info ---
29.10.2|4|16868573184|Ubuntu 24.04.5 LTS
--- containers ---
{"Command":"\"/bin/sh once\"","CreatedAt":"2026-12-29 09:56:35 +0000 UTC","HealthStatus":"none","ID":"3f6781ef","Image":"demo/app:1.0","Labels":"","LocalVolumes":"0","Mounts":"","Names":"job","Networks":"none","Platform":null,"Ports":"","RunningFor":"6 seconds ago","State":"exited","Status":"Exited (3) 2 seconds ago"}
{"Command":"\"/bin/sh\"","CreatedAt":"2026-12-29 09:56:35 +0000 UTC","HealthStatus":"none","ID":"f482b7ac","Image":"demo/app:1.0","Labels":"","LocalVolumes":"1","Mounts":"/home/dev/img,pgdata","Names":"web","Networks":"none","Platform":null,"Ports":"0.0.0.0:8080->80/tcp","RunningFor":"6 seconds ago","State":"running","Status":"Up 5 seconds"}
--- stats ---
{"BlockIO":"1.2MB / 0B","CPUPerc":"150.01%","Container":"f482b7ac","ID":"f482b7ac","MemPerc":"0.00%","MemUsage":"628KiB / 15.71GiB","Name":"web","NetIO":"1.2kB / 3MB","PIDs":"7"}
--- networks ---
{"CreatedAt":"2026-12-29 09:56:18.127204909 +0000 UTC","Driver":"host","ID":"05b2","IPv4":"true","IPv6":"false","Internal":"false","Labels":"","Name":"host","Scope":"local"}
"#;

const SIZES: &str = r#"{"Active":"1","Reclaimable":"1.5GB (40%)","Size":"3.786GB","TotalCount":"2","Type":"Images"}
{"Active":"1","Reclaimable":"0B","Size":"0B","TotalCount":"2","Type":"Containers"}
{"Active":"1","Reclaimable":"0B (0%)","Size":"5MB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"12.5kB","Size":"12.5kB","TotalCount":"3","Type":"Build Cache"}
{"Images":[{"Containers":"0","CreatedSince":"2 weeks ago","ID":"sha256:11","Repository":"<none>","SharedSize":"0B","Size":"3.79MB","Tag":"<none>","UniqueSize":"3.786MB"},{"Containers":"2","CreatedSince":"7 seconds ago","ID":"sha256:85","Repository":"demo/app","SharedSize":"0B","Size":"1.2GB","Tag":"1.0","UniqueSize":"1.2GB"}],"Containers":[],"Volumes":[{"Driver":"local","Links":"0","Name":"old","Scope":"local","Size":"0B"},{"Driver":"nfs","Links":"0","Name":"remote","Scope":"local","Size":"N/A"},{"Driver":"local","Links":"1","Name":"pgdata","Scope":"local","Size":"5MB"}],"BuildCache":[]}
"#;

/// WSL with a distribution in which every script answers with the same text.
fn docker(answer: &'static str) -> Wsl {
    wsl(move |args, _| if args[0] == "--list" { ok(LIST) } else { ok(answer) }).0
}

fn ready(answer: &'static str) -> Docker {
    match docker(answer).docker("Ubuntu").unwrap() {
        State::Ready(docker) => docker,
        _ => panic!("Docker runs"),
    }
}

#[test]
fn containers_have_their_live_figures() {
    let docker = ready(READY);
    assert_eq!((docker.version.as_str(), docker.cpus, docker.memory), ("29.10.2", 4, 16_868_573_184));
    assert_eq!(docker.networks[0].name, "host");

    // Those that run come first.
    let [web, job] = &docker.containers[..] else { panic!("two containers") };
    assert_eq!((web.name.as_str(), web.running, web.status.as_str()), ("web", true, "Up 5 seconds"));
    assert_eq!((web.ports.as_str(), web.command.as_str()), ("0.0.0.0:8080->80/tcp", "/bin/sh"));
    let stats = web.stats.as_ref().unwrap();
    assert_eq!((stats.cpu_percent, stats.memory, stats.processes), (150.01, 628 * 1024, 7));
    assert_eq!((stats.network.as_str(), stats.disk.as_str()), ("1.2kB / 3MB", "1.2MB / 0B"));

    assert_eq!((job.name.as_str(), job.running, job.status.as_str()), ("job", false, "Exited (3) 2 seconds ago"));
    assert!(job.stats.is_none());

    // 150% of one core is a part of all four.
    assert_eq!(docker.cpu_percent(), 150.01 / 4.0);
    assert_eq!(docker.memory_used(), 628 * 1024);
    assert_eq!(docker.users_of_volume("pgdata")[0].name, "web");
}

#[test]
fn sizes_are_read_with_the_largest_first() {
    let sizes = docker(SIZES).docker_sizes("Ubuntu").unwrap();
    let images = &sizes.kinds[0];
    assert_eq!((images.name.as_str(), images.count, images.active), ("Images", 2, 1));
    assert_eq!((images.size, images.reclaimable), (3_786_000_000, 1_500_000_000));
    assert_eq!(sizes.kinds[2].name, "Volumes");
    assert_eq!(sizes.kinds[3].size, 12_500);
    assert_eq!(sizes.total(), 3_786_000_000 + 5_000_000 + 12_500);

    let images: Vec<_> = sizes.images.iter().map(|i| (i.name.as_str(), i.size, i.containers)).collect();
    assert_eq!(images, [("demo/app:1.0", Some(1_200_000_000), Some(2)), ("(no name) 11", Some(3_790_000), Some(0))]);
    assert_eq!(sizes.images[1].id, "sha256:11");
    let volumes: Vec<_> = sizes.volumes.iter().map(|v| (v.name.as_str(), v.size)).collect();
    assert_eq!(volumes, [("pgdata", Some(5_000_000)), ("old", Some(0)), ("remote", None)]);
}

#[test]
fn it_says_why_there_is_nothing_to_show() {
    assert!(matches!(docker("--- missing ---\n").docker("Ubuntu"), Ok(State::Missing)));
    // Only as a line of its own.
    let text = "--- info ---\n29|4|1|x\n--- containers ---\n{\"Command\":\"echo --- missing ---\",\"Names\":\"a\"}\n";
    assert!(matches!(docker(text).docker("Ubuntu"), Ok(State::Ready(_))));
    let down = "--- down ---\nCannot connect to the Docker daemon at unix:///var/run/docker.sock.\n";
    let Ok(State::Down(why)) = docker(down).docker("Ubuntu") else { panic!("it is down") };
    assert_eq!(why, "Cannot connect to the Docker daemon at unix:///var/run/docker.sock.");
}

#[test]
fn a_stopped_distribution_is_not_started() {
    let (wsl, calls) = wsl(|_, _| ok(LIST));
    assert!(matches!(wsl.docker("Debian"), Ok(State::Stopped)));
    assert_eq!(wsl.docker_sizes("Debian").err().unwrap(), "Debian is stopped.");
    assert_eq!(wsl.docker_logs("Debian", "f482b7ac").unwrap_err(), "Debian is stopped.");
    assert!(calls.lock().unwrap().iter().all(|call| call.starts_with("--list")));
}

#[test]
fn logs_are_plain_lines() {
    let log = "warn 4\n\u{1b}[32mline\u{1b}[0m 5\r\n\u{1b}]0;title\u{7}10%\r100%\n\n";
    assert_eq!(docker(log).docker_logs("Ubuntu", "f482b7ac").unwrap(), ["warn 4", "line 5", "100%", ""]);

    let gone =
        wsl(
            |args, _| {
                if args[0] == "--list" {
                    ok(LIST)
                } else {
                    failed("Error response from daemon: No such container: nope")
                }
            },
        );
    assert!(gone.0.docker_logs("Ubuntu", "nope").unwrap_err().contains("No such container"));
}

#[test]
fn only_what_nothing_uses_can_be_removed() {
    let container = |name: &str, status: &str, network: &str| {
        format!("{{\"ID\":\"{name}\",\"Names\":\"{name}\",\"Status\":\"{status}\",\"Networks\":\"{network}\"}}\n")
    };
    let network = |name: &str, scope: &str| {
        format!("{{\"ID\":\"{name}\",\"Name\":\"{name}\",\"Driver\":\"bridge\",\"Scope\":\"{scope}\"}}\n")
    };
    let answer = [
        "--- info ---\n29|4|1|x\n--- containers ---\n".into(),
        container("runs", "Up 5 minutes", "front,back"),
        container("paused", "Up 5 minutes (Paused)", "bridge"),
        container("restarts", "Restarting (1) 5 seconds ago", "bridge"),
        container("ended", "Exited (0) 2 days ago", "stopped_net"),
        container("new", "Created", "bridge"),
        "--- networks ---\n".into(),
        ["bridge", "host", "none", "back", "stopped_net", "old_net"].map(|name| network(name, "local")).concat(),
        network("cluster", "swarm"),
    ]
    .concat();
    let docker = ready(answer.leak());
    // Not "-0%".
    assert!(docker.cpu_percent().is_sign_positive());
    let ended: Vec<_> = docker.containers.iter().filter(|c| c.has_ended()).map(|c| c.name.as_str()).collect();
    assert_eq!(ended, ["ended", "new"]);
    let unused: Vec<_> = docker.networks.iter().filter(|n| docker.is_unused(n)).map(|n| n.name.as_str()).collect();
    assert_eq!(unused, ["old_net"]);
}

#[test]
fn chosen_things_are_removed_one_by_one() {
    let (wsl, calls) = wsl(|args, _| match args[0] {
        "--list" => ok(LIST),
        _ => ok("now old\nremoved old\nnow used\nfailed used Error response from daemon: volume is in use - [f482]\n"),
    });
    let names = ["old".to_string(), "used".to_string()];
    let removed = wsl.docker_remove("Ubuntu", Thing::Volume, &names, &Progress::default()).unwrap();
    assert_eq!(removed.gone, ["old"]);
    let why = "Error response from daemon: volume is in use - [f482]";
    assert_eq!(removed.problems, [("used".to_string(), why.to_string())]);
    assert!(calls.lock().unwrap().iter().any(|call| call.ends_with("sh -s -- volume old used")));

    assert!(wsl.docker_remove("Debian", Thing::Volume, &names, &Progress::default()).is_err());
}

/// The script runs for real, with a program in place of Docker.
#[cfg(unix)]
#[test]
fn nothing_is_removed_by_force() {
    let folder = std::env::temp_dir().join(format!("devpilot-docker-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let program = r#"#!/bin/sh
case "$*" in
ps*=busy) echo f482; exit ;;
ps*) exit ;;
"image inspect"*two) echo 'app:1 app:2 '; exit ;;
"image inspect"*) echo; exit ;;
esac
echo "$*" >>"$0.log"
if [ "$3" = used ]; then printf 'in use\nby web\n' >&2; exit 1; fi
"#;
    std::fs::write(folder.join("docker"), program).unwrap();
    std::fs::set_permissions(folder.join("docker"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = folder.display().to_string();
    let (wsl, _) = wsl(move |args, stdin| {
        if args[0] == "--list" {
            return ok(LIST);
        }
        let start = args.iter().position(|arg| *arg == "-s").unwrap();
        let script = format!("PATH={path}:$PATH\n{stdin}");
        devpilot::process::run("sh".as_ref(), &args[start..], Some(&script), None).unwrap()
    });
    let names = ["used".to_string(), "old".to_string()];
    let removed = wsl.docker_remove("Ubuntu", Thing::Volume, &names, &Progress::default()).unwrap();
    assert_eq!(
        (removed.gone, removed.problems),
        (vec!["old".to_string()], vec![("used".to_string(), "in use by web".to_string())])
    );
    // An image goes with all its names, but keeps them while a container has it.
    let images = ["busy".to_string(), "two".to_string(), "nameless".to_string()];
    let removed = wsl.docker_remove("Ubuntu", Thing::Image, &images, &Progress::default()).unwrap();
    assert_eq!(removed.gone, ["two", "nameless"]);
    let why = "A container uses it, or an image made from it.";
    assert_eq!(removed.problems, [("busy".to_string(), why.to_string())]);
    wsl.docker_remove("Ubuntu", Thing::BuildCache, &[], &Progress::default()).unwrap();
    let log = std::fs::read_to_string(folder.join("docker.log")).unwrap();
    assert_eq!(
        log,
        "volume rm used\nvolume rm old\nimage rm app:1 app:2\nimage rm nameless\nbuilder prune --all --force\n"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

const USERS: &str = r#"--- containers ---
{"Id":"f482b7ac","Name":"/shop-db-1","Image":"sha256:85","State":{"Status":"running","ExitCode":0},"Mounts":[{"Type":"bind","Source":"/srv","Destination":"/host","RW":false},{"Type":"volume","Name":"shop_data","Source":"/var/lib/docker/volumes/shop_data/_data","Destination":"/var/lib/data","RW":true}],"Networks":{"shop_default":{"IPAddress":"172.18.0.2"}},"Labels":{"com.docker.compose.project":"shop","com.docker.compose.service":"db"}}
{"Id":"3f6781ef","Name":"/job","Image":"sha256:11","State":{"Status":"exited","ExitCode":3},"Mounts":[],"Networks":{"none":{"IPAddress":""}},"Labels":null}
"#;

/// The name of a container, its state, and where it has the thing.
type User = (String, String, String);

/// What Docker says about one thing, before the containers.
fn details(thing: Thing, id: &str, inspected: &str) -> (Vec<(String, String)>, Vec<User>) {
    let answer = format!("{inspected}\n{}", if thing == Thing::Container { "" } else { USERS });
    let details = docker(answer.leak()).docker_details("Ubuntu", thing, id).unwrap();
    let users = details.users.into_iter().map(|user| (user.name, user.state, user.place)).collect();
    (details.facts, users)
}

fn fact<'a>(facts: &'a [(String, String)], title: &str) -> &'a str {
    facts.iter().find(|(name, _)| name == title).map_or("nothing", |(_, value)| value)
}

#[test]
fn a_container_says_where_it_belongs_and_what_it_uses() {
    let inspected = r#"{"Id":"9dc8933505a6","Created":"2026-12-29T11:44:07.60970019Z","Path":"/nothing","Args":["--flag"],"State":{"Status":"exited","Running":false,"ExitCode":127,"Error":"no such file","StartedAt":"2026-12-29T11:45:00Z","FinishedAt":"0001-01-01T00:00:00Z"},"Image":"sha256:85","Name":"/shop-db-1","HostConfig":{"RestartPolicy":{"Name":"unless-stopped"},"PortBindings":{}},"Mounts":[{"Type":"bind","Source":"/tmp","Destination":"/host","RW":false},{"Type":"volume","Name":"shop_data","Source":"/x","Destination":"/var/lib/data","RW":true}],"NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"0.0.0.0","HostPort":"8080"}],"443/tcp":null},"Networks":{"shop_default":{"IPAddress":"172.18.0.2"},"none":{"IPAddress":""}}},"Config":{"Env":["PASSWORD=secret"],"Image":"demo/app:1.0","Labels":{"com.docker.compose.project":"shop","com.docker.compose.project.working_dir":"/home/dev/shop","com.docker.compose.service":"db"}}}"#;
    let (facts, users) = details(Thing::Container, "9dc8933505a6", inspected);
    assert_eq!(fact(&facts, "State"), "exited, exit code 127: no such file");
    assert_eq!(fact(&facts, "Project"), "shop, service db, in /home/dev/shop");
    assert_eq!(fact(&facts, "Image"), "demo/app:1.0");
    assert_eq!(fact(&facts, "Command"), "/nothing --flag");
    assert_eq!(fact(&facts, "Volumes"), "shop_data at /var/lib/data");
    assert_eq!(fact(&facts, "Folders"), "/tmp at /host, read only");
    assert_eq!(fact(&facts, "Networks"), "shop_default, 172.18.0.2\nnone");
    assert_eq!(fact(&facts, "Ports"), "0.0.0.0:8080 to 80/tcp\n443/tcp, only inside Docker");
    assert_eq!(fact(&facts, "Restarts"), "unless-stopped");
    assert_eq!(fact(&facts, "Started"), "2026-12-29 11:45 UTC");
    assert_eq!(fact(&facts, "Ended"), "nothing");
    assert!(users.is_empty());
    // It can hold passwords.
    assert!(!facts.iter().any(|(_, value)| value.contains("secret")));
}

#[test]
fn images_volumes_and_networks_say_which_containers_use_them() {
    let image = r#"{"Id":"sha256:85","RepoTags":["demo/app:1.0","demo/app:2.0"],"Created":"2026-12-29T10:58:18.024484236Z","Config":{"Cmd":["serve"],"Entrypoint":["/app"],"ExposedPorts":{"80/tcp":{}}},"Architecture":"amd64","Os":"linux","Size":3785704}"#;
    let (facts, users) = details(Thing::Image, "sha256:85", image);
    assert_eq!(fact(&facts, "Names"), "demo/app:1.0\ndemo/app:2.0");
    assert_eq!((fact(&facts, "Command"), fact(&facts, "System")), ("/app serve", "linux/amd64"));
    let shop = |place: &str| [("shop-db-1".to_string(), "running".to_string(), place.to_string())];
    assert_eq!(users, shop("service db of project shop"));

    let volume = r#"{"CreatedAt":"2026-12-29T11:44:07Z","Driver":"local","Labels":{"com.docker.compose.project":"shop"},"Mountpoint":"/var/lib/docker/volumes/shop_data/_data","Name":"shop_data","Options":null,"Scope":"local"}"#;
    let (facts, users) = details(Thing::Volume, "shop_data", volume);
    assert_eq!(fact(&facts, "Project"), "shop");
    assert_eq!(fact(&facts, "Folder"), "/var/lib/docker/volumes/shop_data/_data");
    assert_eq!(users, shop("at /var/lib/data, service db of project shop"));

    let network = r#"{"Name":"shop_default","Id":"12aa","Created":"2026-12-29T09:56:18.126332392Z","Scope":"local","Driver":"bridge","IPAM":{"Config":[{"Subnet":"172.18.0.0/16","Gateway":"172.18.0.1"}]},"Internal":true,"Labels":{}}"#;
    let (facts, users) = details(Thing::Network, "shop_default", network);
    assert_eq!(fact(&facts, "Addresses"), "172.18.0.0/16, gateway 172.18.0.1");
    assert_eq!(fact(&facts, "Internet"), "No, it is internal");
    assert_eq!(users, shop("172.18.0.2, service db of project shop"));
}

#[test]
fn containers_belong_to_their_compose_project() {
    let container = |name: &str, image: &str, networks: &str, labels: &str| {
        format!(
            r#"{{"ID":"{name}","Image":"{image}","Mounts":"","Names":"{name}","Networks":"{networks}","Ports":"","Status":"Exited (0) 4 days ago","Labels":"{labels}"}}"#
        )
    };
    let labels = |service: &str| {
        // The value of the first one has a comma, too.
        format!(
            "com.docker.compose.project.config_files=/a.yml,/b.yml,com.docker.compose.project=shop,com.docker.compose.service={service}"
        )
    };
    let output = [
        "--- info ---\n29.0.0|4|1000|Ubuntu\n--- containers ---".to_string(),
        container("shop-db-1", "postgres", "shop_default", &labels("db")),
        container("shop-web-2", "sha256:85a4", "shop_default,bridge", &labels("web")),
        container("own-name", "registry:5000/app", "shop_default", &labels("app")),
        container("db", "postgres:17", "none", ""),
        "--- networks ---".to_string(),
    ]
    .join("\n");
    let Ok(State::Ready(docker)) = docker(output.leak()).docker("Ubuntu") else { panic!() };
    let names: Vec<_> = docker.containers.iter().map(|c| format!("{}: {}", c.project, docker.short_name(c))).collect();
    // Two of them would be "db", so both keep their whole name.
    assert_eq!(names, [": db", "shop: own-name", "shop: shop-db-1", "shop: web-2"]);

    let image = |id: &str, name: &str| {
        let image = devpilot::docker::Image {
            id: id.into(),
            name: name.into(),
            size: None,
            containers: Some(1),
            created: String::new(),
        };
        docker.users_of_image(&image).iter().map(|c| c.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(image("sha256:11", "postgres:latest"), ["shop-db-1"]);
    assert_eq!(image("sha256:12", "postgres:17"), ["db"]);
    assert_eq!(image("sha256:13", "registry:5000/app:latest"), ["own-name"]);
    assert_eq!(image("sha256:85a4ff", "demo:1"), ["shop-web-2"]);
    let users: Vec<_> = docker.users_of_network("bridge").iter().map(|c| c.name.as_str()).collect();
    assert_eq!(users, ["shop-web-2"]);
}
