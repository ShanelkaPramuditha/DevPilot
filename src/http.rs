//! Downloads from the internet.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::process::CANCELLED;

/// How long a server may stay silent before a download is given up.
const STALL: Duration = Duration::from_secs(60);

fn agent(url: &str, total: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder();
    #[cfg(windows)]
    let tls = tls.provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier);
    // Names without a dot are on the own network, where the proxy of Windows is not used by default.
    let is_local = url.parse::<ureq::http::Uri>().is_ok_and(|url| url.host().is_some_and(|host| !host.contains('.')));
    let config = ureq::Agent::config_builder();
    let config = if is_local { config.proxy(None) } else { config };
    config
        .timeout_global(total)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(STALL))
        // GitHub requires a name.
        .user_agent(concat!("DevPilot/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls.build())
        .build()
        .new_agent()
}

/// Downloads a text file.
pub fn text(url: &str) -> Result<String, String> {
    let mut response = agent(url, Some(Duration::from_secs(20))).get(url).call().map_err(|error| error.to_string())?;
    response.body_mut().read_to_string().map_err(|error| error.to_string())
}

/// The size of a download, without downloading it.
pub fn size(url: &str) -> Option<u64> {
    let agent = agent(url, Some(Duration::from_secs(20)));
    let header = |response: &ureq::http::Response<ureq::Body>, name| {
        response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
    };
    let length = agent.head(url).call().ok().and_then(|response| header(&response, "content-length"));
    if let Some(length) = length.and_then(|length| length.parse().ok()).filter(|&length| length > 0) {
        return Some(length);
    }

    // Some servers refuse that; asking for one byte also tells the size: "bytes 0-0/12345"
    let response = agent.get(url).header("Range", "bytes=0-0").call().ok()?;
    header(&response, "content-range")?.rsplit('/').next()?.parse().ok()
}

/// Downloads a file of any size. `on_progress` gets the bytes so far.
pub fn file(url: &str, to: &Path, on_progress: impl FnMut(u64), cancel: &AtomicBool) -> Result<(), String> {
    let response = agent(url, None).get(url).call().map_err(|error| error.to_string())?;
    let file = File::create(to).map_err(|error| error.to_string())?;
    copy(response.into_body().into_reader(), file, STALL, on_progress, cancel)
}

/// Copies everything from a reader that may stop answering.
pub fn copy(
    mut from: impl Read + Send + 'static,
    mut to: impl Write,
    stall: Duration,
    mut on_progress: impl FnMut(u64),
    cancel: &AtomicBool,
) -> Result<(), String> {
    // Read on its own thread, which can be left behind when the connection hangs.
    let (sender, receiver) = sync_channel::<io::Result<Vec<u8>>>(4);
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = from.read(&mut buffer).map(|count| buffer[..count].to_vec());
            let done = read.as_ref().map_or(true, Vec::is_empty);
            if sender.send(read).is_err() || done {
                break;
            }
        }
    });

    let (mut received, mut last) = (0, Instant::now());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        match receiver.recv_timeout(Duration::from_millis(100).min(stall)) {
            Ok(Ok(part)) if part.is_empty() => return to.flush().map_err(|error| error.to_string()),
            Ok(Ok(part)) => {
                to.write_all(&part).map_err(|error| error.to_string())?;
                received += part.len() as u64;
                last = Instant::now();
                on_progress(received);
            }
            Ok(Err(error)) => return Err(error.to_string()),
            Err(RecvTimeoutError::Timeout) if last.elapsed() < stall => {}
            Err(_) => return Err("The server stopped responding. Check your internet connection and try again.".into()),
        }
    }
}
