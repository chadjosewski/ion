//! The launch policy extension surface: providers that may refuse a launch,
//! stop a server or propose values.

use std::time::Duration;

pub(crate) mod crash;
pub(crate) mod decision;
pub(crate) mod lifecycle;
pub(crate) mod machine_policy;
pub(crate) mod pipeline;
pub(crate) mod record;
pub(crate) mod slots;
pub(crate) mod stop_record;
pub(crate) mod watch;

pub use crate::commands::server::ServerConfig;
pub use crate::engine::option_grammar::{OptionGrammar, OptionSpec};
pub use decision::{
    Action, Decision, Finding, Outcome, Patch, Provenance, StopReason, WorkingRow, WorkingTable,
    LIMIT_CHECKING_FILES, LIMIT_PROVIDER_FAILURE, LIMIT_REDUCED_CONTEXT, LIMIT_SETUP,
    LIMIT_UNMEASURED,
};
pub use lifecycle::{EngineProcess, LaunchEnd, LaunchLifecycle, PreparedStart};
pub(crate) use record::fingerprint;
pub use record::{ConfigFile, EnvAction, LaunchRecord, RecordedArgs, RecordedEnv, RecordedPreset};
pub use slots::{
    Admission, ChoiceOption, ControlCatalog, ControlDescriptor, ControlKind, ControlScope,
    EndSignal, ExtCommandSpec, ExtensionCommands, ExtensionValues, Extensions, LaunchAdvisor,
    LaunchView, MinRole, PreviewError, Proposal, Provider, Purpose, ReplacedServer, RestartLabel,
    RuntimeWatch, WatchContext, WatchEnd, MAX_BADGE_LABEL,
};
pub use stop_record::PolicyStop;

/// The newest launch policy surface version this ion supports. Version 3
/// records a Settings value that still holds ion's shipped default as
/// [`Provenance::IonDefault`] and lets a launch advisor replace it.
/// Providers that declare an earlier version keep the earlier surface: they
/// see such a value as Settings, and an advisor's proposal for any option
/// the launch already sets is refused.
///
/// Version 4 marks the rename of Herd to ion and adds no rule: a provider
/// that declares 4 gets version 3's rules. The rename changed, at every
/// version, the crate (`ion_llm_core`, and `ion_llm_lib` for the desktop
/// root), [`Provenance::Ion`] and [`Provenance::IonDefault`] (serialized
/// `ion` and `ion_default`, labelled "ion" and "ion default"), the reserved
/// extension id `ion`, the `source` of ion's own stops, the
/// `required-extensions.json` folders (`/etc/ion-llm` on Linux, `Ion` under
/// Application Support on macOS, and under Program Files on Windows, since
/// written `ion`, the same folder on NTFS), the
/// `com.ion-llm.app` data folders and the `[ion]` log prefix.
pub const SURFACE_VERSION: u32 = 4;

/// The first surface version whose providers see ion defaults, and whose
/// advisors may replace them.
pub(crate) const REPLACES_ION_DEFAULTS: u32 = 3;

/// How long ion waits for a provider's answer.
pub(crate) const PROVIDER_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_recheck_window_defaults_to_two_minutes_and_stays_bounded() {
        let window = |s| {
            Extensions::none()
                .with_recheck_window(Duration::from_secs(s))
                .recheck_window()
        };
        assert_eq!(
            Extensions::none().recheck_window(),
            Duration::from_secs(120)
        );
        assert_eq!(
            (window(1), window(300), window(3600)),
            (
                Duration::from_secs(10),
                Duration::from_secs(300),
                Duration::from_secs(600)
            )
        );
    }
    struct Named(&'static str, u32);
    impl Provider for Named {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            self.1
        }
    }
    impl Admission for Named {
        fn decide(&self, _: &LaunchView) -> Decision {
            Decision::admit()
        }
    }
    impl RuntimeWatch for Named {
        fn watch(&self, _: WatchContext) -> WatchEnd {
            WatchEnd::ServerEnded
        }
    }
    impl LaunchAdvisor for Named {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            Vec::new()
        }
    }
    #[test]
    fn registration_reports_zero_versions_and_accepts_advisors() {
        let rejected = Extensions::none().with_advisor(Arc::new(Named("example.zero", 0)));
        assert_eq!(rejected.registration_problems(), &["Launch policy extension \"example.zero\" is registered incorrectly: its surface version is 0, and versions start at 1.".to_string()]);
        assert!(rejected.extension_ids().is_empty() && !rejected.is_empty());
        let accepted =
            Extensions::none().with_advisor(Arc::new(Named("example.advisor", SURFACE_VERSION)));
        assert!(accepted.registration_problems().is_empty() && accepted.wants_grammar());
        assert_eq!(
            accepted.extension_ids().into_iter().collect::<Vec<_>>(),
            ["example.advisor"]
        );
    }
    #[test]
    fn ending_a_server_wakes_every_waiting_watch() {
        let end = Arc::new(EndSignal::new());
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let (sent, received) = std::sync::mpsc::channel();
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (end, barrier, sent) = (end.clone(), barrier.clone(), sent.clone());
            workers.push(std::thread::spawn(move || {
                let ctx = WatchContext::new(
                    1,
                    None,
                    Arc::new(LaunchView::for_test()),
                    Decision::admit(),
                    end,
                );
                barrier.wait();
                sent.send(ctx.wait_end(Duration::from_secs(5))).unwrap();
            }));
        }
        barrier.wait();
        end.signal();
        for _ in 0..2 {
            assert!(received.recv_timeout(Duration::from_secs(2)).unwrap());
        }
        for worker in workers {
            worker.join().unwrap();
        }
    }
    #[test]
    fn registration_checks_ids_and_surface_versions() {
        let ext = Extensions::none()
            .with_admission(Arc::new(Named("example.policy", SURFACE_VERSION)))
            .with_watch(Arc::new(Named("example.watch", 1)));
        assert!(ext.problems.is_empty() && ext.wants_grammar());
        assert_eq!(
            ext.extension_ids().into_iter().collect::<Vec<_>>(),
            ["example.policy", "example.watch"]
        );
        let bad = Extensions::none()
            .with_admission(Arc::new(Named("Bad Id", 1)))
            .with_watch(Arc::new(Named("example.future", SURFACE_VERSION + 1)));
        assert!(
            bad.problems.len() == 2 && bad.admission.is_empty() && bad.watches.is_empty(),
            "rejected providers are not registered"
        );
        assert_eq!(
            Extensions::none()
                .with_watch(Arc::new(Named("ion", 1)))
                .problems
                .len(),
            1,
            "ion names ion's own stops"
        );
        assert!(Extensions::none().is_empty() && !Extensions::none().wants_grammar());
        // Advisors built for any supported surface still register, each keeping the version it declared.
        let all = Extensions::none()
            .with_advisor(Arc::new(Named("example.v2", 2)))
            .with_advisor(Arc::new(Named("example.v3", 3)))
            .with_advisor(Arc::new(Named("example.v4", 4)));
        assert_eq!(SURFACE_VERSION, 4);
        assert!(all.problems.is_empty());
        assert_eq!(
            all.advisors
                .iter()
                .map(|a| (a.id.as_str(), a.version))
                .collect::<Vec<_>>(),
            [("example.v2", 2), ("example.v3", 3), ("example.v4", 4)]
        );
    }
    #[test]
    fn a_watch_context_sees_its_server_end() {
        let end = Arc::new(EndSignal::new());
        let ctx = WatchContext::new(
            7,
            Some(42),
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
            end.clone(),
        );
        assert!(!ctx.wait_end(std::time::Duration::from_millis(10)));
        end.signal();
        assert!(ctx.has_ended() && ctx.wait_end(std::time::Duration::from_secs(5)));
    }
}
