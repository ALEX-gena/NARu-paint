#![forbid(unsafe_code)]

use std::env::consts::{ARCH, OS};

fn main() {
    println!("NARu-paint {} ({OS} {ARCH})", env!("CARGO_PKG_VERSION"));
}
