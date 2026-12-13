// Temporary test for DECISION #20's deliberate-red check. It exists only on the
// throwaway `ci-red-check` branch: it proves the workflow turns red on a real
// test failure. The branch is deleted after the check; it never reaches `main`.
#[test]
fn ci_turns_red_when_a_test_fails() {
    // black_box keeps clippy from folding this to a constant, so the red run
    // has to come from the test step, not from a lint.
    let failed = std::hint::black_box(false);
    assert!(failed, "deliberate failure: CI red-run check for issue #20");
}
