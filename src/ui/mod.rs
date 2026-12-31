//! What the window is drawn with: its colours and sizes, its shapes, and the
//! controls the standard widgets do not cover. Nothing here knows about
//! copies.

pub mod fit;
pub mod focus;
pub mod hear;
pub mod look;
mod pen;
pub mod press;
pub mod rail;
pub mod reach;
pub mod shape;
pub mod still;
pub mod strip;
pub mod unfold;

pub use look::Look;
pub use press::{Press, Status};
