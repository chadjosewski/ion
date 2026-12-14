//! The desktop crate's reexports name ion-llm-core's single definitions, and
//! the two packages report the same version (the app version that Settings
//! shows comes from ion-llm-core).

use std::any::TypeId;

#[test]
fn extensions_is_the_core_type() {
    assert_eq!(
        TypeId::of::<ion_llm_lib::Extensions>(),
        TypeId::of::<ion_llm_core::launch_policy::Extensions>()
    );
}

#[test]
fn launch_policy_types_are_the_core_types() {
    assert_eq!(
        TypeId::of::<ion_llm_lib::launch_policy::LaunchRecord>(),
        TypeId::of::<ion_llm_core::launch_policy::LaunchRecord>()
    );
    assert_eq!(
        TypeId::of::<ion_llm_lib::launch_policy::Decision>(),
        TypeId::of::<ion_llm_core::launch_policy::Decision>()
    );
    assert_eq!(
        TypeId::of::<ion_llm_lib::launch_policy::Provenance>(),
        TypeId::of::<ion_llm_core::launch_policy::Provenance>()
    );
    assert_eq!(
        TypeId::of::<ion_llm_lib::launch_policy::ServerConfig>(),
        TypeId::of::<ion_llm_core::launch_policy::ServerConfig>()
    );
}

#[test]
fn the_desktop_and_core_versions_are_equal() {
    assert_eq!(env!("CARGO_PKG_VERSION"), ion_llm_core::PKG_VERSION);
}
