use naru_update::{Config, Error, Updater};
use winit::event_loop::EventLoopProxy;

use crate::window::Redraw;

const REPOSITORY: &str = "https://github.com/ALEX-gena/NARu-paint/releases/download";
const PUBLIC_KEY: &str = "U0wUOgeWcWF7cSe+iXtV/d4xdC64tjpA+GUNQmMgcnuD0bodvSCMD1NS";

const TARGET: Option<&str> = if cfg!(all(windows, target_arch = "x86_64")) {
    Some("x86_64-pc-windows-msvc")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("x86_64-unknown-linux-gnu")
} else {
    None
};

/// `None` when this build does not update itself.
pub fn start(wake: EventLoopProxy<Redraw>) -> Option<Result<Updater, Error>> {
    if cfg!(debug_assertions) {
        return None;
    }
    let target = TARGET?;
    let config = || -> Result<Config, Error> {
        Ok(Config {
            manifest_url: format!("{REPOSITORY}/update-test/update.txt"),
            download_base: REPOSITORY.to_owned(),
            public_key: PUBLIC_KEY.to_owned(),
            channel: "test".to_owned(),
            target: target.to_owned(),
            current: naru_update::parse_version(env!("CARGO_PKG_VERSION"))?,
            program: naru_update::current_program()?,
        })
    };
    Some(config().and_then(|config| {
        Updater::start(config, move || {
            // Fails only after the event loop has ended, when nothing is left to redraw.
            let _ = wake.send_event(Redraw);
        })
    }))
}
