//! The capture API, driven over HTTP: the real services on a local port, with synthetic pictures.
//! Unless a test adds mock light controllers, there are none, as with `lights: []`.
//!
//! The ignored tests are run by hand: [`replay`] uses a historical capture, [`benchmark`] times
//! uploads. [`manual`] says where they write.

mod apply;
mod benchmark;
mod failures;
mod harness;
mod historical;
mod interrupted;
mod manual;
mod protocol;
mod replay;
mod review;
