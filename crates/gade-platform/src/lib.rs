//! OS abstraction layer (D-10).
//!
//! Nothing outside this crate may call an OS-specific API. Every `#[cfg(windows)]`
//! branch in the product belongs here, so that the post-1.0 macOS and Linux builds
//! are a matter of adding a branch rather than finding one.

pub mod computer;
pub mod fsx;
pub mod job;
pub mod paths;
pub mod pipe;
pub mod pty;
pub mod sandbox;
pub mod secrets;

pub use fsx::{atomic_write, content_hash};
pub use paths::{data_dir, global_db_path, workspace_db_path, workspace_root_hash};
pub use pipe::{dir_is_writable, PipeListener, PipeStream};
