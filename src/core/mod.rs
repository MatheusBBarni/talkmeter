//! State machine, shared types and cost math.
//!
//! Nothing here knows about GPUI, macOS or ElevenLabs.
//! Time always comes in as an argument, so tests never sleep.

pub mod audio;
pub mod balance;
pub mod cost;
pub mod machine;
pub mod overlay;
