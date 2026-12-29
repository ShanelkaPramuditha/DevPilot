//! SSH key pairs in the .ssh folder, managed with the OpenSSH tools and the ssh-agent service.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::SystemTime;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use sha2::{Digest, Sha256};

use super::{MISSING, tool};
use crate::{platform, process};

/// Keys are often kept in subfolders.
const DEPTH: u32 = 3;

/// A key pair. Either file can be missing.
#[derive(Clone, Debug)]
pub struct Key {
    /// Path of the private key inside the .ssh folder, for example "id_ed25519".
    pub name: String,
    pub private: Option<PathBuf>,
    pub public: Option<PathBuf>,
    pub info: Option<PublicKey>,
    pub created: Option<SystemTime>,
    /// Loaded in ssh-agent.
    pub in_agent: bool,
}

impl Key {
    /// What is wrong with the pair.
    pub fn problem(&self) -> Option<&'static str> {
        match (&self.private, &self.public) {
            (None, _) => Some("Public key only: the private key is not in this folder."),
            (_, None) => Some("The public key (.pub) is missing. Use Create Public Key."),
            _ => None,
        }
    }
}

/// What a .pub file says about its key.
#[derive(Clone, Debug, PartialEq)]
pub struct PublicKey {
    /// "ED25519" or "RSA 4096"
    pub kind: String,
    /// "SHA256:...", as ssh-keygen prints it.
    pub fingerprint: String,
    pub comment: String,
}

/// Reads "ssh-ed25519 AAAA... comment".
pub fn parse_public(text: &str) -> Option<PublicKey> {
    let mut parts = text.trim().splitn(3, [' ', '\t']);
    let (algorithm, data) = (parts.next()?, STANDARD.decode(parts.next()?).ok()?);
    let kind = match algorithm {
        "ssh-ed25519" => "ED25519".into(),
        "ssh-rsa" => rsa_bits(&data).map_or("RSA".into(), |bits| format!("RSA {bits}")),
        "ecdsa-sha2-nistp256" => "ECDSA 256".into(),
        "ecdsa-sha2-nistp384" => "ECDSA 384".into(),
        "ecdsa-sha2-nistp521" => "ECDSA 521".into(),
        "sk-ssh-ed25519@openssh.com" => "ED25519-SK".into(),
        "sk-ecdsa-sha2-nistp256@openssh.com" => "ECDSA-SK 256".into(),
        "ssh-dss" => "DSA".into(),
        other => other.to_string(),
    };
    Some(PublicKey {
        kind,
        fingerprint: format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&data))),
        comment: parts.next().unwrap_or_default().trim().into(),
    })
}

/// The size of an RSA key: its data is the name, the exponent and the modulus, each after its length.
fn rsa_bits(mut data: &[u8]) -> Option<usize> {
    let mut next = || {
        let (length, rest) = data.split_first_chunk::<4>()?;
        let (part, rest) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)?;
        data = rest;
        Some(part)
    };
    next()?;
    next()?;
    let modulus = next()?;
    let start = modulus.iter().position(|&byte| byte != 0)?;
    Some((modulus.len() - start) * 8 - modulus[start].leading_zeros() as usize)
}

/// Finds the key pairs in a folder, sorted by name.
pub fn find(folder: &Path) -> Vec<Key> {
    let mut files = Vec::new();
    list(folder, DEPTH, &mut files);
    let is_public = |file: &Path| file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pub"));
    let (public, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| is_public(file));
    let mut private: Vec<PathBuf> = others.into_iter().filter(|file| is_private(file)).collect();

    let created = |file: &Path| fs::metadata(file).and_then(|file| file.created()).ok();
    let name = |file: &Path| file.strip_prefix(folder).unwrap_or(file).to_string_lossy().into_owned();
    let mut keys = Vec::new();
    for file in public {
        let Some(info) = fs::read_to_string(&file).ok().and_then(|text| parse_public(&text)) else {
            continue;
        };
        let pair = file.with_extension("");
        let found = private.iter().position(|private| private.as_os_str().eq_ignore_ascii_case(&pair));
        keys.push(Key {
            name: name(&pair),
            private: found.map(|index| private.remove(index)),
            created: created(&file),
            public: Some(file),
            info: Some(info),
            in_agent: false,
        });
    }
    // Private keys whose .pub was deleted; it can be made again.
    keys.extend(private.into_iter().map(|file| Key {
        name: name(&file),
        created: created(&file),
        private: Some(file),
        public: None,
        info: None,
        in_agent: false,
    }));
    keys.sort_by_key(|key| key.name.to_lowercase());
    keys
}

fn list(folder: &Path, depth: u32, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && depth > 0 => list(&entry.path(), depth - 1, files),
            Ok(kind) if !kind.is_dir() => files.push(entry.path()),
            _ => {}
        }
    }
}

fn is_private(file: &Path) -> bool {
    let mut start = Vec::new();
    let read = fs::File::open(file).and_then(|file| file.take(64).read_to_end(&mut start));
    let start = String::from_utf8_lossy(&start);
    read.is_ok() && start.starts_with("-----BEGIN") && start.contains("PRIVATE KEY")
}

/// A new key pair.
pub struct NewKey {
    pub path: PathBuf,
    /// RSA is for old servers that do not know Ed25519.
    pub rsa: bool,
    pub comment: String,
    /// Empty for none.
    pub passphrase: String,
}

impl NewKey {
    pub fn check(&self, name: &str, repeated: &str) -> Result<(), String> {
        let error = if name.is_empty() {
            "Enter a file name."
        } else if name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) || name.contains(char::is_control) {
            "The file name contains characters Windows does not allow."
        } else if self.path.exists() || public_of(&self.path).exists() {
            return Err(format!("{name} already exists. Choose another name."));
        } else if self.passphrase != repeated {
            "The passphrases do not match."
        } else if (1..5).contains(&self.passphrase.chars().count()) {
            "Use at least 5 characters for the passphrase, or leave it empty."
        } else if self.comment.contains('"') {
            "The comment cannot contain quotes."
        } else {
            return Ok(());
        };
        Err(error.into())
    }

    /// Creates it and returns the text of its public key.
    pub fn generate(&self) -> Result<String, String> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let kind: &[&str] = if self.rsa { &["-t", "rsa", "-b", "4096"] } else { &["-t", "ed25519"] };
        // ssh-keygen only takes the passphrase as an argument, which the user's own programs can see
        // for the moment it runs.
        let mut args: Vec<OsString> = kind.iter().map(OsString::from).collect();
        args.extend(["-q", "-C", &self.comment, "-N", &self.passphrase, "-f"].map(OsString::from));
        args.push(self.path.clone().into());
        let output = process::run(&tool("ssh-keygen").ok_or(MISSING)?, &args, None, None)?;
        if !output.succeeded() {
            return Err(format!("ssh-keygen failed: {}", [output.stdout, output.stderr].concat().trim()));
        }
        let text = fs::read_to_string(public_of(&self.path)).map_err(|error| error.to_string())?;
        Ok(text.trim().into())
    }
}

/// id_ed25519, or id_ed25519_2 when that exists already.
pub fn free_name(folder: &Path, rsa: bool) -> String {
    let name = if rsa { "id_rsa" } else { "id_ed25519" };
    let mut names = std::iter::once(name.to_string()).chain((2..).map(|number| format!("{name}_{number}")));
    let is_free = |name: &String| {
        let private = folder.join(name);
        !private.exists() && !public_of(&private).exists()
    };
    names.find(is_free).unwrap_or_default()
}

/// The .pub file of a private key.
fn public_of(private: &Path) -> PathBuf {
    let mut name = private.as_os_str().to_os_string();
    name.push(".pub");
    name.into()
}

/// Makes a missing .pub file again. That fails for a key with a passphrase.
pub fn create_public(private: &Path) -> Result<(), String> {
    let args: Vec<OsString> = ["-y", "-P", "", "-f"].map(OsString::from).into_iter().chain([private.into()]).collect();
    let output = process::run(&tool("ssh-keygen").ok_or(MISSING)?, &args, None, None)?;
    let key = output.stdout.lines().find(|line| parse_public(line).is_some()).filter(|_| output.succeeded());
    let key = key.ok_or_else(|| {
        let path = private.display();
        format!(
            "The public key could not be created. If the key has a passphrase, run this in a terminal instead:\n\
             ssh-keygen -y -f \"{path}\" > \"{path}.pub\""
        )
    })?;
    fs::write(public_of(private), format!("{key}\n")).map_err(|error| error.to_string())
}

/// Fingerprints of the keys in ssh-agent; `None` when it is not running.
pub fn in_agent() -> Option<HashSet<String>> {
    let services = platform::windows_folder().join(r"System32\sc.exe");
    let query = process::run(&services, &["query", "ssh-agent"], None, None).ok()?;
    if !is_running(&query.stdout) {
        return None;
    }
    let keys = process::run(&tool("ssh-add")?, &["-l", "-E", "sha256"], None, None).ok()?;
    Some(parse_agent(&keys.stdout))
}

/// Reads "sc query", which prints the type of a service and then its state. The words are translated
/// on some systems, the number is not: 4 is running.
pub fn is_running(query: &str) -> bool {
    let mut values = query.lines().filter_map(|line| line.split_once(" : "));
    values.nth(1).is_some_and(|(_, state)| state.trim().starts_with('4'))
}

/// Reads "256 SHA256:... comment (ED25519)" lines.
pub fn parse_agent(text: &str) -> HashSet<String> {
    let fingerprints = text.lines().filter_map(|line| line.split_whitespace().nth(1));
    fingerprints.filter(|text| text.starts_with("SHA256:")).map(String::from).collect()
}

/// Turns the ssh-agent service on, also for later. Windows asks for administrator rights.
pub fn enable_agent() -> Result<(), String> {
    platform::run_powershell_elevated("Set-Service ssh-agent -StartupType Automatic\nStart-Service ssh-agent")
}

/// Adds a key in a console window, where ssh-add can ask for the passphrase.
pub fn add_to_agent(private: &Path) -> Result<Child, String> {
    platform::open_command_line(&add_to_agent_arguments(&tool("ssh-add").ok_or(MISSING)?, private))
}

/// The arguments of cmd.exe. With /s it takes only the outer quotes off.
pub fn add_to_agent_arguments(ssh_add: &Path, private: &Path) -> String {
    format!("/s /c \"\"{}\" \"{}\" & pause\"", ssh_add.display(), private.display())
}
