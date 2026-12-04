//! The desktop crate's reexports name herd-core's single definitions, and
//! the two packages report the same version (the app version that Settings
//! shows comes from herd-core).

use std::any::TypeId;

#[test]
fn extensions_is_the_core_type() {
    assert_eq!(
        TypeId::of::<herd_lib::Extensions>(),
        TypeId::of::<herd_core::launch_policy::Extensions>()
    );
}

#[test]
fn launch_policy_types_are_the_core_types() {
    assert_eq!(
        TypeId::of::<herd_lib::launch_policy::LaunchRecord>(),
        TypeId::of::<herd_core::launch_policy::LaunchRecord>()
    );
    assert_eq!(
        TypeId::of::<herd_lib::launch_policy::Decision>(),
        TypeId::of::<herd_core::launch_policy::Decision>()
    );
    assert_eq!(
        TypeId::of::<herd_lib::launch_policy::Provenance>(),
        TypeId::of::<herd_core::launch_policy::Provenance>()
    );
    assert_eq!(
        TypeId::of::<herd_lib::launch_policy::ServerConfig>(),
        TypeId::of::<herd_core::launch_policy::ServerConfig>()
    );
}

#[test]
fn the_desktop_and_core_versions_are_equal() {
    assert_eq!(env!("CARGO_PKG_VERSION"), herd_core::PKG_VERSION);
}
