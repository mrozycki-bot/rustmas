//! The active light positions, and replacing them while the backend runs.

mod logic;
mod service;
mod store;

pub use logic::{ReplaceError, center_active_points, replace_active_points};
pub use service::{replace_error_response, service};
pub use store::{PointsStore, StoreError};
