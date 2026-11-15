//! Launcher with conformance providers for scripts/check-launch-policy.sh. Not shipped.
use std::{sync::Arc, time::Duration};
use herd_lib::launch_policy::{Admission, Decision, LaunchAdvisor, LaunchView, Proposal, Provider, RuntimeWatch, StopReason, WatchContext, WatchEnd, SURFACE_VERSION};
struct Conformance(&'static str);
fn values_visible(launch: &LaunchView) -> bool {
    launch.settings.get("conformance.check").and_then(|v| v.get("settings_marker")).and_then(|v| v.as_str()) == Some("from-settings")
        && launch.config.extensions.get("conformance.check").and_then(|v| v.get("preset_marker")).and_then(|v| v.as_str()) == Some("from-preset")
}
impl Provider for Conformance { fn extension_id(&self) -> &str { "conformance.check" } fn surface_version(&self) -> u32 { SURFACE_VERSION } }
impl Admission for Conformance { fn decide(&self, launch: &LaunchView) -> Decision { match self.0 {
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
    _ => Decision::admit() } } }
impl LaunchAdvisor for Conformance { fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
    vec![Proposal::new("--threads", vec!["1".into()], "Conformance help recovery.")]
} }
impl RuntimeWatch for Conformance { fn watch(&self, ctx: WatchContext) -> WatchEnd {
    if ctx.wait_end(Duration::from_secs(2)) { return WatchEnd::ServerEnded; }
    if self.0 == "watch-stop" { return WatchEnd::Stop(StopReason::new("Conformance requested stop.")); }
    if self.0 == "extension-values" {
        return WatchEnd::Stop(StopReason::new(if values_visible(&ctx.launch) {
            "Conformance extension values reached admission and watch."
        } else { "Conformance extension values missing from watch." }));
    }
    panic!("conformance: watch panic while an engine runs") } }
fn main() {
    let mode = std::env::var("HERD_CONFORMANCE").unwrap_or_default();
    if mode == "none" { return herd_lib::run_with(herd_lib::Extensions::none()); }
    let mode = match mode.as_str() { "refuse" => "refuse", "malformed" => "malformed", "slow" => "slow", "slow-panic" => "slow-panic", "panic-admission" => "panic-admission", "panic-record-failure" => "panic-record-failure", "watch-stop" => "watch-stop", "help-recovery" => "help-recovery", "watch-panic" => "watch-panic", "extension-values" => "extension-values", _ => panic!("unknown conformance mode") };
    let provider = Arc::new(Conformance(mode));
    let extensions = herd_lib::Extensions::none().with_admission(provider.clone());
    let extensions = if mode == "help-recovery" { extensions.with_advisor(provider) }
        else if mode.starts_with("watch-") || mode == "extension-values" { extensions.with_watch(provider) }
        else { extensions };
    herd_lib::run_with(extensions);
}
