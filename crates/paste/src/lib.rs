//! Passes `paste::paste!` on to `pastey`, its maintained fork.
//!
//! The root `Cargo.toml` puts this in place of the original for all
//! dependencies (RUSTSEC-2024-0436). Remove it once Leptos no longer needs it.

pub use pastey::paste;
