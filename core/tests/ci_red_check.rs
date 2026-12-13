// Temporary test for DECISION #20's deliberate-red check. It exists only on the
// throwaway `ci-red-check` branch: it proves the workflow turns red on a real
// test failure. The branch is deleted after the check; it never reaches `main`.
#[test]
fn ci_turns_red_when_a_test_fails() {
    assert!(false, "deliberate failure: CI red-run check for issue #20");
}
