use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::Error;
use crate::manifest::File;

const MAX_MANIFEST: u64 = 64 * 1024;

pub fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .https_only(!cfg!(test))
        .tls_config(tls)
        .user_agent("NARu-paint")
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(30 * 60)))
        .build()
        .into()
}

pub fn text(agent: &Agent, url: &str) -> Result<String, Error> {
    let mut response = agent.get(url).call()?;
    let body = response.body_mut().with_config().limit(MAX_MANIFEST);
    Ok(body.read_to_string()?)
}

pub fn file(
    agent: &Agent,
    url: &str,
    expected: &File,
    path: &Path,
    progress: impl Fn(u8),
) -> Result<(), Error> {
    let result = write(agent, url, expected, path, progress);
    if result.is_err()
        && let Err(error) = remove_if_present(path)
    {
        eprintln!("could not remove {}: {error}", path.display());
    }
    result
}

fn write(
    agent: &Agent,
    url: &str,
    expected: &File,
    path: &Path,
    progress: impl Fn(u8),
) -> Result<(), Error> {
    progress(0);
    let mut response = agent.get(url).call()?;
    let mut body = response
        .body_mut()
        .with_config()
        .limit(expected.size + 1)
        .reader();

    remove_if_present(path).map_err(|e| Error::io("remove an old download", e))?;
    let mut out =
        fs::File::create_new(path).map_err(|e| Error::io("write next to the program", e))?;
    let (mut hash, mut done, mut shown) = (Sha256::new(), 0, 0);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = body
            .read(&mut buffer)
            .map_err(|e| Error::io("read the download", e))?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > expected.size {
            return Err(Error::Mismatch);
        }
        hash.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|e| Error::io("save the download", e))?;
        let percent = (done * 100 / expected.size) as u8;
        if percent != shown {
            shown = percent;
            progress(percent);
        }
    }
    if done != expected.size || hash.finalize()[..] != expected.sha256 {
        return Err(Error::Mismatch);
    }
    out.sync_all()
        .map_err(|e| Error::io("save the download", e))
}

pub fn matches(path: &Path, expected: &File) -> Result<bool, Error> {
    let read = |e| Error::io("read the download", e);
    if fs::metadata(path).map_err(read)?.len() != expected.size {
        return Ok(false);
    }
    let bytes = fs::read(path).map_err(read)?;
    Ok(Sha256::digest(&bytes)[..] == expected.sha256)
}

pub fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
