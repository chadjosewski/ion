//! Launcher with conformance providers pinned at launch policy surface version 2, for
//! scripts/check-launch-policy.sh. Not shipped.
#[path = "conformance/provider.rs"]
mod provider;

fn main() {
    provider::run(2);
}
