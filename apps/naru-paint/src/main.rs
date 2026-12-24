#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod diagnostics;
mod fonts;
mod gpu_bench;
mod pen_trace;
mod update;
mod window;

use std::error::Error;
use std::fs;
use std::process::ExitCode;

use winit::event_loop::EventLoop;

use window::Redraw;

fn main() -> ExitCode {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_report(&info.to_string());
        default_hook(info);
    }));

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            write_report(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    if std::env::args().nth(1).as_deref() == Some("--gpu-bench") {
        let report = gpu_bench::run(window::backends(), |step| eprintln!("{step}"));
        println!("{}", report.map_err(|error| error.to_string())?);
        return Ok(());
    }
    let fonts = fonts::load()?;
    let mut builder = EventLoop::<Redraw>::with_user_event();
    let input_watch = naru_platform::watch_input(&mut builder);
    let event_loop = builder.build()?;
    let updater = update::start(event_loop.create_proxy());
    let mut app = window::App::new(fonts, updater, input_watch);
    event_loop.run_app(&mut app)?;
    app.into_result()
}

/// Release builds on Windows have no console, so the message also goes to a file.
fn write_report(message: &str) {
    let text = format!("NARu-paint {}\n{message}\n", env!("CARGO_PKG_VERSION"));
    eprintln!("{text}");
    let path = std::env::temp_dir().join("naru-paint-error.txt");
    if let Err(error) = fs::write(&path, text) {
        eprintln!("could not write {}: {error}", path.display());
    }
}
