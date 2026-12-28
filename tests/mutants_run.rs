//! `scripts/mutants-run.sh` decides the mutants job's verdict from `mutants.out/missed.txt` and
//! keeps a run of hung mutants inside a time budget. A stand-in `cargo` plays cargo-mutants.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const MISS: &str = "src/x.rs:1:1: replace f with ()\n";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/mutants-run.sh")
}

/// The directory holding the stand-in `cargo`; the script runs with only it and the system tools.
struct Stubs(PathBuf);

impl Stubs {
    fn path(&self) -> String {
        format!("{}:/usr/bin:/bin", self.0.display())
    }
}

struct Case {
    rc: i32,
    missed: Option<&'static str>,
    sleep: u32,
    ignore_term: bool,
    budget: String,
    passes: bool,
}

impl Case {
    fn new(rc: i32, missed: &'static str) -> Self {
        Case {
            rc,
            missed: Some(missed),
            sleep: 0,
            ignore_term: false,
            budget: "60".into(),
            passes: false,
        }
    }

    fn hanging(mut self, budget: &str) -> Self {
        self.sleep = 30;
        self.budget = budget.into();
        self
    }
}

struct Run {
    code: i32,
    status: Option<String>,
}

fn run(case: &Case) -> Run {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin dir");
    let cargo = bin.join("cargo");
    std::fs::write(
        &cargo,
        "#!/bin/bash\n\
         [ -n \"$STUB_WRITE\" ] && { mkdir -p mutants.out; printf '%s' \"$STUB_MISSED\" > mutants.out/missed.txt; }\n\
         [ -n \"$STUB_IGNORE_TERM\" ] && trap '' TERM\n\
         [ \"$STUB_SLEEP\" -gt 0 ] && { for ((i = 0; i < STUB_SLEEP; i++)); do sleep 1; done; }\n\
         exit \"$STUB_RC\"\n",
    )
    .expect("write stub");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let stubs = Stubs(bin);
    let mut cmd = Command::new("/bin/bash");
    cmd.arg(script())
        .current_dir(dir.path())
        .env_remove("MUTANTS_STATUS")
        .env_remove("MUTANTS_BUDGET_PASSES")
        .env("PATH", stubs.path())
        .env("STUB_RC", case.rc.to_string())
        .env("STUB_MISSED", case.missed.unwrap_or(""))
        .env("STUB_SLEEP", case.sleep.to_string())
        .env("MUTANTS_BUDGET", &case.budget)
        .env("MUTANTS_GRACE", "2");
    if case.missed.is_some() {
        cmd.env("STUB_WRITE", "1");
    }
    if case.ignore_term {
        cmd.env("STUB_IGNORE_TERM", "1");
    }
    if case.passes {
        cmd.env("MUTANTS_BUDGET_PASSES", "1");
    }
    let out = cmd.output().expect("run script");
    Run {
        code: out.status.code().unwrap_or(-1),
        status: std::fs::read_to_string(dir.path().join("mutants-run-status.txt"))
            .ok()
            .map(|s| s.trim().to_string()),
    }
}

#[test]
fn a_clean_run_passes() {
    let r = run(&Case::new(0, ""));
    assert_eq!((r.code, r.status.as_deref()), (0, Some("complete")));
}

#[test]
fn a_run_with_no_results_directory_passes_when_cargo_mutants_does() {
    let mut case = Case::new(0, "");
    case.missed = None;
    assert_eq!(run(&case).code, 0);
}

#[test]
fn timeouts_without_a_miss_pass() {
    let r = run(&Case::new(3, ""));
    assert_eq!((r.code, r.status.as_deref()), (0, Some("complete")));
}

#[test]
fn timeouts_do_not_hide_a_missed_mutant() {
    assert_eq!(run(&Case::new(3, MISS)).code, 2);
}

#[test]
fn a_missed_mutant_fails_whatever_the_exit_status() {
    assert_eq!(run(&Case::new(2, MISS)).code, 2);
    assert_eq!(run(&Case::new(0, MISS)).code, 2);
}

#[test]
fn exit_two_with_nothing_missed_is_a_fault() {
    assert_eq!(run(&Case::new(2, "")).code, 1);
}

#[test]
fn harness_faults_keep_their_code() {
    for rc in [1, 4, 5, 6, 70] {
        assert_eq!(run(&Case::new(rc, "")).code, rc);
    }
}

#[test]
fn a_budget_that_is_not_a_number_is_refused() {
    let mut case = Case::new(0, "");
    case.budget = "17m".into();
    assert_eq!(run(&case).code, 70);
}

#[test]
fn running_out_of_budget_is_not_a_pass_unless_the_caller_says_so() {
    let started = std::time::Instant::now();
    let r = run(&Case::new(0, "").hanging("1"));
    assert!(started.elapsed().as_secs() < 25, "the budget did not stop the run");
    assert_eq!((r.code, r.status.as_deref()), (124, Some("budget")));
}

#[test]
fn running_out_of_budget_passes_a_slice_with_nothing_missed() {
    let mut case = Case::new(0, "").hanging("1");
    case.passes = true;
    let r = run(&case);
    assert_eq!((r.code, r.status.as_deref()), (0, Some("budget")));
}

#[test]
fn running_out_of_budget_still_reports_what_was_missed() {
    let mut case = Case::new(0, MISS).hanging("1");
    case.passes = true;
    let r = run(&case);
    assert_eq!((r.code, r.status.as_deref()), (2, Some("budget")));
}

#[test]
fn a_process_that_ignores_term_is_killed() {
    let started = std::time::Instant::now();
    let mut case = Case::new(0, "").hanging("1");
    case.ignore_term = true;
    case.passes = true;
    let r = run(&case);
    assert!(started.elapsed().as_secs() < 25, "TERM was never escalated to KILL");
    assert_eq!((r.code, r.status.as_deref()), (0, Some("budget")));
}

fn unescape_anchor_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_line_anchored_exclusions(toml_text: &str) -> Vec<(String, usize, usize, String)> {
    let mut anchors = Vec::new();
    for line in toml_text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("'^") else {
            continue;
        };
        let Some(pattern) = rest.strip_suffix("$',").or_else(|| rest.strip_suffix("$'")) else {
            continue;
        };
        let mut parts = pattern.splitn(4, ':');
        let (Some(path_re), Some(line_s), Some(col_s), Some(desc)) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(line_no) = line_s.parse::<usize>() else {
            continue;
        };
        let Some(after_replace) = desc.trim_start().strip_prefix("replace ") else {
            continue;
        };
        let Some((token_re, _)) = after_replace.split_once(" with ") else {
            continue;
        };
        let path = path_re.replace("\\.", ".");
        let token = unescape_anchor_token(token_re);
        let col_list = col_s.trim_matches(|c| c == '(' || c == ')');
        for col_part in col_list.split('|') {
            if let Ok(col_no) = col_part.parse::<usize>() {
                anchors.push((path.clone(), line_no, col_no, token.clone()));
            }
        }
    }
    anchors
}

fn check_line_anchor(source: &str, line_no: usize, col_no: usize, token: &str) -> bool {
    source
        .lines()
        .nth(line_no.saturating_sub(1))
        .and_then(|line| line.get(col_no.saturating_sub(1)..))
        .is_some_and(|tail| tail.starts_with(token))
}

#[test]
fn mutants_toml_line_anchors_match_their_source_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let toml_text = std::fs::read_to_string(root.join(".cargo/mutants.toml")).expect("read .cargo/mutants.toml");
    let anchors = parse_line_anchored_exclusions(&toml_text);
    assert!(
        anchors.iter().any(|(p, _, _, _)| p == "src/pipeline.rs"),
        "expected anchored exclusions for src/pipeline.rs"
    );
    for (rel_path, line_no, col_no, token) in anchors {
        let source = std::fs::read_to_string(root.join(&rel_path)).expect("read anchored source");
        assert!(
            check_line_anchor(&source, line_no, col_no, &token),
            "anchor {rel_path}:{line_no}:{col_no} does not match token {token:?}"
        );
    }
}

#[test]
fn mutants_anchor_checker_rejects_shifted_line() {
    let sample = "fn f() {\n    let ok = a && b;\n}\n";
    assert!(check_line_anchor(sample, 2, 16, "&&"));
    assert!(!check_line_anchor(sample, 3, 16, "&&"));
}
