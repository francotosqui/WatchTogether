pub mod app;
pub mod cli;
pub mod command;
pub mod compose;
pub mod config;
pub mod diagnostics;
pub mod installer;
mod interrupt;
pub mod jellyfin;
pub mod maintenance;
pub mod output;
pub mod paths;
pub mod rooms;
pub mod secrets;
pub mod setup;
pub mod state;
pub mod storage;
#[cfg(test)]
mod testing;
pub mod trust;
pub mod ui;
pub mod web;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const STATE_SCHEMA_VERSION: u32 = 1;
