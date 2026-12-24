use minisign_verify::{PublicKey, Signature};
use semver::Version;

use crate::Error;

const HEADER: &str = "NARu-paint update 1\n";
const MAX_FILE_SIZE: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub target: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub asset: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Manifest {
    pub channel: String,
    pub version: Version,
    pub files: Vec<File>,
}

impl Manifest {
    /// `signed` is a minisign signature followed by the text it covers.
    pub fn verify(signed: &str, public_key: &str) -> Result<Self, Error> {
        let start = signed
            .find(HEADER)
            .ok_or(Error::Manifest("unknown format"))?;
        let (signature, body) = signed.split_at(start);
        let key = PublicKey::from_base64(public_key).map_err(Error::Signature)?;
        let signature = Signature::decode(signature.trim_end()).map_err(Error::Signature)?;
        key.verify(body.as_bytes(), &signature, false)
            .map_err(Error::Signature)?;
        Self::parse(&body[HEADER.len()..])
    }

    fn parse(text: &str) -> Result<Self, Error> {
        let (mut channel, mut version, mut files) = (None, None, Vec::new());
        for line in text.lines() {
            match line.split(' ').collect::<Vec<_>>()[..] {
                ["channel", name] => channel = Some(name.to_owned()),
                ["version", number] => {
                    let number = Version::parse(number);
                    version = Some(number.map_err(|_| Error::Manifest("bad version"))?);
                }
                ["file", target, size, sha256, asset] => files.push(File {
                    target: target.to_owned(),
                    size: size
                        .parse()
                        .ok()
                        .filter(|size| (1..=MAX_FILE_SIZE).contains(size))
                        .ok_or(Error::Manifest("bad size"))?,
                    sha256: parse_hash(sha256).ok_or(Error::Manifest("bad hash"))?,
                    asset: asset.to_owned(),
                }),
                _ => return Err(Error::Manifest("unexpected line")),
            }
        }
        Ok(Self {
            channel: channel.ok_or(Error::Manifest("no channel"))?,
            version: version.ok_or(Error::Manifest("no version"))?,
            files,
        })
    }
}

fn parse_hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0; 32];
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_fields_are_rejected() {
        let hash = "a".repeat(64);
        let parse = |text: &str| Manifest::parse(&format!("channel test\nversion 1.0.0\n{text}"));
        assert!(parse(&format!("file t 5 {hash} name")).is_ok());
        for bad in [
            format!("file t 0 {hash} name"),
            format!("file t 536870913 {hash} name"),
            format!("file t -1 {hash} name"),
            format!("file t 5 {} name", "é".repeat(32)),
            format!("file t 5 {hash}"),
            "run something".to_owned(),
            "version 1.0".to_owned(),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
        assert!(Manifest::parse("channel test\n").is_err());
    }
}
