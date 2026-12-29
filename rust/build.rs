//! Gives DevPilot.exe its icon and version details.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/DevPilot.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/DevPilot.ico").set("ProductName", "DevPilot");
    if let Err(error) = resource.compile() {
        println!("cargo::warning=The icon could not be added: {error}");
    }
}
