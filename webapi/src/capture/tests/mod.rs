//! The capture API, driven over HTTP: the real services on a local port, with synthetic pictures.
//! Unless a test adds mock light controllers, there are none, as with `lights: []`.
//!
//! The ignored tests are run by hand: [`replay`] uses a historical capture, [`benchmark`] times
//! uploads. [`manual`] says where they write.

pub mod apply;
mod benchmark;
mod failures;
pub mod harness;
mod historical;
mod import;
mod interrupted;
mod manage;
mod manual;
mod pictures;
mod positions;
mod protocol;
mod recalculation;
mod replay;
mod review;
mod trunk;
