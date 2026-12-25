//! The light positions in use, and replacing them while the backend runs.

mod logic;
mod store;

pub use logic::{ReplaceError, replace_active_points};
pub use store::{PointsSource, PointsStore, StoreError, check};
