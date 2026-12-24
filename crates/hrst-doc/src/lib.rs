//! The Hrst document model.
//!
//! * [`program`]: what the building must achieve (rooms, areas, connections).
//!   This is what an AI writes. It contains no coordinates.
//! * [`building`]: the building itself, stored as a wall graph in whole
//!   millimetres. Rooms are not stored as shapes; they are derived from walls.

pub mod building;
pub mod program;

pub use building::*;
pub use program::*;
