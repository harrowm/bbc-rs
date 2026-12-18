//! A cycle-accurate BBC Micro Model B emulator, built on the `m6502` CPU crate.
pub use m6502 as cpu;
pub mod machine;
pub mod snapshot;
#[cfg(feature = "gui")]
pub mod ui;
