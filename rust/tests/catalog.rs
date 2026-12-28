use devpilot::wsl::catalog::{Entry, merge, parse};

/// Entries copied from the catalog Microsoft publishes (DistributionInfo.json).
const CATALOG: &str = r#"{
  "Default": "Ubuntu",
  "ModernDistributions": {
    "Ubuntu": [
      { "Name": "Ubuntu", "FriendlyName": "Ubuntu",
        "Amd64Url": { "Url": "https://releases.ubuntu.com/26.04.1/ubuntu-26.04.1-wsl-amd64.wsl" },
        "Arm64Url": { "Url": "https://cdimages.ubuntu.com/releases/26.04.1/release/ubuntu-26.04.1-wsl-arm64.wsl" } },
      { "Name": "Ubuntu-24.04", "FriendlyName": "Ubuntu 24.04 LTS",
        "Amd64Url": { "Url": "https://releases.ubuntu.com/24.04.5/ubuntu-24.04.5-wsl-amd64.wsl" } }
    ],
    "openSUSE": [
      { "Name": "openSUSE-Tumbleweed", "FriendlyName": "openSUSE Tumbleweed",
        "Amd64Url": { "Url": "https://github.com/openSUSE/WSL-instarball/releases/download/v20261103.0/openSUSE-Tumbleweed-20261102.x86_64-3.329-Build3.329.wsl" } }
    ],
    "SUSE": [
      { "Name": "SUSE-Linux-Enterprise-15-SP7", "FriendlyName": "SUSE Linux Enterprise 15 SP7",
        "Amd64Url": { "Url": "https://github.com/SUSE/WSL-instarball/releases/download/v20261202.0/SUSE-Linux-Enterprise-15-SP7-15.7.x86_64-35.3-Build35.3.wsl" } }
    ],
    "AlmaLinux": [
      { "Name": "AlmaLinux-Kitten-10", "FriendlyName": "AlmaLinux OS Kitten 10",
        "Amd64Url": { "Url": "https://github.com/AlmaLinux/wsl-images/releases/download/v10-kitten.20260330.0/AlmaLinux-Kitten-10_x64_20260330.0.wsl" } }
    ],
    "kali": [
      { "Name": "kali-linux", "FriendlyName": "Kali Linux Rolling",
        "Amd64Url": { "Url": "https://kali.download/wsl-images/kali-2026.3/kali-linux-2026.3-wsl-rootfs-amd64.wsl" } }
    ]
  },
  "Distributions": [
    { "Name": "Ubuntu", "FriendlyName": "Old Store Ubuntu", "Amd64": true, "Arm64": true,
      "Amd64PackageUrl": "https://example.com/Ubuntu2204-220117.appx", "PackageFamilyName": "CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc" },
    { "Name": "OracleLinux_7_9", "FriendlyName": "Oracle Linux 7.9", "Amd64": true, "Arm64": false,
      "Amd64PackageUrl": "https://publicwsldistros.blob.core.windows.net/wsldistrostorage/OracleLinux_7.9-230428.Appx",
      "Arm64PackageUrl": null, "PackageFamilyName": "3810OracleAmericaInc.OracleLinux7.9_dm28ctvqnhe9g" }
  ]
}"#;

fn row(entry: &Entry) -> (&str, &str, &str, &str) {
    (&entry.name, &entry.version, &entry.publisher, entry.support)
}

#[test]
fn describes_each_distribution() {
    let entries = parse(CATALOG).unwrap();
    assert_eq!(
        entries.iter().map(row).collect::<Vec<_>>(),
        [
            ("Ubuntu", "26.04.1", "Canonical", "LTS"),
            ("Ubuntu-24.04", "24.04", "Canonical", "LTS"),
            ("openSUSE-Tumbleweed", "20261102", "openSUSE Project", "Rolling"),
            ("SUSE-Linux-Enterprise-15-SP7", "15 SP7", "SUSE", "Enterprise LTS"),
            ("AlmaLinux-Kitten-10", "10", "AlmaLinux OS Foundation", "Development"),
            ("kali-linux", "2026.3", "OffSec", "Rolling"),
            ("OracleLinux_7_9", "7.9", "Oracle", "Enterprise LTS"),
        ]
    );
    assert!(entries[0].recommended && !entries[1].recommended);
    assert_eq!(entries[0].friendly_name, "Ubuntu", "the modern entry wins over the Store one");
}

#[test]
fn knows_which_pcs_a_distribution_runs_on() {
    let entries = parse(CATALOG).unwrap();
    assert_eq!((entries[0].x64, entries[0].arm64), (true, true));
    assert_eq!((entries[1].x64, entries[1].arm64), (true, false));
}

#[test]
fn wsl_decides_what_is_offered_and_the_catalog_describes_it() {
    let online = vec![
        ("ubuntu-24.04".to_string(), "Ubuntu 24.04 LTS".to_string()),
        ("Custom".to_string(), "Custom 3".to_string()),
    ];

    let merged = merge(Some(online), Some(parse(CATALOG).unwrap()));

    assert_eq!(
        merged.iter().map(row).collect::<Vec<_>>(),
        [("Ubuntu-24.04", "24.04", "Canonical", "LTS"), ("Custom", "3", "Custom", "Stable")]
    );
    assert_eq!(merge(None, Some(parse(CATALOG).unwrap())).len(), 7, "the catalog alone when wsl cannot list");
    assert!(merge(None, None).is_empty());
}

#[test]
fn a_page_that_is_not_the_catalog_is_an_error() {
    assert!(parse("<html>Sign in</html>").is_err());
}
