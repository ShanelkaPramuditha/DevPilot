mod support;

use devpilot::wsl::decode;
use support::{failed, ok, wsl};

const LIST: &str = "  NAME            STATE           VERSION\n\
                    * Ubuntu-24.04    Running         2\n\
                    \x20 Debian          Stopped         1\n";

#[test]
fn lists_name_state_version_and_default() {
    let (wsl, calls) = wsl(|_, _| ok(LIST));

    let list = wsl.list().unwrap();

    let rows: Vec<_> = list.iter().map(|d| (d.name.as_str(), d.running, d.version, d.is_default)).collect();
    assert_eq!(rows, [("Ubuntu-24.04", true, 2, true), ("Debian", false, 1, false)]);
    assert_eq!(calls.lock().unwrap().len(), 1, "English output needs no second call");
}

#[test]
fn running_distributions_are_recognised_in_other_languages() {
    let (wsl, _) = wsl(|args, _| {
        if args.contains(&"--running") {
            ok("Debian\r\n")
        } else {
            ok(
                "  NAME      STATUS             VERSION\r\n* Ubuntu    Beendet            2\r\n  Debian    Wird ausgeführt    2\r\n",
            )
        }
    });

    let list = wsl.list().unwrap();

    let rows: Vec<_> = list.iter().map(|d| (d.name.as_str(), d.running)).collect();
    assert_eq!(rows, [("Ubuntu", false), ("Debian", true)]);
}

#[test]
fn no_distributions_is_an_empty_list() {
    let (wsl, _) = wsl(|_, _| failed("Windows Subsystem for Linux has no installed distributions."));
    assert!(wsl.list().unwrap().is_empty());
}

#[test]
fn online_list_skips_the_introduction() {
    let (wsl, _) = wsl(|_, _| {
        ok("The following is a list of valid distributions that can be installed.\n\
            Install using 'wsl.exe --install <Distro>'.\n\n\
            NAME                            FRIENDLY NAME\n\
            Ubuntu                          Ubuntu\n\
            Debian                          Debian GNU/Linux\n")
    });
    assert_eq!(
        wsl.online().unwrap(),
        [("Ubuntu".to_string(), "Ubuntu".to_string()), ("Debian".to_string(), "Debian GNU/Linux".to_string())]
    );
}

#[test]
fn a_failed_command_reports_what_wsl_said() {
    let (wsl, _) = wsl(|_, _| failed("There is no distribution with the supplied name."));
    assert_eq!(wsl.stop("Gone").unwrap_err(), "There is no distribution with the supplied name.");
}

#[test]
fn restart_stops_the_distribution_before_starting_it() {
    let (wsl, calls) = wsl(|_, _| ok(LIST));

    wsl.restart("Ubuntu-24.04").unwrap();

    let calls = calls.lock().unwrap();
    assert_eq!(calls[0], "--terminate Ubuntu-24.04");
    assert_eq!(calls[1], "--distribution Ubuntu-24.04 --exec sleep infinity");
}

#[test]
fn output_is_read_as_utf8_or_as_the_utf16_of_older_versions() {
    let utf16: Vec<u8> = "Größe\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(decode(&utf16), "Größe\r\n");
    assert_eq!(decode("Größe\n".as_bytes()), "Größe\n");
    assert_eq!(decode(b""), "");
}

#[test]
fn a_wsl_that_fails_is_not_an_empty_one() {
    let error = support::broken_wsl("Error code: Wsl/Service/E_UNEXPECTED").list().unwrap_err();
    assert!(error.contains("E_UNEXPECTED"), "{error}");
}
