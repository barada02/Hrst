//! Turns a [`Program`](hrst_doc::Program) (intent) into buildings (geometry).
//!
//! * [`search`] finds room arrangements by simulated annealing.
//! * [`openings`] adds doors, passages and windows to an arrangement.
//! * [`check`] judges a finished building from its walls alone. It shares no
//!   code with the search, so it can catch the search being wrong.

pub mod check;
mod openings;
mod search;

pub use check::{Check, Report, check};
pub use search::{Config, Layout, solve, space_hint};

/// Wall thicknesses in mm.
pub const EXTERIOR: i32 = 300;
pub const INTERIOR: i32 = 120;
pub const STOREY_HEIGHT: i32 = 2700;
