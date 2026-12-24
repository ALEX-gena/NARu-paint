//! Fixtures are signed with a throwaway key; `fixtures/make.sh` recreates them.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::{env, fs, process};

use super::*;

const KEY: &str = include_str!("../fixtures/test.pub");
const SIGNED: &str = include_str!("../fixtures/update.txt");
const PAYLOAD: &[u8] = include_bytes!("../fixtures/payload.sh");
const ASSET: &str = "/v1.2.0/payload.sh";

/// Hold this from before the program is written until it has started. A process started meanwhile
/// by another test inherits the open file, and Linux then refuses to run it ("Text file busy").
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("naru-update-{}-{id}", process::id()));
        fs::create_dir(&path).unwrap();
        fs::write(path.join("app.sh"), "current").unwrap();
        Self(path)
    }

    fn program(&self) -> PathBuf {
        self.0.join("app.sh")
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn serve(pages: &[(&str, &[u8])]) -> String {
    let pages: HashMap<String, Vec<u8>> = pages
        .iter()
        .map(|(path, body)| ((*path).to_owned(), body.to_vec()))
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
            let path = request.split(' ').nth(1).unwrap();
            let (status, body) = match pages.get(path) {
                Some(body) => ("200 OK", body.as_slice()),
                None => ("404 Not Found", &b""[..]),
            };
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            // The client hangs up early when a body is larger than announced.
            let _ = stream.write_all(body);
        }
    });
    format!("http://{address}")
}

fn config(base: &str, dir: &Dir, current: &str) -> Config {
    Config {
        manifest_url: format!("{base}/update.txt"),
        download_base: base.to_owned(),
        public_key: KEY.lines().nth(1).unwrap().to_owned(),
        channel: "test".to_owned(),
        target: "any".to_owned(),
        current: Version::parse(current).unwrap(),
        program: dir.program(),
    }
}

fn staged(payload: &[u8]) -> (Dir, Result<Option<(Version, File)>, Error>) {
    let dir = Dir::new();
    let base = serve(&[("/update.txt", SIGNED.as_bytes()), (ASSET, payload)]);
    let result = fetch(&config(&base, &dir, "1.1.9"), |_| {});
    (dir, result)
}

#[test]
fn a_newer_version_is_downloaded_and_swapped_in() {
    let (dir, result) = staged(PAYLOAD);
    let (version, file) = result.unwrap().unwrap();
    assert_eq!(version, Version::new(1, 2, 0));
    assert_eq!(dir.names(), ["app.new.sh", "app.sh"]);

    install::swap(&dir.program(), &file).unwrap();
    assert_eq!(fs::read(dir.program()).unwrap(), PAYLOAD);
    assert_eq!(fs::read(dir.0.join("app.old.sh")).unwrap(), b"current");
    install::remove_previous(&dir.program()).unwrap();
    assert_eq!(dir.names(), ["app.sh"]);
}

#[test]
fn the_same_or_an_older_version_is_ignored() {
    let base = serve(&[("/update.txt", SIGNED.as_bytes())]);
    for current in ["1.2.0", "1.10.0"] {
        let dir = Dir::new();
        assert!(matches!(
            fetch(&config(&base, &dir, current), |_| {}),
            Ok(None)
        ));
        assert_eq!(dir.names(), ["app.sh"]);
    }
}

#[test]
fn an_altered_manifest_is_rejected() {
    let altered = SIGNED.replace("version 1.2.0", "version 1.3.0");
    assert_ne!(altered, SIGNED);
    let cut = &SIGNED[..SIGNED.len() - 10];
    let unsigned = &SIGNED[SIGNED.find("NARu-paint update 1").unwrap()..];
    for text in [altered.as_str(), cut, unsigned, "", "<html>"] {
        let dir = Dir::new();
        let base = serve(&[("/update.txt", text.as_bytes())]);
        let result = fetch(&config(&base, &dir, "1.0.0"), |_| {});
        assert!(
            matches!(result, Err(Error::Signature(_) | Error::Manifest(_))),
            "{result:?}"
        );
        assert_eq!(dir.names(), ["app.sh"]);
    }
}

#[test]
fn another_key_or_channel_is_rejected() {
    let dir = Dir::new();
    let base = serve(&[("/update.txt", SIGNED.as_bytes()), (ASSET, PAYLOAD)]);
    let mut other_key = config(&base, &dir, "1.0.0");
    // Same algorithm as the fixture, so the key itself has to be what fails.
    other_key.public_key = "U0wUOgeWcWF7cSe+iXtV/d4xdC64tjpA+GUNQmMgcnuD0bodvSCMD1NS".to_owned();
    assert!(matches!(
        fetch(&other_key, |_| {}),
        Err(Error::Signature(_))
    ));
    let mut other_channel = config(&base, &dir, "1.0.0");
    other_channel.channel = "stable".to_owned();
    assert!(matches!(
        fetch(&other_channel, |_| {}),
        Err(Error::Manifest(_))
    ));
}

#[test]
fn a_file_that_does_not_match_is_removed() {
    let mut altered = PAYLOAD.to_vec();
    altered[0] ^= 1;
    let longer = [PAYLOAD, b"x"].concat();
    for payload in [&altered[..], &PAYLOAD[1..], &longer[..], b""] {
        let (dir, result) = staged(payload);
        assert!(result.is_err());
        assert_eq!(dir.names(), ["app.sh"]);
    }
}

#[test]
fn a_file_changed_after_the_download_is_not_installed() {
    let (dir, result) = staged(PAYLOAD);
    let (_, file) = result.unwrap().unwrap();
    let path = staged_path(&dir.program());
    let mut bytes = fs::read(&path).unwrap();
    bytes[0] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(matches!(
        install::swap(&dir.program(), &file),
        Err(Error::Mismatch)
    ));
    assert_eq!(fs::read(dir.program()).unwrap(), b"current");
}

#[test]
fn a_failed_check_is_reported() {
    let dir = Dir::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    let updater = Updater::start(config(&serve(&[]), &dir, "1.0.0"), move || {
        sender.send(()).unwrap();
    })
    .unwrap();
    receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(updater.state(), State::Failed(text) if text.contains("404")));
    assert!(matches!(updater.install(), Err(Error::NotReady)));
}

#[cfg(unix)]
#[test]
fn a_version_that_fails_to_start_is_rolled_back() {
    let _guard = one_at_a_time();
    let (dir, result) = staged(PAYLOAD);
    let (_, file) = result.unwrap().unwrap();
    let installed = install::swap(&dir.program(), &file).unwrap();
    let error = installed
        .launch_and_watch(Duration::from_secs(10))
        .unwrap_err();
    assert!(matches!(error, Error::DidNotStart(status) if status.code() == Some(3)));
    assert_eq!(fs::read(dir.program()).unwrap(), b"current");
}

#[test]
fn a_replaced_program_keeps_the_previous_version() {
    let dir = Dir::new();
    let base = serve(&[("/update.txt", SIGNED.as_bytes()), (ASSET, PAYLOAD)]);
    let config = config(&base, &dir, "1.0.0");
    let shared = Arc::new(Shared {
        program: config.program.clone(),
        state: Mutex::new((State::Checking, None)),
        replaced: Mutex::new(false),
        notify: Box::new(|| {}),
    });
    shared.run(&config);
    fs::write(dir.0.join("app.old.sh"), "leftover").unwrap();
    shared.remove_previous().unwrap();
    assert_eq!(dir.names(), ["app.new.sh", "app.sh"]);

    let updater = Updater { shared };
    updater.install().unwrap();
    updater.shared.remove_previous().unwrap();
    assert_eq!(fs::read(dir.0.join("app.old.sh")).unwrap(), b"current");
}

#[cfg(unix)]
#[test]
fn a_failed_restore_leaves_a_program_in_place() {
    let _guard = one_at_a_time();
    let (dir, result) = staged(PAYLOAD);
    let (_, file) = result.unwrap().unwrap();
    let installed = install::swap(&dir.program(), &file).unwrap();
    fs::remove_file(dir.0.join("app.old.sh")).unwrap();
    assert!(installed.launch_and_watch(Duration::from_secs(10)).is_err());
    assert!(dir.program().exists());
}

const HOLD: &str = "NARU_UPDATE_TEST_HOLD";

/// Does nothing on its own; `a_running_program_can_be_swapped` starts it from a copy.
#[test]
fn hold_the_program_open() {
    if env::var_os(HOLD).is_some() {
        thread::sleep(Duration::from_secs(60));
    }
}

#[test]
fn a_running_program_can_be_swapped() {
    let _guard = one_at_a_time();
    let (dir, result) = staged(PAYLOAD);
    let (_, file) = result.unwrap().unwrap();
    fs::copy(env::current_exe().unwrap(), dir.program()).unwrap();
    let mut running = process::Command::new(dir.program())
        .args(["--exact", "tests::hold_the_program_open"])
        .env(HOLD, "1")
        .stdout(process::Stdio::null())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(300));

    let swapped = install::swap(&dir.program(), &file);
    let still_running = running.try_wait().unwrap().is_none();
    running.kill().unwrap();
    running.wait().unwrap();

    swapped.unwrap();
    assert!(still_running);
    assert_eq!(fs::read(dir.program()).unwrap(), PAYLOAD);
    install::remove_previous(&dir.program()).unwrap();
}
