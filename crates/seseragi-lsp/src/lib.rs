mod capabilities;
mod diagnostics;
mod features;
mod model;
mod protocol;
mod server;
mod structure;
mod target_diagnostics;
mod workspace;

pub use server::{run, run_with_exit_code};

pub const SERVER_NAME: &str = "seseragi-lsp";
pub const SERVER_VERSION: &str = seseragi_release::TOOLCHAIN_VERSION;
pub const PROTOCOL_VERSION: u32 = 1;
pub const ANALYSIS_SCHEMA_VERSION: u32 = 1;
