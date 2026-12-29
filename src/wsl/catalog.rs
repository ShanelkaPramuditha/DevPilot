//! Reads the WSL distribution catalog (the file "wsl --list --online" uses) and works out the
//! details shown on the Available page.

use regex_lite::Regex;
use serde_json::Value;

use crate::{http, platform};

const DEFAULT_URL: &str = "https://raw.githubusercontent.com/microsoft/WSL/master/distributions/DistributionInfo.json";

/// Publishers by the start of the catalog group or distribution name.
const PUBLISHERS: [(&str, &str); 11] = [
    ("Ubuntu", "Canonical"),
    ("openSUSE", "openSUSE Project"),
    ("SUSE", "SUSE"),
    ("RLCPlus", "CIQ"),
    ("kali", "OffSec"),
    ("Debian", "Debian Project"),
    ("AlmaLinux", "AlmaLinux OS Foundation"),
    ("archlinux", "Arch Linux"),
    ("Fedora", "Fedora Project"),
    ("eLxr", "eLxr Project"),
    ("OracleLinux", "Oracle"),
];

/// A distribution that can be installed.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The name wsl.exe installs it by, for example "Ubuntu-24.04".
    pub name: String,
    pub friendly_name: String,
    /// Release or snapshot; "Rolling" or "Latest" when it has no version number.
    pub version: String,
    pub publisher: String,
    pub x64: bool,
    pub arm64: bool,
    /// The image for this PC; Store packages have none.
    pub url: Option<String>,
    /// LTS, Enterprise LTS, Rolling, Development or Stable, judged by the name.
    pub support: &'static str,
    /// The one "wsl --install" picks when none is named.
    pub recommended: bool,
}

/// Downloads the catalog.
pub fn download() -> Result<Vec<Entry>, String> {
    parse(&http::text(&platform::catalog_url().unwrap_or(DEFAULT_URL.into()))?)
}

/// Reads the catalog file. A distribution listed both as an image and as an older Store
/// package appears once, as the image.
pub fn parse(json: &str) -> Result<Vec<Entry>, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|error| format!("The WSL catalog could not be read: {error}"))?;
    let default = root["Default"].as_str().unwrap_or_default();
    let is_arm64 = platform::is_arm64();
    let mut entries: Vec<Entry> = Vec::new();
    let mut add = |entry: Entry| {
        if !entry.name.is_empty() && !entries.iter().any(|e| e.name.eq_ignore_ascii_case(&entry.name)) {
            entries.push(entry);
        }
    };

    for (group, items) in root["ModernDistributions"].as_object().into_iter().flatten() {
        for item in items.as_array().into_iter().flatten() {
            let (x64, arm64) = (item["Amd64Url"]["Url"].as_str(), item["Arm64Url"]["Url"].as_str());
            let mut entry = describe(item, group, x64.or(arm64));
            entry.x64 = x64.is_some();
            entry.arm64 = arm64.is_some();
            entry.url = if is_arm64 { arm64 } else { x64 }.map(String::from);
            entry.recommended = entry.name.eq_ignore_ascii_case(default);
            add(entry);
        }
    }

    for item in root["Distributions"].as_array().into_iter().flatten() {
        // Store packages: "CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc"
        let family = item["PackageFamilyName"].as_str().and_then(|family| family.split_once('.'));
        let name = item["Name"].as_str().unwrap_or_default();
        let mut entry = describe(item, family.map_or(name, |(publisher, _)| publisher), None);
        entry.x64 = item["Amd64"] == true;
        entry.arm64 = item["Arm64"] == true;
        add(entry);
    }

    Ok(entries)
}

/// What to offer: the distributions wsl.exe lists, described by the catalog where it knows them.
/// When wsl.exe could not list any, the whole catalog.
pub fn merge(online: Option<Vec<(String, String)>>, catalog: Option<Vec<Entry>>) -> Vec<Entry> {
    let catalog = catalog.unwrap_or_default();
    let Some(online) = online else {
        return catalog;
    };

    online
        .into_iter()
        .map(|(name, friendly)| {
            let known = catalog.iter().find(|entry| entry.name.eq_ignore_ascii_case(&name)).cloned();
            // wsl.exe only lists what this PC can run.
            let arm64 = platform::is_arm64();
            known.unwrap_or_else(|| Entry { x64: !arm64, arm64, ..entry(&name, &friendly, &name, None) })
        })
        .collect()
}

fn describe(item: &Value, group: &str, url: Option<&str>) -> Entry {
    let name = item["Name"].as_str().unwrap_or_default();
    entry(name, item["FriendlyName"].as_str().unwrap_or(name), group, url)
}

fn entry(name: &str, friendly_name: &str, group: &str, url: Option<&str>) -> Entry {
    Entry {
        name: name.into(),
        friendly_name: friendly_name.into(),
        version: version(name, friendly_name, url),
        publisher: publisher(group, name),
        x64: true,
        arm64: false,
        url: None,
        support: support(name, friendly_name),
        recommended: false,
    }
}

fn version(name: &str, friendly_name: &str, url: Option<&str>) -> String {
    // "Ubuntu 24.04 LTS", "SUSE Linux Enterprise 15 SP7"
    if let Some(found) = find(r"(\d+(?:\.\d+)*(?: SP\d+)?)", friendly_name) {
        return found;
    }
    if let Some(found) = find(r"[-_](\d+(?:[._]\d+)*)$", name) {
        return found.replace('_', ".");
    }

    // "Ubuntu" or "Kali Linux Rolling": the release or the date in the image's file name.
    let file = url.and_then(|url| url.rsplit('/').next()).unwrap_or_default();
    find(r"(?:^|[^\d.])(\d{2,4}\.\d+(?:\.\d+)?)", file).or_else(|| find(r"-(\d{8})\.", file)).unwrap_or_else(|| {
        let rolling = support(name, friendly_name) == "Rolling";
        if rolling { "Rolling" } else { "Latest" }.into()
    })
}

fn find(pattern: &str, text: &str) -> Option<String> {
    let regex = Regex::new(pattern).expect("the pattern is valid");
    regex.captures(text).map(|found| found[1].to_string())
}

fn publisher(group: &str, name: &str) -> String {
    let starts = |text: &str, prefix: &str| text.get(..prefix.len()).is_some_and(|t| t.eq_ignore_ascii_case(prefix));
    PUBLISHERS
        .iter()
        .find(|(prefix, _)| starts(group, prefix) || starts(name, prefix))
        .map_or(group, |(_, publisher)| publisher)
        .into()
}

fn support(name: &str, friendly_name: &str) -> &'static str {
    let text = format!("{name} {friendly_name}").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["lts"]) || name.eq_ignore_ascii_case("ubuntu") {
        "LTS"
    } else if has(&["rolling", "tumbleweed", "archlinux", "kali"]) {
        "Rolling"
    } else if has(&["kitten"]) {
        "Development"
    } else if has(&["enterprise", "rlcplus", "oracle", "almalinux"]) {
        "Enterprise LTS"
    } else {
        "Stable"
    }
}
