//! The launch policy extension surface: providers that may refuse a launch,
//! stop a server or propose values.

pub(crate) mod decision;

pub use decision::{
    Action, Decision, Finding, Outcome, Patch, Provenance, StopReason, WorkingRow, WorkingTable,
};

pub const SURFACE_VERSION: u32 = 1;
