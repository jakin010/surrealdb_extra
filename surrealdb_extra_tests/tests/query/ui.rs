#[test]
fn query_builder_rules_hold_at_compile_time() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass/query/*.rs");
    t.compile_fail("tests/ui/fail/query/*.rs");
}
