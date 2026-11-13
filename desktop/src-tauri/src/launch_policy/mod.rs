//! The launch policy extension surface: providers that may refuse a launch,
//! stop a server or propose values.

use std::time::Duration;

pub(crate) mod decision;
pub(crate) mod machine_policy;
pub(crate) mod pipeline;
pub(crate) mod record;
pub(crate) mod slots;
pub(crate) mod watch;

pub use crate::commands::server::ServerConfig;
pub use crate::engine::option_grammar::{OptionGrammar, OptionSpec};
pub use decision::{
    Action, Decision, Finding, Outcome, Patch, Provenance, StopReason, WorkingRow, WorkingTable,
};
pub use record::{ConfigFile, EnvAction, LaunchRecord, RecordedArgs, RecordedEnv};
#[allow(unused_imports)] // the policy-stop latch in a later task compares launches by it
pub(crate) use record::fingerprint;
pub use slots::{
    Admission, ChoiceOption, ControlCatalog, ControlDescriptor, ControlKind, ControlScope,
    EndSignal, ExtCommandSpec, ExtensionCommands, ExtensionValues, Extensions, LaunchAdvisor,
    LaunchView, MinRole, Proposal, Provider, Purpose, ReplacedServer, RestartLabel, RuntimeWatch,
    WatchContext, WatchEnd,
};

pub const SURFACE_VERSION: u32 = 1;

/// How long Herd waits for a provider's answer.
pub(crate) const PROVIDER_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_recheck_window_defaults_to_two_minutes_and_stays_bounded() {
        let window = |s| Extensions::none().with_recheck_window(Duration::from_secs(s)).recheck_window();
        assert_eq!(Extensions::none().recheck_window(), Duration::from_secs(120));
        assert_eq!((window(1), window(300), window(3600)), (Duration::from_secs(10), Duration::from_secs(300), Duration::from_secs(600)));
    }
    struct Named(&'static str, u32);
    impl Provider for Named { fn extension_id(&self) -> &str { self.0 } fn surface_version(&self) -> u32 { self.1 } }
    impl Admission for Named { fn decide(&self, _: &LaunchView) -> Decision { Decision::admit() } }
    impl RuntimeWatch for Named { fn watch(&self, _: WatchContext) -> WatchEnd { WatchEnd::ServerEnded } }
    #[test]
    fn registration_checks_ids_and_surface_versions() {
        let ext = Extensions::none().with_admission(Arc::new(Named("example.policy", SURFACE_VERSION))).with_watch(Arc::new(Named("example.watch", 1)));
        assert!(ext.problems.is_empty() && ext.wants_grammar());
        assert_eq!(ext.extension_ids().into_iter().collect::<Vec<_>>(), ["example.policy", "example.watch"]);
        let bad = Extensions::none().with_admission(Arc::new(Named("Bad Id", 1))).with_watch(Arc::new(Named("example.future", SURFACE_VERSION + 1)));
        assert!(bad.problems.len() == 2 && bad.admission.is_empty() && bad.watches.is_empty(), "rejected providers are not registered");
        assert_eq!(Extensions::none().with_watch(Arc::new(Named("herd", 1))).problems.len(), 1, "herd names Herd's own stops");
        assert!(Extensions::none().is_empty() && !Extensions::none().wants_grammar());
    }
    #[test]
    fn a_watch_context_sees_its_server_end() {
        let end = Arc::new(EndSignal::new());
        let ctx = WatchContext::new(7, Some(42), Arc::new(LaunchView::for_test()), Decision::admit(), end.clone());
        assert!(!ctx.wait_end(std::time::Duration::from_millis(10)));
        end.signal();
        assert!(ctx.has_ended() && ctx.wait_end(std::time::Duration::from_secs(5)));
    }
}
