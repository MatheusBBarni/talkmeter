//! Prints what macOS says about the field with the focus, once a second.
//!
//! Run it from a terminal that has the Accessibility permission, then click
//! through the apps to check:
//!
//! ```sh
//! RUST_LOG=talkmeter=debug cargo run --example focus_probe -- 60
//! ```
//!
//! It prints the kind of element and never its text. It presses no key and
//! does not touch the clipboard, but it does ask Electron apps to turn their
//! accessibility tree on.

use std::time::{Duration, Instant};

fn main() {
    env_logger::init();
    if !handy_keys::check_accessibility() {
        eprintln!("This terminal does not have the Accessibility permission.");
        std::process::exit(1);
    }
    let seconds = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(30);
    for _ in 0..seconds {
        let start = Instant::now();
        let status = talkmeter::focus::field_status();
        println!("{status:?} in {} ms", start.elapsed().as_millis());
        std::thread::sleep(Duration::from_secs(1));
    }
}
