//! The schedule: rules about what plays when. `crate::program` follows it.

mod logic;
mod rules;
#[cfg(test)]
mod rules_tests;
mod service;
mod storage;
#[cfg(test)]
mod tests;

pub use logic::{Current, Logic};
pub use rules::Rules;
pub use service::service;
