#![forbid(unsafe_code)]

mod download;
mod error;
mod install;
mod manifest;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

pub use error::Error;
pub use install::Installed;
use manifest::{File, Manifest};
use semver::Version;

/// Longer than `install::WATCH`, so the previous program outlives the rollback window.
const CLEANUP_DELAY: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
pub struct Config {
    pub manifest_url: String,
    /// Assets are fetched from `{download_base}/v{version}/{asset}`.
    pub download_base: String,
    pub public_key: String,
    pub channel: String,
    pub target: String,
    pub current: Version,
    pub program: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Checking,
    UpToDate,
    Downloading { version: Version, percent: u8 },
    Ready { version: Version },
    Failed(String),
}

pub struct Updater {
    shared: Arc<Shared>,
}

struct Shared {
    program: PathBuf,
    state: Mutex<(State, Option<File>)>,
    notify: Box<dyn Fn() + Send + Sync>,
}

impl Updater {
    /// Checks and downloads on a new thread. `notify` runs there after every state change.
    pub fn start(config: Config, notify: impl Fn() + Send + Sync + 'static) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            program: config.program.clone(),
            state: Mutex::new((State::Checking, None)),
            notify: Box::new(notify),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("update".to_owned())
            .spawn(move || {
                worker.run(&config);
                thread::sleep(CLEANUP_DELAY);
                if let Err(error) = install::remove_previous(&config.program) {
                    eprintln!("could not remove the previous version: {error}");
                }
            })
            .map_err(|source| Error::io("start the update thread", source))?;
        Ok(Self { shared })
    }

    pub fn state(&self) -> State {
        self.shared.lock().0.clone()
    }

    /// Puts the downloaded program in place of the current one.
    pub fn install(&self) -> Result<Installed, Error> {
        let file = self.shared.lock().1.clone().ok_or(Error::NotReady)?;
        install::swap(&self.shared.program, &file)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, (State, Option<File>)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: State, file: Option<File>) {
        *self.lock() = (state, file);
        (self.notify)();
    }

    fn run(&self, config: &Config) {
        match fetch(config, |state| self.set(state, None)) {
            Ok(Some((version, file))) => self.set(State::Ready { version }, Some(file)),
            Ok(None) => self.set(State::UpToDate, None),
            Err(error) => self.set(State::Failed(error.to_string()), None),
        }
    }
}

fn fetch(config: &Config, progress: impl Fn(State)) -> Result<Option<(Version, File)>, Error> {
    let agent = download::agent();
    let signed = download::text(&agent, &config.manifest_url)?;
    let manifest = Manifest::verify(&signed, &config.public_key)?;
    if manifest.channel != config.channel {
        return Err(Error::Manifest("wrong channel"));
    }
    if manifest.version <= config.current {
        return Ok(None);
    }
    let version = manifest.version;
    let file = manifest
        .files
        .into_iter()
        .find(|file| file.target == config.target)
        .ok_or(Error::Manifest("no file for this system"))?;
    let url = format!("{}/v{version}/{}", config.download_base, file.asset);
    download::file(
        &agent,
        &url,
        &file,
        &staged_path(&config.program),
        |percent| {
            progress(State::Downloading {
                version: version.clone(),
                percent,
            });
        },
    )?;
    Ok(Some((version, file)))
}

pub fn parse_version(text: &str) -> Result<Version, Error> {
    Version::parse(text).map_err(|_| Error::Manifest("bad version"))
}

pub fn current_program() -> Result<PathBuf, Error> {
    std::env::current_exe().map_err(|e| Error::io("find the running program", e))
}

fn staged_path(program: &Path) -> PathBuf {
    sibling(program, "new")
}

/// `dir/app.exe` becomes `dir/app.new.exe`, which Windows can still start.
fn sibling(program: &Path, tag: &str) -> PathBuf {
    let mut name = program.file_stem().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(tag);
    if let Some(extension) = program.extension() {
        name.push(".");
        name.push(extension);
    }
    program.with_file_name(name)
}

#[cfg(test)]
mod tests;
