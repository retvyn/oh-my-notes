pub mod api;
mod client;
pub mod conflict;
#[cfg(not(target_family = "wasm"))]
pub mod deploy;
pub mod e2ee;
mod fake;
#[cfg(not(target_family = "wasm"))]
pub mod history;
#[cfg(not(target_family = "wasm"))]
pub mod live;
pub mod local;
pub mod object;
pub mod status;

pub use client::{Ahead, OhMyNotesCloud, Session, now};
pub use fake::FakeCloud;
pub use object::Kind;

#[cfg(test)]
mod tests;
