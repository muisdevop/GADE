//! OS abstraction layer (D-10).
//!
//! Nothing outside this crate may call an OS-specific API. Every `#[cfg(windows)]`
//! branch in the product belongs here, so that the post-1.0 macOS and Linux builds
//! are a matter of adding a branch rather than finding one.

pub mod fsx;

pub use fsx::{atomic_write, content_hash};
