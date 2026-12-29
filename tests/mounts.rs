//! Windows folders inside a distribution.

mod support;

use devpilot::wsl::mounts::{self, Mount, User, check_linux_path, suggest_linux_path};

fn user() -> User {
    User { uid: "1000".into(), gid: "1000".into(), home: "/home/dev".into() }
}

fn mount(windows: &str, linux: &str, mounted: bool, persistent: bool, read_only: bool) -> Mount {
    Mount { windows_path: windows.into(), linux_path: linux.into(), mounted, persistent, read_only }
}

#[test]
fn safe_paths_are_tidied() {
    for (input, expected) in [
        ("~/projects", "/home/dev/projects"),
        ("~/My Project/", "/home/dev/My Project"),
        ("/srv/www/site", "/srv/www/site"),
        ("/home/dev//code", "/home/dev/code"),
    ] {
        assert_eq!(check_linux_path(input, &user()).as_deref(), Ok(expected));
    }
}

#[test]
fn a_source_without_a_name_is_no_drive() {
    let found = mounts::parse("--- wsl.conf ---\n--- fstab ---\n// /srv/share drvfs defaults 0 0\n");
    assert_eq!(found, [mount("", "/srv/share", false, true, false)]);
}

#[test]
fn unsafe_paths_are_refused() {
    for input in [
        "",
        "projects",
        "/",
        "/etc",
        "/etc/",
        "/mnt",
        "/mnt/c",
        "~",
        "~/",
        "~dev/x",
        "/proc/self",
        "/home/dev/../etc",
        "/a/b\nc",
    ] {
        assert!(check_linux_path(input, &user()).is_err(), "{input}");
    }
}

#[test]
fn a_linux_folder_is_suggested() {
    assert_eq!(suggest_linux_path(r"C:\Work\My Project\"), "~/My-Project");
    assert_eq!(suggest_linux_path(r"D:\"), "");
    assert_eq!(suggest_linux_path(""), "");
}

#[test]
fn whole_drives_the_user_mounted_are_listed() {
    let output = "C:\\134 /mnt/c 9p rw,noatime,aname=drvfs;path=C:\\;uid=1000 0 0\n\
                  D:\\134 /home/dev/data 9p rw,noatime,aname=drvfs;path=D:\\;uid=1000 0 0\n\
                  drvfs /home/dev/my\\040code 9p ro,aname=drvfs;path=C:\\My\\040Code;uid=1000 0 0\n\
                  --- wsl.conf ---\n--- fstab ---\nD: /home/dev/data drvfs uid=1000 0 0\n#x /y drvfs ro 0 0\nE: /srv/usb drvfs ro 0 0\n";
    assert_eq!(
        mounts::parse(output),
        [
            mount(r"D:\", "/home/dev/data", true, true, false),
            mount(r"C:\My Code", "/home/dev/my code", true, false, true),
            mount(r"E:\", "/srv/usb", false, true, true),
        ]
    );
}

#[test]
fn drives_mounted_by_wsl_are_left_out() {
    for root in ["/", "/windows", "/windows/"] {
        let path = format!("{}/c", root.trim_end_matches('/'));
        let output = format!(
            "C:\\134 {path} 9p rw,aname=drvfs;path=C:\\ 0 0\n--- wsl.conf ---\n[automount]\nroot={root}\n--- fstab ---\n"
        );
        assert!(mounts::parse(&output).is_empty(), "{root}");
    }
}

/// Runs the start of the real script in a shell, to see which arguments it gets.
#[cfg(unix)]
#[test]
fn paths_reach_the_script_unchanged() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use support::{ok, wsl};

    let sent = Arc::new(Mutex::new(String::new()));
    let copy = sent.clone();
    let (wsl, _) = wsl(move |_, script| {
        *copy.lock().unwrap() = script.into();
        ok("")
    });
    let odd = mount(r"C:\It's $HOME `x`\", "/home/dev/it's \"$x\"", false, true, true);
    wsl.add_mount("Ubuntu", &odd, &user()).unwrap();

    let script = sent.lock().unwrap().lines().next().unwrap().to_string() + "\nprintf '%s\\n' \"$@\"\n";
    let mut shell = Command::new("sh").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    shell.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    let output = String::from_utf8(shell.wait_with_output().unwrap().stdout).unwrap();
    let expected = ["C:/It's $HOME `x`", "/home/dev/it's \"$x\"", "uid=1000,gid=1000,ro", "1", "1000", "1000"];
    assert_eq!(output.lines().collect::<Vec<_>>(), expected);
}
