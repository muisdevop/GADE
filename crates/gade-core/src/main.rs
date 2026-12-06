//! `gade-core` — one process per open workspace (D-13).
//!
//! Stdio is the headless transport. Pass `--pipe <name>` for the window.

fn main() {
    eprintln!(
        "gade-core {} (protocol {})",
        env!("CARGO_PKG_VERSION"),
        gade_core::protocol::PROTOCOL
    );

    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("--pipe") => {
            let name = args.next().unwrap_or_else(|| {
                eprintln!("gade-core: --pipe requires a pipe name");
                std::process::exit(2);
            });
            gade_core::server::run_pipe_session(&name)
        }
        Some(other) => {
            eprintln!("gade-core: unknown argument {other}");
            std::process::exit(2);
        }
        None => gade_core::server::run_stdio(),
    };

    if let Err(e) = result {
        eprintln!("gade-core: fatal: {e}");
        std::process::exit(1);
    }
}
