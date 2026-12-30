mod failures;
mod logic;
mod service;
mod storage;
#[cfg(test)]
mod tests;

pub use failures::{publish_failure, publish_failures};
pub use logic::{Logic, LogicError};
pub use service::service;
use storage::Storage;
