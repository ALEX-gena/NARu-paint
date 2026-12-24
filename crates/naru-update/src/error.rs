use std::fmt;
use std::io;
use std::process::ExitStatus;

#[derive(Debug)]
pub enum Error {
    Http(Box<ureq::Error>),
    Io {
        action: &'static str,
        source: io::Error,
    },
    Signature(minisign_verify::Error),
    Manifest(&'static str),
    /// The downloaded file does not match the signed size or hash.
    Mismatch,
    NotReady,
    /// The new version stopped right away and the old one was put back.
    DidNotStart(ExitStatus),
}

impl Error {
    pub(crate) fn io(action: &'static str, source: io::Error) -> Self {
        Self::Io { action, source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(source) => write!(f, "download failed: {source}"),
            Self::Io { action, source } => write!(f, "could not {action}: {source}"),
            Self::Signature(source) => write!(f, "the update signature is not valid: {source}"),
            Self::Manifest(reason) => write!(f, "the update information is not usable: {reason}"),
            Self::Mismatch => f.write_str("the downloaded file does not match the signed hash"),
            Self::NotReady => f.write_str("no update has been downloaded"),
            Self::DidNotStart(status) => {
                write!(
                    f,
                    "the new version did not start ({status}), the old one was restored"
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Http(source) => Some(source.as_ref()),
            Self::Io { source, .. } => Some(source),
            Self::Signature(source) => Some(source),
            _ => None,
        }
    }
}

impl From<ureq::Error> for Error {
    fn from(source: ureq::Error) -> Self {
        Self::Http(Box::new(source))
    }
}
