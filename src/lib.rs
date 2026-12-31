//! Talkmeter: dictation for macOS that shows what each phrase cost.

pub mod app;
pub mod core;
pub mod focus;
pub mod hotkey;
#[cfg(test)]
mod logs;
pub mod paste;
pub mod providers;
pub mod session;
pub mod storage;
