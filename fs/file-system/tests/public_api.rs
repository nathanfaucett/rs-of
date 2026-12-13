#[test]
fn public_sync_api_requires_policy_and_hides_test_transport() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/metadata_sync_requires_policy.rs");
    cases.compile_fail("tests/ui/sync_peer_requires_policy.rs");
    cases.compile_fail("tests/ui/operation_control_has_no_default.rs");
    cases.compile_fail("tests/ui/memory_transport_is_not_public.rs");
}
