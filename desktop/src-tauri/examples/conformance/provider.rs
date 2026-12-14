//! Conformance providers shared by the launch_policy_conformance_v2 and
//! launch_policy_conformance_v3 launchers, which differ only in the surface
//! version the providers declare. Not shipped.
use ion_llm_lib::launch_policy::{
    Admission, Decision, LaunchAdvisor, LaunchRecord, LaunchView, PreviewError, Proposal,
    Provenance, Provider, RuntimeWatch, StopReason, WatchContext, WatchEnd,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

struct Conformance {
    mode: &'static str,
    version: u32,
    /// What the advisor's preview gave, for admission to compare with the launch Herd assembled.
    preview: Mutex<Option<Result<LaunchRecord, PreviewError>>>,
}

fn values_visible(launch: &LaunchView) -> bool {
    launch
        .settings
        .get("conformance.check")
        .and_then(|v| v.get("settings_marker"))
        .and_then(|v| v.as_str())
        == Some("from-settings")
        && launch
            .config
            .extensions
            .get("conformance.check")
            .and_then(|v| v.get("preset_marker"))
            .and_then(|v| v.as_str())
            == Some("from-preset")
}

/// Whether the record the provider was given holds a Herd default: never
/// before surface version 3, and as HERD_CONFORMANCE_HERD_DEFAULT says
/// ("seen" or "unseen") when it is set.
fn ion_defaults_as_expected(version: u32, record: &LaunchRecord) -> bool {
    let seen = record
        .args
        .iter()
        .any(|group| group.provenance == Provenance::IonDefault);
    match std::env::var("HERD_CONFORMANCE_HERD_DEFAULT")
        .ok()
        .as_deref()
    {
        _ if version < 3 && seen => false,
        Some("seen") => seen,
        Some("unseen") => !seen,
        _ => true,
    }
}

/// The proposal the "propose" mode makes: HERD_CONFORMANCE_PROPOSAL's words, the option first.
fn proposals() -> Vec<Proposal> {
    let words = std::env::var("HERD_CONFORMANCE_PROPOSAL").expect("fixture proposal");
    let mut words = words.split_whitespace().map(String::from);
    let option = words.next().expect("fixture proposal option");
    vec![Proposal::new(
        option,
        words.collect(),
        "Conformance proposal.",
    )]
}

impl Provider for Conformance {
    fn extension_id(&self) -> &str {
        "conformance.check"
    }
    fn surface_version(&self) -> u32 {
        self.version
    }
}
impl Admission for Conformance {
    fn decide(&self, launch: &LaunchView) -> Decision {
        match self.mode {
    "refuse" => Decision::refuse("Refused by the conformance check."), "malformed" => Decision::admit_watched(""),
    "slow" => { std::thread::sleep(Duration::from_secs(60)); Decision::admit() },
    "slow-panic" => { std::thread::sleep(Duration::from_secs(42)); panic!("conformance: timed-out admission panic") },
    "panic-admission" => panic!("conformance: admission panic"),
    "panic-record-failure" => {
        // This executable is a fixture. Refuse any destination outside the
        // harness-created temporary home rather than modifying a user path.
        let pidfile = std::path::PathBuf::from(std::env::var_os("HERD_FAKE_ENGINE_PID").expect("fixture pid path"));
        let task_home = pidfile.parent().unwrap().canonicalize().unwrap();
        assert!(task_home.file_name().unwrap().to_string_lossy().starts_with("herd-policy-conformance-"));
        let destination = std::path::PathBuf::from(std::env::var_os("HERD_CONFORMANCE_BLOCK_STOP_PATH").expect("fixture stop path"));
        assert_eq!(destination.file_name().unwrap(), "policy-stop.json");
        assert!(destination.parent().unwrap().canonicalize().unwrap().starts_with(&task_home));
        std::fs::create_dir(destination).unwrap();
        panic!("conformance: stop destination is now a directory")
    },
    "watch-stop" | "watch-panic" => Decision::admit_watched("conformance.check"),
    "extension-values" if values_visible(launch) => Decision::admit_watched("conformance.check"),
    "extension-values" => Decision::refuse("Conformance extension values missing from admission."),
    "propose" if !ion_defaults_as_expected(self.version, &launch.record) =>
        Decision::refuse("Conformance admission saw Herd defaults other than its surface version describes."),
    "propose" => match self.preview.lock().unwrap().take() {
        Some(Ok(record)) if record == launch.record => Decision::admit(),
        Some(Ok(_)) => Decision::refuse("Conformance preview differs from the launch Herd assembled."),
        Some(Err(_)) => Decision::refuse("Conformance preview refused a proposal Herd applied."),
        None => Decision::refuse("Conformance advisor was not asked before admission."),
    },
    _ => Decision::admit() }
    }
    // The desktop polls this while a launch form is open; the launcher never asks. The
    // version 3 provider answers a fixed token, the version 2 one keeps the default.
    fn recheck_token(&self) -> Option<u64> {
        (self.version >= 3).then_some(1)
    }
}
impl LaunchAdvisor for Conformance {
    fn propose(&self, launch: &LaunchView) -> Vec<Proposal> {
        if self.mode != "propose" {
            return vec![Proposal::new(
                "--threads",
                vec!["1".into()],
                "Conformance help recovery.",
            )];
        }
        let proposals = proposals();
        *self.preview.lock().unwrap() = Some(launch.preview(self, &proposals));
        proposals
    }
}
impl RuntimeWatch for Conformance {
    fn watch(&self, ctx: WatchContext) -> WatchEnd {
        if ctx.wait_end(Duration::from_secs(2)) {
            return WatchEnd::ServerEnded;
        }
        if self.mode == "watch-stop" {
            return WatchEnd::Stop(StopReason::new("Conformance requested stop."));
        }
        if self.mode == "extension-values" {
            return WatchEnd::Stop(StopReason::new(if values_visible(&ctx.launch) {
                "Conformance extension values reached admission and watch."
            } else {
                "Conformance extension values missing from watch."
            }));
        }
        panic!("conformance: watch panic while an engine runs")
    }
}

/// Runs the launcher with the providers HERD_CONFORMANCE names, each declaring `version`.
pub fn run(version: u32) {
    let mode = std::env::var("HERD_CONFORMANCE").unwrap_or_default();
    if mode == "none" {
        return ion_llm_lib::run_with(ion_llm_lib::Extensions::none());
    }
    let mode = match mode.as_str() {
        "refuse" => "refuse",
        "malformed" => "malformed",
        "slow" => "slow",
        "slow-panic" => "slow-panic",
        "panic-admission" => "panic-admission",
        "panic-record-failure" => "panic-record-failure",
        "watch-stop" => "watch-stop",
        "help-recovery" => "help-recovery",
        "watch-panic" => "watch-panic",
        "extension-values" => "extension-values",
        "propose" => "propose",
        _ => panic!("unknown conformance mode"),
    };
    let provider = Arc::new(Conformance {
        mode,
        version,
        preview: Mutex::new(None),
    });
    let extensions = ion_llm_lib::Extensions::none().with_admission(provider.clone());
    let extensions = if mode == "help-recovery" || mode == "propose" {
        extensions.with_advisor(provider)
    } else if mode.starts_with("watch-") || mode == "extension-values" {
        extensions.with_watch(provider)
    } else {
        extensions
    };
    ion_llm_lib::run_with(extensions);
}
