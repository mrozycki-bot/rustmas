//! The capture API, driven over HTTP: the real services on a local port, with synthetic pictures.
//! Unless a test adds mock light controllers, there are none, as with `lights: []`.

mod apply;
mod failures;
mod harness;
mod interrupted;
mod protocol;
mod review;
