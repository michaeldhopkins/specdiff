use assert_cmd::Command;
use std::path::Path;

fn run_fixture_diff(fixture: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
    let base = root.join("base");
    let head = root.join("head");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_specdiff"));
    cmd.env_clear();
    let assert = cmd
        .args([
            "--print",
            "--no-color",
            "--full-context",
            "--base-dir",
            base.to_str().expect("utf8 base"),
            "--head-dir",
            head.to_str().expect("utf8 head"),
        ])
        .assert()
        .success();

    String::from_utf8_lossy(&assert.get_output().stdout).into_owned()
}

#[test]
fn swift_fixture_reports_added_removed_renamed_moved_and_parameterized_changes() {
    let out = run_fixture_diff("swift");
    assert!(out.contains("AppTests::Cart"), "expected normalized path, got:\n{out}");
    assert!(out.contains("SyncsCartRemotely"), "expected added extension test, got:\n{out}");
    assert!(out.contains("RemovesLegacyCoupon"), "expected removed XCTest, got:\n{out}");
    assert!(
        out.contains("applies standard shipping rate (was applies shipping rate)"),
        "expected renamed XCTest, got:\n{out}"
    );
    assert!(out.contains("rejects expired card"), "expected removed Swift Testing spec, got:\n{out}");
    assert!(
        out.contains("applies promotional discount code (was applies discount code)"),
        "expected renamed Swift Testing spec, got:\n{out}"
    );
    assert!(
        out.contains("rounds currency totals [4 cases, was 3]"),
        "expected parameterized case delta, got:\n{out}"
    );
    assert!(out.contains("authorizes payment token"), "expected added Swift Testing spec, got:\n{out}");
    assert!(
        out.contains("handles empty cart cleanly!"),
        "expected backquoted Swift Testing spec, got:\n{out}"
    );
    assert!(out.contains("-      estimates domestic delivery"), "expected moved-out spec, got:\n{out}");
    assert!(out.contains("+        estimates domestic delivery"), "expected moved-in spec, got:\n{out}");
    assert!(!out.contains("BaseTestCase"), "base helper class with no tests should not appear:\n{out}");
}

#[test]
fn bats_fixture_reports_added_removed_renamed_and_moved_tests() {
    let out = run_fixture_diff("bats");
    assert!(out.contains("archive"), "expected archive file, got:\n{out}");
    assert!(out.contains("cli"), "expected cli file, got:\n{out}");
    assert!(out.contains("+    preserves file permissions"), "expected added @test, got:\n{out}");
    assert!(out.contains("+    supports dry run flag"), "expected added bats_test_function, got:\n{out}");
    assert!(out.contains("-    rejects missing source path"), "expected removed @test, got:\n{out}");
    assert!(
        out.contains("extracts archive to destination folder (was extracts archive to target folder)"),
        "expected renamed @test, got:\n{out}"
    );
    assert!(out.contains("-    lists archive members"), "expected moved-out test, got:\n{out}");
    assert!(out.contains("+    lists archive members"), "expected moved-in test, got:\n{out}");
}

#[test]
fn shell_fixture_reports_added_removed_renamed_moved_and_ignores_plain_helper() {
    let out = run_fixture_diff("shell");
    assert!(out.contains("config"), "expected config file, got:\n{out}");
    assert!(out.contains("smoke"), "expected extensionless smoke file, got:\n{out}");
    assert!(out.contains("+    resolves relative paths"), "expected added test, got:\n{out}");
    assert!(out.contains("-    rejects blank host"), "expected removed test, got:\n{out}");
    assert!(
        out.contains("parses env override file (was parses env override)"),
        "expected renamed test, got:\n{out}"
    );
    assert!(out.contains("-    ValidatesTimeout"), "expected moved-out test, got:\n{out}");
    assert!(out.contains("+    ValidatesTimeout"), "expected moved-in test, got:\n{out}");
    assert!(!out.contains("helper"), "plain helper script should produce no output:\n{out}");
    assert!(!out.contains("commented"), "comments must not be parsed as tests:\n{out}");
    assert!(!out.contains("echoed"), "echo strings must not be parsed as tests:\n{out}");
}

#[test]
fn shellspec_fixture_reports_added_removed_renamed_and_moved_specs() {
    let out = run_fixture_diff("shellspec");
    assert!(out.contains("formatter"), "expected formatter file, got:\n{out}");
    assert!(out.contains("+        renders level two heading"), "expected added spec, got:\n{out}");
    assert!(out.contains("-        strips trailing hashes"), "expected removed spec, got:\n{out}");
    assert!(
        out.contains("normalizes extra whitespace in title (was normalizes whitespace in title)"),
        "expected renamed spec, got:\n{out}"
    );
    assert!(out.contains("-        escapes angle brackets"), "expected moved-out spec, got:\n{out}");
    assert!(out.contains("+        escapes angle brackets"), "expected moved-in spec, got:\n{out}");
}

fn run_dir_diff(base: &Path, head: &Path) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_specdiff"));
    cmd.env_clear();
    let assert = cmd
        .args([
            "--print",
            "--no-color",
            "--full-context",
            "--base-dir",
            base.to_str().expect("utf8 base"),
            "--head-dir",
            head.to_str().expect("utf8 head"),
        ])
        .assert()
        .success();

    String::from_utf8_lossy(&assert.get_output().stdout).into_owned()
}

#[test]
fn swift_cli_handles_tricky_real_world_syntax() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("base");
    let head = dir.path().join("head");
    std::fs::create_dir_all(&base).expect("base");
    std::fs::create_dir_all(head.join("Tests/AppTests")).expect("swift dir");

    std::fs::write(
        head.join("Tests/AppTests/TrickyTests.swift"),
        r###"import XCTest
import Testing

/* outer /* inner */ func testHiddenInNestedComment() {} */

class GenericBase<T>: XCTestCase {
    func testInherited() {}
    func testOverridden() {}
}

final class ConcreteTests: GenericBase<String> {
    func testRawStrings() {
        let a = #" } func testFakeRaw() {} "#
        let b = """
        }
        func testFakeMulti() {}
        """
        _ = (a, b)
    }
    override func testOverridden() {}
    #if DEBUG
    func testDebugOnly() async throws {}
    #endif
}

@Suite(#"Raw Suite "Name""#)
struct RawSuite {
    @Test(/* leading */ "commented dict", arguments: ["a": 1, "b": 2, "c": 3])
    func dictCase(k: String, v: Int) {}

    @Test("""
        multiline display
        second line
        """)
    func multiLineDisplay() {}

    struct Nested {
        @Test func innerDirect() {}
    }
}

extension RawSuite.Nested {
    @Test func innerFromExtension() {}
}
"###,
    )
    .expect("write swift");

    let out = run_dir_diff(&base, &head);
    assert!(out.contains("ConcreteTests"), "generic subclass missing:\n{out}");
    assert_eq!(out.matches("Overridden").count(), 2, "override should appear once per class:\n{out}");
    assert!(out.contains("DebugOnly"), "#if method missing:\n{out}");
    assert!(out.contains(r#"Raw Suite "Name""#), "raw suite name missing:\n{out}");
    assert!(out.contains("commented dict [3 cases]"), "commented dict args missing:\n{out}");
    assert!(out.contains("multiline display second line"), "multiline display missing:\n{out}");
    assert!(out.contains("innerFromExtension"), "qualified nested extension missing:\n{out}");
    assert!(!out.contains("RawSuite.Nested"), "qualified nested extension should not orphan:\n{out}");
    assert!(!out.contains("HiddenInNestedComment"), "nested comment invented test:\n{out}");
    assert!(!out.contains("FakeRaw"), "raw string invented test:\n{out}");
    assert!(!out.contains("FakeMulti"), "multiline string invented test:\n{out}");
}

#[test]
fn shell_cli_handles_tricky_real_world_syntax() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("base");
    let head = dir.path().join("head");
    std::fs::create_dir_all(&base).expect("base");
    std::fs::create_dir_all(head.join("tests")).expect("tests dir");
    std::fs::create_dir_all(head.join("spec")).expect("spec dir");

    std::fs::write(
        head.join("tests/tricky_test.sh"),
        r#"#!/usr/bin/env bash
cat <<'EOF' > /dev/null
test_fake_in_heredoc() { true; }
EOF

test_case_and_arith() {
  local x="test_a"
  case "$x" in
    (test_*) n=$(( 1 << 3 ));;
    *) n=0;;
  esac
  [ "$n" -eq 8 ]
}

test_quoted_braces() {
  local s="line1
}
test_fake_in_string() { true; }
"
  [ -n "$s" ]
}
"#,
    )
    .expect("write shell");

    std::fs::write(
        head.join("tests/noext_check"),
        "#!/usr/bin/env -S bash -e\ntest_extensionless_runs() {\n  true\n}\n",
    )
    .expect("write extensionless");

    std::fs::write(
        head.join("spec/tricky_spec.sh"),
        r#"Describe 'Tricky'
  Data <<'EOF'
    It 'fake in suite data'
    End
EOF

  Context
    BeforeEach 'setup_alt'
    It 'inside anonymous context'
      Data <<< "payload"
      When call cat
      The output should eq "payload"
    End
  End

  It 'survives redirected data'
    Data <<'EOF'
      End
EOF
    When call cat
  End
End
"#,
    )
    .expect("write shellspec");

    let out = run_dir_diff(&base, &head);
    assert!(out.contains("case and arith"), "shell case/arith missing:\n{out}");
    assert!(out.contains("quoted braces"), "shell quoted braces missing:\n{out}");
    assert!(out.contains("extensionless runs"), "extensionless shell missing:\n{out}");
    assert!(!out.contains("fake in heredoc"), "heredoc invented test:\n{out}");
    assert!(!out.contains("fake in string"), "string invented test:\n{out}");
    assert!(out.contains("inside anonymous context"), "anonymous Context spec missing:\n{out}");
    assert!(out.contains("survives redirected data"), "redirected Data swallowed spec:\n{out}");
    assert!(!out.contains("fake in suite data"), "Data heredoc invented test:\n{out}");
}

#[test]
fn shell_cli_diffs_helper_reporter_scripts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("base");
    let head = dir.path().join("head");
    std::fs::create_dir_all(base.join("tests")).expect("base tests");
    std::fs::create_dir_all(head.join("tests")).expect("head tests");

    std::fs::write(
        base.join("tests/runner-test.sh"),
        r#"#!/usr/bin/env bash
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; failures=$((failures + 1)); }
expect() { if [ "$2" = 0 ]; then ok "$1"; else bad "$1"; fi; }
assert_eq() { local got="$1" want="$2" msg="$3"; if [ "$got" = "$want" ]; then ok "$msg"; else bad "$msg"; fi; }

echo "== core"
expect "missing file is refused" 0
assert_eq 1 1 "keeps the input order"
if true; then ok "logs the target path"; else bad "logs the target path"; fi
"#,
    )
    .expect("write base");

    std::fs::write(
        head.join("tests/runner-test.sh"),
        r#"#!/usr/bin/env bash
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; failures=$((failures + 1)); }
expect() { if [ "$2" = 0 ]; then ok "$1"; else bad "$1"; fi; }
assert_eq() { local got="$1" want="$2" msg="$3"; if [ "$got" = "$want" ]; then ok "$msg"; else bad "$msg"; fi; }

echo "== core"
expect "a missing file is refused" 0
assert_eq 1 1 "keeps the sorted order"
bad "reports invalid header"
"#,
    )
    .expect("write head");

    std::fs::write(
        head.join("tests/not-a-reporter-test.sh"),
        r#"#!/usr/bin/env bash
check() { echo "running $1"; }
check "should stay hidden"
"#,
    )
    .expect("write non-reporter");

    let out = run_dir_diff(&base, &head);
    assert!(out.contains("runner"), "expected runner file:\n{out}");
    assert!(
        out.contains("a missing file is refused (was missing file is refused)"),
        "expected renamed spec:\n{out}"
    );
    assert!(
        out.contains("keeps the sorted order (was keeps the input order)"),
        "expected renamed assert_eq spec:\n{out}"
    );
    assert!(out.contains("-    logs the target path"), "expected removed paired spec:\n{out}");
    assert!(out.contains("+    reports invalid header"), "expected added fail-only spec:\n{out}");
    assert!(!out.contains("should stay hidden"), "non-reporter check should be ignored:\n{out}");
}
