use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use crate::manifest::File;
use crate::{Error, download, sibling, staged_path};

/// How long a new version must keep running before the old one gives up its place.
const WATCH: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Installed {
    program: PathBuf,
}

// A running program on Windows can be renamed but not deleted or overwritten.
pub fn swap(program: &Path, file: &File) -> Result<Installed, Error> {
    let staged = staged_path(program);
    if !download::matches(&staged, file)? {
        return Err(Error::Mismatch);
    }
    make_executable(&staged)?;
    let previous = sibling(program, "old");
    download::remove_if_present(&previous)
        .map_err(|e| Error::io("remove the previous version", e))?;
    fs::rename(program, &previous).map_err(|e| Error::io("set the current version aside", e))?;
    if let Err(error) = fs::rename(&staged, program) {
        fs::rename(&previous, program).map_err(|e| Error::io("restore the current version", e))?;
        return Err(Error::io("put the new version in place", error));
    }
    Ok(Installed {
        program: program.to_owned(),
    })
}

impl Installed {
    /// Starts the new version. If it stops with an error right away, the old one is restored.
    pub fn launch(self) -> Result<(), Error> {
        self.launch_and_watch(WATCH)
    }

    pub(crate) fn launch_and_watch(self, watch: Duration) -> Result<(), Error> {
        let mut child = match Command::new(&self.program).spawn() {
            Ok(child) => child,
            Err(error) => {
                self.restore()?;
                return Err(Error::io("start the new version", error));
            }
        };
        let end = Instant::now() + watch;
        while Instant::now() < end {
            match child.try_wait() {
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Ok(Some(status)) if status.success() => break,
                Ok(Some(status)) => {
                    self.restore()?;
                    return Err(Error::DidNotStart(status));
                }
                Err(error) => return Err(Error::io("watch the new version", error)),
            }
        }
        Ok(())
    }

    fn restore(&self) -> Result<(), Error> {
        let restore = |e| Error::io("restore the previous version", e);
        let staged = staged_path(&self.program);
        fs::rename(&self.program, &staged).map_err(restore)?;
        if let Err(error) = fs::rename(sibling(&self.program, "old"), &self.program) {
            // Even a broken program is better than none at the usual place.
            fs::rename(&staged, &self.program).map_err(restore)?;
            return Err(restore(error));
        }
        Ok(())
    }
}

pub fn remove_previous(program: &Path) -> std::io::Result<()> {
    download::remove_if_present(&sibling(program, "old"))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| Error::io("make the new version executable", e))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), Error> {
    Ok(())
}
