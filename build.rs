//! Gives DevPilot.exe its icon and version details.

use winresource::{VersionInfo, WindowsResource};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/DevPilot.ico");
    println!("cargo::rerun-if-env-changed=DEVPILOT_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut resource = WindowsResource::new();
    resource.set_icon("assets/DevPilot.ico").set("ProductName", "DevPilot").set("FileDescription", "DevPilot");
    if let Ok(version) = std::env::var("DEVPILOT_VERSION") {
        // Windows wants four 16-bit numbers: 1.2.3-beta.1 is 1.2.3.0.
        let numbers = version.split('-').next().unwrap_or_default().split('.');
        let numbers = numbers.chain(["0"; 4]).take(4).fold(0, |all, part| all << 16 | part.parse::<u64>().unwrap_or(0));
        resource.set_version_info(VersionInfo::FILEVERSION, numbers);
        resource.set_version_info(VersionInfo::PRODUCTVERSION, numbers);
        resource.set("FileVersion", &version).set("ProductVersion", &version);
    }
    if let Err(error) = resource.compile() {
        println!("cargo::warning=The icon could not be added: {error}");
    }
}
