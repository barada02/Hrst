//! Pictures of a building, made without a GPU: a floor plan and a 3D view.

mod plan;
mod view;

pub use plan::{plan_png, plan_svg};
pub use view::view_png;
