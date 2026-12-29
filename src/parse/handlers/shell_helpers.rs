use crate::parse::SpecNode;
use crate::parse::engine::node_text;
use crate::parse::handlers::shell::{command_arguments, command_name_text, extract_bash_arg_text, is_non_code_bash_node};
use crate::parse::handlers::shell_analyze::{ArgFlow, FunctionSummary, collect_function_summaries, collect_top_level_ansi_vars};
use crate::parse::handlers::shell_print::ParamRef;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(crate) fn parse_shell_helpers(root: Node, source: &str) -> Vec<SpecNode> {
    let mut base_vars = HashMap::new();
    collect_top_level_ansi_vars(root, source, &mut base_vars);

    let mut summaries: HashMap<String, FunctionSummary> = HashMap::new();
    let mut fn_order: Vec<String> = Vec::new();
    collect_function_summaries(root, source, &base_vars, &mut summaries, &mut fn_order);
    if summaries.is_empty() {
        return Vec::new();
    }

    let reporters = resolve_reporters(&summaries, &fn_order);
    if reporters.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    collect_spec_calls(root, source, &reporters, &mut out);
    out
}

fn resolve_reporters(summaries: &HashMap<String, FunctionSummary>, fn_order: &[String]) -> HashMap<String, ParamRef> {
    let mut reporters: HashMap<String, ParamRef> = HashMap::new();
    for name in fn_order {
        if let Some(summary) = summaries.get(name)
            && !summary.direct_prints.is_empty()
            && let Some(param) = choose_param(&summary.direct_prints)
        {
            reporters.insert(name.clone(), param);
        }
    }

    loop {
        let mut changed = false;
        for name in fn_order {
            if reporters.contains_key(name) {
                continue;
            }
            let Some(summary) = summaries.get(name) else {
                continue;
            };
            let mut evidences = Vec::new();
            for call in &summary.calls {
                if let Some(&callee_param) = reporters.get(&call.callee)
                    && let Some(mapped) = map_callee_param(&call.args, callee_param)
                {
                    evidences.push(mapped);
                }
            }
            if let Some(param) = choose_param(&evidences) {
                reporters.insert(name.clone(), param);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    reporters
}

fn map_callee_param(args: &[ArgFlow], callee_param: ParamRef) -> Option<Vec<ParamRef>> {
    match callee_param {
        ParamRef::Pos(pos) => {
            let target = pos.checked_sub(1)?;
            if let Some(arg) = args.get(target) {
                match arg.exact {
                    Some(ParamRef::Pos(k)) => return Some(vec![ParamRef::Pos(k)]),
                    Some(ParamRef::Rest(start)) => return Some(vec![ParamRef::Pos(start)]),
                    None if !arg.mentioned.is_empty() => return Some(arg.mentioned.clone()),
                    None => {}
                }
            }
            for (j, arg) in args.iter().enumerate().take(target) {
                if let Some(ParamRef::Rest(start)) = arg.exact {
                    return Some(vec![ParamRef::Pos(start + (target - j))]);
                }
            }
            None
        }
        ParamRef::Rest(start) => {
            let target = start.checked_sub(1)?;
            if let Some(arg) = args.get(target) {
                if let Some(exact) = arg.exact {
                    return Some(vec![exact]);
                }
                if !arg.mentioned.is_empty() {
                    return Some(arg.mentioned.clone());
                }
            }
            for (j, arg) in args.iter().enumerate().take(target) {
                if let Some(ParamRef::Rest(k)) = arg.exact {
                    return Some(vec![ParamRef::Rest(k + (target - j))]);
                }
            }
            None
        }
    }
}

fn choose_param(evidences: &[Vec<ParamRef>]) -> Option<ParamRef> {
    let first = evidences.first()?;
    if let Some(&shared) = first.iter().find(|p| evidences[1..].iter().all(|ev| ev.contains(p))) {
        return Some(shared);
    }
    first.first().copied()
}

fn collect_spec_calls(node: Node, source: &str, reporters: &HashMap<String, ParamRef>, out: &mut Vec<SpecNode>) {
    if is_non_code_bash_node(node.kind()) {
        return;
    }
    match node.kind() {
        "function_definition" => {
            if let Some(name_node) = node.child_by_field_name("name")
                && let Some(name) = node_text(name_node, source)
                && reporters.contains_key(&name)
            {
                return;
            }
            if let Some(body) = node.child_by_field_name("body") {
                collect_spec_calls(body, source, reporters, out);
            }
        }
        "if_statement" => collect_if_specs(node, source, reporters, out),
        "list" => collect_list_specs(node, source, reporters, out),
        "command" => {
            if let Some(cmd_name) = command_name_text(node, source)
                && let Some(&param_ref) = reporters.get(&cmd_name)
                && let Some(spec_name) = extract_spec_name(&command_arguments(node), param_ref, source)
                && !spec_name.is_empty()
            {
                out.push(SpecNode::spec(spec_name, node.start_position().row + 1));
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                collect_spec_calls(child, source, reporters, out);
            }
        }
    }
}

fn collect_if_specs(node: Node, source: &str, reporters: &HashMap<String, ParamRef>, out: &mut Vec<SpecNode>) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut then_specs = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "elif_clause" | "else_clause" => {
                let mut branch_specs = Vec::new();
                let mut bc = child.walk();
                for sub in child.children(&mut bc) {
                    collect_spec_calls(sub, source, reporters, &mut branch_specs);
                }
                let mut branch_names = Vec::new();
                for spec in branch_specs {
                    branch_names.push(spec.name.clone());
                    if !seen.contains(&spec.name) {
                        out.push(spec);
                    }
                }
                seen.extend(branch_names);
            }
            _ => {
                collect_spec_calls(child, source, reporters, &mut then_specs);
                if !then_specs.is_empty() {
                    for spec in then_specs.drain(..) {
                        seen.insert(spec.name.clone());
                        out.push(spec);
                    }
                }
            }
        }
    }
}

fn collect_list_specs(node: Node, source: &str, reporters: &HashMap<String, ParamRef>, out: &mut Vec<SpecNode>) {
    let mut is_or = false;
    let mut named_children = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            if node_text(child, source).as_deref() == Some("||") {
                is_or = true;
            }
        } else {
            named_children.push(child);
        }
    }
    if is_or && named_children.len() == 2 {
        let mut lhs_specs = Vec::new();
        collect_spec_calls(named_children[0], source, reporters, &mut lhs_specs);
        let lhs_names: HashSet<String> = lhs_specs.iter().map(|s| s.name.clone()).collect();
        out.extend(lhs_specs);
        let mut rhs_specs = Vec::new();
        collect_spec_calls(named_children[1], source, reporters, &mut rhs_specs);
        for spec in rhs_specs {
            if !lhs_names.contains(&spec.name) {
                out.push(spec);
            }
        }
    } else {
        for child in named_children {
            collect_spec_calls(child, source, reporters, out);
        }
    }
}

fn extract_spec_name(args: &[Node], param_ref: ParamRef, source: &str) -> Option<String> {
    match param_ref {
        ParamRef::Pos(pos) => {
            let arg = *args.get(pos.checked_sub(1)?)?;
            extract_bash_arg_text(arg, source)
        }
        ParamRef::Rest(start) => {
            let rest = args.get(start.checked_sub(1)?..)?;
            let joined = rest.iter().filter_map(|a| extract_bash_arg_text(*a, source)).collect::<Vec<_>>().join(" ");
            Some(joined)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::SpecKind;
    use crate::parse::engine::parse_file;
    use crate::parse::registry::{FrameworkDef, all_frameworks, frameworks_for_file};
    use proptest::prelude::*;
    use std::path::Path;
    use tree_sitter::Parser;

    fn fw(name: &str) -> &'static FrameworkDef {
        all_frameworks().iter().find(|f| f.name == name).expect("framework")
    }

    fn parse(framework: &str, path: &str, source: &str) -> Vec<SpecNode> {
        parse_file(source, path, fw(framework)).map(|t| t.root).unwrap_or_default()
    }

    fn names(nodes: &[SpecNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    fn count_command_nodes(node: Node) -> usize {
        let mut count = usize::from(node.kind() == "command");
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            count += count_command_nodes(child);
        }
        count
    }

    #[test]
    fn style_eval_echo_reporter() {
        let source = r#"#!/usr/bin/env bash
failures=0
check() { if eval "$2"; then echo "ok    $1"; else echo "FAIL  $1"; failures=$((failures + 1)); fi; }
check "an empty list prints nothing" '[ -z "$out" ]'
check "exit status is zero" '[ "$rc" -eq 0 ]'
"#;
        let nodes = parse("shell", "tests/list_test.sh", source);
        assert_eq!(names(&nodes), vec!["an empty list prints nothing", "exit status is zero"]);
        assert_eq!(nodes[0].line, 4);
        assert_eq!(nodes[1].line, 5);
        assert!(nodes.iter().all(|n| n.kind == SpecKind::Spec));
    }

    #[test]
    fn style_local_shift_echo_printf_reporter() {
        let source = r#"#!/usr/bin/env bash
check() { local name=$1; shift; if "$@"; then echo "ok $name"; else printf 'FAIL %s\n' "$name"; fi; }
check "keeps the order" has "a b"
check "drops blank rows" has "x"
"#;
        let nodes = parse("shell", "tests/order_test.sh", source);
        assert_eq!(names(&nodes), vec!["keeps the order", "drops blank rows"]);
        assert_eq!(nodes[0].line, 3);
        assert_eq!(nodes[1].line, 4);
    }

    #[test]
    fn style_ok_bad_expect_and_if_else_pair() {
        let source = r#"#!/usr/bin/env bash
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; failures=$((failures + 1)); }
expect() { if [ "$2" = 0 ]; then ok "$1"; else bad "$1"; fi; }
expect "a missing file is refused" "$rc"
if grep -q x "$f"; then ok "the note names the file"; else bad "the note names the file"; fi
"#;
        let nodes = parse("shell", "tests/note_test.sh", source);
        assert_eq!(names(&nodes), vec!["a missing file is refused", "the note names the file"]);
        assert_eq!(nodes[0].line, 5);
        assert_eq!(nodes[1].line, 6);
    }

    #[test]
    fn style_eq_and_assert_eq_position_detection() {
        let source = r#"#!/usr/bin/env bash
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; failures=$((failures + 1)); }
eq() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1"; fi; }
assert_eq() {
  local got="$1" want="$2" msg="$3"
  if [ "$got" = "$want" ]; then
    printf 'PASS %s\n' "$msg"
  else
    printf 'FAIL %s (got=%s want=%s)\n' "$msg" "$got" "$want"
  fi
}
eq "counts match" "$a" "$b"
assert_eq got want "message"
"#;
        let nodes = parse("shell", "tests/eq_test.sh", source);
        assert_eq!(names(&nodes), vec!["counts match", "message"]);
        assert_eq!(nodes[0].line, 13);
        assert_eq!(nodes[1].line, 14);
    }

    #[test]
    fn decides_by_behavior_not_function_name() {
        let source = r#"#!/usr/bin/env bash
tally_item() { printf 'PASS: %s\n' "$2"; }
tally_item ignored "accepts arbitrary helper name"
"#;
        let nodes = parse("shell", "tests/behavior_test.sh", source);
        assert_eq!(names(&nodes), vec!["accepts arbitrary helper name"]);
    }

    #[test]
    fn helper_named_check_without_result_word_is_not_a_reporter() {
        let source = r#"#!/usr/bin/env bash
check() {
  local name="$1"
  echo "running $name"
  echo "okay $name"
  echo "password $name"
  echo "failed to open $name"
  echo "status: ok $name"
  echo "notok $name"
  echo "ok"
}
check "not a spec"
"#;
        assert!(parse("shell", "tests/not_reporter_test.sh", source).is_empty());
    }

    #[test]
    fn result_words_match_case_insensitively_at_start_of_printed_text() {
        let source = r#"#!/usr/bin/env bash
r_ok() { echo "OK $1"; }
r_pass() { printf '  Pass: %s\n' "$1"; }
r_fail() { echo "fAiL - $1" >&2; }
r_not_ok() { printf 'not ok 1 - %s\n' "$1"; }
r_upper_not_ok() { echo "NOT OK $1"; }
r_ok "ok upper"
r_pass "pass mixed"
r_fail "fail stderr"
r_not_ok "tap not ok"
r_upper_not_ok "upper not ok"
"#;
        let nodes = parse("shell", "tests/words_test.sh", source);
        assert_eq!(names(&nodes), vec!["ok upper", "pass mixed", "fail stderr", "tap not ok", "upper not ok"]);
    }

    #[test]
    fn transitive_wrappers_to_arbitrary_depth_and_cycles() {
        let source = r#"#!/usr/bin/env bash
leaf() { printf 'FAIL %s\n' "$1"; }
wrap1() { leaf "$2"; }
wrap2() { local a="$1" b="$2" c="$3"; wrap1 "$a" "$c"; }
wrap3() { local label="$2"; wrap2 x y "$label"; }

cycle_a() { cycle_b "$1"; }
cycle_b() { cycle_a "$1"; }

rec_with_base() {
  if [ "$2" = 0 ]; then
    leaf "$1"
  else
    rec_with_base "$1" 0
  fi
}

wrap3 ignored "four levels deep"
cycle_a "must not appear"
rec_with_base "recursive with base" 1
"#;
        let nodes = parse("shell", "tests/transitive_test.sh", source);
        assert_eq!(names(&nodes), vec!["four levels deep", "recursive with base"]);
    }

    #[test]
    fn if_else_dedup_and_fail_only_calls() {
        let source = r#"#!/usr/bin/env bash
ok() { echo "ok $1"; }
bad() { echo "FAIL $1"; }

if true; then ok "paired check"; else bad "paired check"; fi
if true; then ok "branch a"; else bad "branch b"; fi
if false; then bad "fail only in if"; fi
grep -q x "$f" && ok "and-or pair" || bad "and-or pair"
[ -f "$f" ] || bad "fail only after or"
bad "standalone fail"
"#;
        let nodes = parse("shell", "tests/branches_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec![
                "paired check",
                "branch a",
                "branch b",
                "fail only in if",
                "and-or pair",
                "fail only after or",
                "standalone fail",
            ]
        );
    }

    #[test]
    fn expansions_in_names_kept_as_written_and_not_dropped() {
        let source = r#"#!/usr/bin/env bash
check() { echo "ok $1"; }
for mode in fast safe; do
  check "runs in $mode mode"
  check "$mode"
  check ${mode}
done
"#;
        let nodes = parse("shell", "tests/expansions_test.sh", source);
        assert_eq!(names(&nodes), vec!["runs in $mode mode", "$mode", "${mode}"]);
        assert_eq!(nodes[0].line, 4);
        assert_eq!(nodes[1].line, 5);
        assert_eq!(nodes[2].line, 6);
    }

    #[test]
    fn calls_inside_loops_and_non_reporter_functions_count_once() {
        let source = r#"#!/usr/bin/env bash
check() { echo "ok $1"; }

run_suite() {
  for x in 1 2 3; do
    check "loop item $x"
  done
  check "inside helper fn"
}

run_suite
run_suite
"#;
        let nodes = parse("shell", "tests/loops_test.sh", source);
        assert_eq!(names(&nodes), vec!["loop item $x", "inside helper fn"]);
        assert_eq!(nodes[0].line, 6);
        assert_eq!(nodes[1].line, 8);
    }

    #[test]
    fn ignores_heredocs_comments_and_strings() {
        let source = r#"#!/usr/bin/env bash
check() { echo "ok $1"; }
# check "commented call"
echo 'check "single quoted"'
echo "check \"double quoted\""
cat <<'EOF'
check "heredoc call"
EOF
eval 'check "eval string"'
check "real call"
"#;
        let nodes = parse("shell", "tests/noncode_test.sh", source);
        assert_eq!(names(&nodes), vec!["real call"]);
        assert_eq!(nodes[0].line, 10);
    }

    #[test]
    fn existing_test_functions_bats_and_shellspec_keep_exact_outline() {
        let with_test_fn = r#"#!/usr/bin/env bash
ok() { echo "ok $1"; }
test_alpha() {
  ok "inner reporter should not be extra"
}
ok "top level reporter should not be extra"
"#;
        assert_eq!(names(&parse("shell", "tests/mixed_test.sh", with_test_fn)), vec!["alpha"]);

        let bats_source = r#"#!/usr/bin/env bats
ok() { echo "ok $1"; }
@test "bats spec" {
  ok "inner"
}
"#;
        assert_eq!(names(&parse("bats", "tests/sample.bats", bats_source)), vec!["bats spec"]);
        assert_eq!(names(&parse("shell", "tests/sample", bats_source)), vec!["bats spec"]);

        let shellspec_source = r#"Describe 'Suite'
  ok() { echo "ok $1"; }
  It 'runs'
    ok "inner"
  End
End
"#;
        let ss = parse("shellspec", "spec/sample_spec.sh", shellspec_source);
        assert_eq!(names(&ss), vec!["Suite"]);
        assert_eq!(names(&ss[0].children), vec!["runs"]);
    }

    #[test]
    fn section_headings_stay_flat_with_no_grouping() {
        let source = r#"#!/usr/bin/env bash
check() { echo "ok $1"; }
echo "== lists"
check "empty list"
echo "== maps"
check "empty map"
"#;
        let nodes = parse("shell", "tests/flat_test.sh", source);
        assert_eq!(names(&nodes), vec!["empty list", "empty map"]);
        assert!(nodes.iter().all(|n| n.kind == SpecKind::Spec && n.children.is_empty()));
    }

    #[test]
    fn forward_at_wrapper_keeps_single_positional_slot_and_case_arms_stay_isolated() {
        let source = r#"#!/usr/bin/env bash
ok() { echo "ok $1"; }
forward() { ok "$@"; }
bracket_fail() { printf '[FAIL]%s\n' "$1"; }
by_mode() {
  case "$1" in
    a) shift; echo "ok $1" ;;
    b) echo "FAIL $2" ;;
  esac
}
forward "only the first arg" extra_arg
bracket_fail "bracketed without space"
by_mode a "second arg after case"
"#;
        let nodes = parse("shell", "tests/edge_cases_test.sh", source);
        assert_eq!(names(&nodes), vec!["only the first arg", "bracketed without space", "second arg after case"]);
    }

    #[test]
    fn path_rules_unchanged_and_extensionless_still_needs_shebang() {
        assert!(frameworks_for_file(Path::new("scripts/deploy.sh")).is_empty());
        let no_shebang = "check() { echo \"ok $1\"; }\ncheck \"nope\"\n";
        assert!(parse("shell", "tests/no_shebang", no_shebang).is_empty());
        let with_shebang = "#!/bin/sh\ncheck() { echo \"ok $1\"; }\ncheck \"yes\"\n";
        assert_eq!(names(&parse("shell", "tests/with_shebang", with_shebang)), vec!["yes"]);
    }

    #[test]
    fn colored_output_through_ansi_and_tput_variables_and_shadowing() {
        let source = r#"#!/usr/bin/env bash
GREEN="\033[32m"
RED=$(tput setaf 1)
RESET='\e[0m'
PREFIX="note: "
BANNER='\033[32mINFO: '

setup_palette() {
  LOCAL_COLOR='\033[33m'
}

log_local() {
  echo "${LOCAL_COLOR}ok $1"
}

log_note() {
  echo "${PREFIX}ok $1"
}

log_banner() {
  echo "${BANNER}ok $1"
}

shadowed_color() {
  local GREEN
  echo "${GREEN}ok $1"
}

captures_ok() {
  inner() { echo "ok $1"; }
  local out=$(echo "ok $1")
  echo "done $out"
}

pass_color() {
  if [ "$2" = 0 ]; then
    true
  fi
  echo -e "${GREEN}ok${RESET} $1"
}

fail_tput() {
  printf '%sFAIL%s %s\n' "$RED" "$RESET" "$1"
}

log_local "local color is not top level"
log_note "non ansi prefix is not stripped"
log_banner "ansi plus text is not pure ansi"
shadowed_color "shadowed local clears color"
captures_ok "nested capture is not a reporter"
pass_color "colored echo reports" 0
fail_tput "tput printf reports"
"#;
        let nodes = parse("shell", "tests/colors_test.sh", source);
        assert_eq!(names(&nodes), vec!["colored echo reports", "tput printf reports"]);
    }

    #[test]
    fn branch_assignments_across_if_elif_and_else() {
        let source = r#"#!/usr/bin/env bash
status_branch() {
  if [ "$1" = "skip" ]; then
    status="skip"
  elif [ "$1" = "pass" ]; then
    status="ok"
  else
    status="info"
  fi
  printf '%s %s\n' "$status" "$2"
}

same_param_all_branches() {
  if [ "$1" = "short" ]; then
    label="$2"
  elif [ "$1" = "long" ]; then
    label="$2"
  else
    label="$2"
  fi
  echo "ok $label"
}

different_param_per_branch() {
  if [ "$1" = "a" ]; then
    label="$2"
  elif [ "$1" = "b" ]; then
    label="$3"
  else
    label="$4"
  fi
  echo "ok $label"
}

cleared_in_one_branch() {
  local label="$1"
  if [ "$2" = "custom" ]; then
    label=$(format_name)
  fi
  echo "ok $label"
}

status_branch pass "keeps result word across elif and else"
same_param_all_branches long "keeps matching param across branches"
different_param_per_branch a "ambiguous branch param" "other" "third"
cleared_in_one_branch "overwritten dynamically in branch" custom
"#;
        let nodes = parse("shell", "tests/branch_vars_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec!["keeps result word across elif and else", "keeps matching param across branches"]
        );
    }

    #[test]
    fn command_and_builtin_prefixes_with_flags() {
        let source = r#"#!/usr/bin/env bash
plain_builtin() { builtin echo "ok $1"; }
flagged_command() { command -p -- printf 'PASS %s\n' "$1"; }
bare_command_flag() { command -p; echo "running $1"; }

plain_builtin "builtin echo reports"
flagged_command "command with flags and double dash reports"
bare_command_flag "flag only command is ignored"
"#;
        let nodes = parse("shell", "tests/prefixes_test.sh", source);
        assert_eq!(names(&nodes), vec!["builtin echo reports", "command with flags and double dash reports"]);
    }

    #[test]
    fn output_redirects_distinguish_files_stderr_and_fd_duplication() {
        let source = r#"#!/usr/bin/env bash
write_fixture() { echo "ok $1" > "$tmp"; }
append_log() { printf 'PASS %s\n' "$1" >> "$log"; }
write_both() { echo "ok $1" &> "$log"; }
write_fd3() { echo "ok $1" >&3; }
leading_redir() { > "$tmp" echo "ok $1"; }
to_stderr() { echo "ok $1" >&2; }
to_stdout_fd() { echo "ok $1" >&1; }
discard_stderr() { echo "ok $1" 2> /dev/null; }
with_herestring() { echo "ok $1" <<< "ignored"; }

write_fixture "redirected to file"
append_log "appended to log"
write_both "both streams to file"
write_fd3 "redirected to fd 3"
leading_redir "leading file redirect"
to_stderr "stderr still reports"
to_stdout_fd "stdout fd still reports"
discard_stderr "stderr to file still reports"
with_herestring "herestring does not redirect stdout"
"#;
        let nodes = parse("shell", "tests/redirects_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec![
                "stderr still reports",
                "stdout fd still reports",
                "stderr to file still reports",
                "herestring does not redirect stdout",
            ]
        );
    }

    #[test]
    fn echo_flags_multi_arg_printf_widths_percents_and_escapes() {
        let source = r#"#!/usr/bin/env bash
split_echo() { echo ok "$1"; }
concat_echo() { echo 'ok '"$1"; }
word_assign() { local tag=ok; printf '%s %s\n' "$tag" "$1"; }
shift_rest() { shift; echo "ok $*"; }
echo_ansi_c() { echo $'\e[32mok\e[0m' "$1"; }
dash_arg() { echo - "ok $1"; }
unknown_flag() { echo -z "ok $1"; }
fmt_lead() { printf '%s %s\n' "ok" "$1"; }
fmt_pct() { printf 'ok 100%% %s\n' "$1"; }
fmt_stray_pct() { printf 'ok 50% / %s\n' "$1"; }
non_reporter_pct() { printf '%% %s\n' "$1"; }
fmt_interp() { printf "ok $1\n"; }
fmt_width() { printf '%-6.4s %s\n' "ok" "$1"; }
fmt_star() { printf '%*s %s\n' 6 "ok" "$1"; }
fmt_b() { printf '%b %s\n' '\033[32mok\033[0m' "$1"; }
fmt_timestamp() { printf "ok "$(date +%s)"\n" "$1"; }
esc_nl() { printf ' \nok %s\n' "$1"; }
esc_tab() { printf '\tok %s\n' "$1"; }
esc_cr() { printf ' \rok %s\n' "$1"; }
esc_e() { printf '\e[32mok\e[0m %s\n' "$1"; }
esc_big_e() { printf '\E[32mok\E[0m %s\n' "$1"; }
esc_hex() { printf '\x1b[32mok\x1b[0m %s\n' "$1"; }
esc_oct_zero() { printf '\033[32mok\033[0m %s\n' "$1"; }
esc_oct_plain() { printf '\33[32mok\33[0m %s\n' "$1"; }
esc_unicode() { printf 'ok — %s\n' "$1"; }

split_echo "separate echo args"
concat_echo "concatenated echo arg"
word_assign "unquoted word assignment"
shift_rest ignored "rest params after shift"
echo_ansi_c "ansi c quoted echo"
dash_arg "bare dash is literal"
unknown_flag "unknown echo flag is literal"
fmt_lead "leading format spec"
fmt_pct "escaped percent in format"
fmt_stray_pct "stray percent in format"
non_reporter_pct "leading escaped percent is not reporter"
fmt_interp "interpolated format without spec"
fmt_width "left aligned width and precision"
fmt_star "star width argument skipped"
fmt_b "percent b unescapes ansi"
fmt_timestamp "command substitution percent s not consumed"
esc_nl "leading newline escape"
esc_tab "leading tab escape"
esc_cr "leading carriage return escape"
esc_e "lowercase e escape"
esc_big_e "uppercase E escape"
esc_hex "hex escape"
esc_oct_zero "leading zero octal escape"
esc_oct_plain "plain octal escape"
esc_unicode "multibyte utf8 literal"
"#;
        let nodes = parse("shell", "tests/printf_escapes_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec![
                "separate echo args",
                "concatenated echo arg",
                "unquoted word assignment",
                "rest params after shift",
                "ansi c quoted echo",
                "leading format spec",
                "escaped percent in format",
                "stray percent in format",
                "interpolated format without spec",
                "left aligned width and precision",
                "star width argument skipped",
                "percent b unescapes ansi",
                "leading newline escape",
                "leading tab escape",
                "leading carriage return escape",
                "lowercase e escape",
                "uppercase E escape",
                "hex escape",
                "leading zero octal escape",
                "plain octal escape",
                "multibyte utf8 literal",
            ]
        );
    }

    #[test]
    fn helper_calling_helper_with_interpolated_rest_and_and_list() {
        let source = r#"#!/usr/bin/env bash
ok_pos() { echo "ok $1"; }
ok_pos2() { echo "ok $2"; }
ok_rest() { echo "ok $*"; }
wrap_interp() { ok_pos "api: $1"; }
wrap_fixed_then_param() {
  ok_pos "fixed" "$1"
  ok_pos "$1"
}
wrap_rest_interp() { ok_rest "suite: $1"; }
wrap_rest_fwd() { ok_pos2 "$@" "tail"; }

wrap_interp "interpolated positional wrapper"
wrap_fixed_then_param "ignores literal first call"
wrap_rest_interp "interpolated rest wrapper"
wrap_rest_fwd ignored "forwards rest before trailing literal"
ok_pos "repeated with and" && ok_pos "repeated with and"
"#;
        let nodes = parse("shell", "tests/wrappers_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec![
                "interpolated positional wrapper",
                "ignores literal first call",
                "interpolated rest wrapper",
                "forwards rest before trailing literal",
                "repeated with and",
                "repeated with and",
            ]
        );
    }

    #[test]
    fn loops_subshells_and_case_arms_do_not_leak_mutations() {
        let source = r#"#!/usr/bin/env bash
subshell_isolated() {
  local label="$1"
  ( shift; label="inner" )
  echo "ok $label"
}

loop_isolated() {
  local label="$1"
  for item in a b; do
    label="$item"
  done
  while false; do
    label="never"
  done
  until true; do
    label="never"
  done
  echo "ok $label"
}

case_isolated() {
  local label="$1"
  case "$2" in
    fast) shift; label="fast" ;;
    slow) label="slow" ;;
  esac
  echo "ok $label"
}

subshell_isolated "subshell keeps outer label"
loop_isolated "loops keep outer label"
case_isolated "case arms keep outer label" fast
"#;
        let nodes = parse("shell", "tests/scopes_test.sh", source);
        assert_eq!(
            names(&nodes),
            vec!["subshell keeps outer label", "loops keep outer label", "case arms keep outer label",]
        );
    }

    #[test]
    fn wide_characters_after_a_brace_parse_and_names_keep_their_text() {
        let source = "ok() { echo \"ok $1\"; }\necho {\u{1F600}..3}\necho {1..\u{10FFFF}}\nok \"caf\u{e9} \u{1F600} opens\"\nok \"after it\"\n";
        let nodes = parse("shell", "tests/wide_test.sh", source);
        assert_eq!(names(&nodes), vec!["caf\u{e9} \u{1F600} opens", "after it"]);
    }

    proptest! {
        #[test]
        fn arbitrary_shell_script_never_panics_and_specs_never_exceed_command_nodes(
            script in prop_oneof![
                ".{0,256}",
                prop::collection::vec(
                    prop_oneof![
                        Just("ok() { echo \"ok $1\"; }\n".to_string()),
                        Just("bad() { printf 'FAIL %s\\n' \"$1\"; }\n".to_string()),
                        Just("wrap() { local m=\"$2\"; shift; ok \"$m\"; }\n".to_string()),
                        Just("ok \"spec one\"\n".to_string()),
                        Just("wrap a \"spec two\"\n".to_string()),
                        Just("if true; then ok \"p\"; else bad \"p\"; fi\n".to_string()),
                        Just("for x in a b; do ok \"$x\"; done\n".to_string()),
                        Just("cat <<'EOF'\nok \"fake\"\nEOF\n".to_string()),
                        Just("# ok \"comment\"\n".to_string()),
                        "[a-zA-Z0-9_ \"'$(){};|&<>-]{0,40}\n",
                    ],
                    0..16,
                ).prop_map(|lines| lines.concat()),
            ],
        ) {
            let mut parser = Parser::new();
            parser.set_language(&tree_sitter_bash::LANGUAGE.into()).expect("bash grammar");
            if let Some(tree) = crate::parse::masking::parse_source(&mut parser, "bash", &script) {
                let root = tree.root_node();
                let specs = parse_shell_helpers(root, &script);
                let commands = count_command_nodes(root);
                prop_assert!(
                    specs.len() <= commands,
                    "specs ({}) exceeded command nodes ({}) for script:\n{}",
                    specs.len(),
                    commands,
                    script
                );
            }
        }
    }
}
