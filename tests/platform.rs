//! What Windows programs report.

use devpilot::platform::check_install;

#[test]
fn an_installer_can_need_a_restart() {
    for code in [0, 1641, 3010] {
        assert_eq!(check_install(code), Ok(()));
    }
    assert_eq!(check_install(1), Err("WSL was not installed (error 1).".into()));
    assert_eq!(check_install(0x8007_2EE7), Err("WSL was not installed (error 0x80072EE7).".into()));
}
