//! Turns a written brief into a building with the help of a language model.
//!
//! The model only ever writes a [`Program`]: rooms, sizes, connections and
//! sides. It never sees or chooses a coordinate. The solver does the layout,
//! and if that fails the model hears exactly why and may try again.

mod client;
pub use client::{Client, Settings};
