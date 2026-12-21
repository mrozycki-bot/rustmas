mod logic;
mod service;
mod storage;
#[cfg(test)]
mod tests;

pub use logic::{Logic, LogicError};
pub use service::service;
use storage::Storage;
