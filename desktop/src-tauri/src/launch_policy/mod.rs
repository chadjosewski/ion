//! The launch policy extension surface: providers that may refuse a launch,
//! stop a server or propose values.

pub(crate) mod decision;
pub(crate) mod record;

pub use decision::{
    Action, Decision, Finding, Outcome, Patch, Provenance, StopReason, WorkingRow, WorkingTable,
};
pub use record::{ConfigFile, EnvAction, LaunchRecord, RecordedArgs, RecordedEnv};
#[allow(unused_imports)] // the policy-stop latch in a later task compares launches by it
pub(crate) use record::fingerprint;

pub const SURFACE_VERSION: u32 = 1;
