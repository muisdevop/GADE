//! `gade-core` — one process per open workspace (D-13).
//!
//! M0 speaks newline-delimited JSON on stdin/stdout. The transport moves to a named
//! pipe in M1 without changing the protocol, because the protocol is defined by
//! `protocol.rs` and not by the pipe.

fn main() {
    eprintln!(
        "gade-core {} (protocol {})",
        env!("CARGO_PKG_VERSION"),
        gade_core::protocol::PROTOCOL
    );
    if let Err(e) = gade_core::server::run() {
        eprintln!("gade-core: fatal: {e}");
        std::process::exit(1);
    }
}
