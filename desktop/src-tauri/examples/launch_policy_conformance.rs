//! Launcher with conformance providers for scripts/check-launch-policy.sh. Not shipped.
use std::{sync::Arc, time::Duration};
use herd_lib::launch_policy::{Admission, Decision, LaunchView, Provider, RuntimeWatch, WatchContext, WatchEnd, SURFACE_VERSION};
struct Conformance(&'static str);
impl Provider for Conformance { fn extension_id(&self) -> &str { "conformance.check" } fn surface_version(&self) -> u32 { SURFACE_VERSION } }
impl Admission for Conformance { fn decide(&self, _: &LaunchView) -> Decision { match self.0 {
    "refuse" => Decision::refuse("Refused by the conformance check."), "malformed" => Decision::admit_watched(""),
    "slow" => { std::thread::sleep(Duration::from_secs(60)); Decision::admit() },
    "panic-admission" => panic!("conformance: admission panic"), _ => Decision::admit() } } }
impl RuntimeWatch for Conformance { fn watch(&self, ctx: WatchContext) -> WatchEnd {
    if ctx.wait_end(Duration::from_secs(2)) { return WatchEnd::ServerEnded; }
    panic!("conformance: watch panic while an engine runs") } }
fn main() {
    let mode = std::env::var("HERD_CONFORMANCE").unwrap_or_default();
    if mode == "none" { return herd_lib::run_with(herd_lib::Extensions::none()); }
    let mode = match mode.as_str() { "refuse" => "refuse", "malformed" => "malformed", "slow" => "slow", "panic-admission" => "panic-admission", _ => "watch-panic" };
    let provider = Arc::new(Conformance(mode));
    herd_lib::run_with(herd_lib::Extensions::none().with_admission(provider.clone()).with_watch(provider));
}
