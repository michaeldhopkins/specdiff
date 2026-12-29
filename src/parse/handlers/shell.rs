use crate::parse::SpecNode;
use crate::parse::engine::node_text;
use crate::parse::handlers::shell_helpers;
use std::path::Path;
use tree_sitter::Node;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellKind {
    Shell,
    Bats,
}

enum ShellSpecFrame {
    Group(SpecNode),
    AnonymousGroup,
    Spec(SpecNode),
    Opaque,
}

pub fn parse_bats(root: Node, source: &str) -> Vec<SpecNode> {
    let mut results = Vec::new();
    collect_bats(root, source, &mut results);
    results
}

pub fn parse_shell(root: Node, source: &str, path: &str) -> Vec<SpecNode> {
    let shebang = shebang_kind(source);
    if shebang == Some(ShellKind::Bats) {
        return parse_bats(root, source);
    }
    if Path::new(path).extension().is_none() && shebang != Some(ShellKind::Shell) {
        return Vec::new();
    }
    let mut results = Vec::new();
    collect_shell_functions(root, source, &mut results);
    if !results.is_empty() {
        return results;
    }
    if !parse_bats(root, source).is_empty() {
        return Vec::new();
    }
    shell_helpers::parse_shell_helpers(root, source)
}

pub fn parse_shellspec(root: Node, source: &str) -> Vec<SpecNode> {
    let mut stack: Vec<ShellSpecFrame> = Vec::new();
    let mut results: Vec<SpecNode> = Vec::new();
    walk_shellspec(root, source, &mut stack, &mut results);
    while let Some(frame) = stack.pop() {
        attach_shellspec_frame(frame, &mut stack, &mut results);
    }
    results
}

fn shebang_kind(source: &str) -> Option<ShellKind> {
    let first_line = source.lines().next()?;
    let rest = first_line.strip_prefix("#!")?.trim();
    let mut tokens = rest.split_whitespace();
    let first = tokens.next()?;
    let first_bin = first.rsplit('/').next().unwrap_or(first);
    let interpreter = if first_bin == "env" {
        let next = tokens.find(|tok| !tok.starts_with('-') && !tok.contains('='))?;
        next.rsplit('/').next().unwrap_or(next)
    } else {
        first_bin
    };
    match interpreter {
        "bats" => Some(ShellKind::Bats),
        "sh" | "bash" | "dash" | "ash" | "ksh" | "zsh" => Some(ShellKind::Shell),
        _ => None,
    }
}

fn collect_bats(node: Node, source: &str, out: &mut Vec<SpecNode>) {
    if is_non_code_bash_node(node.kind()) {
        return;
    }
    if node.kind() == "command"
        && let Some(spec) = try_bats_command(node, source)
    {
        out.push(spec);
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_bats(child, source, out);
    }
}

fn try_bats_command(node: Node, source: &str) -> Option<SpecNode> {
    let cmd_name = command_name_text(node, source)?;
    match cmd_name.as_str() {
        "@test" => parse_bats_at_test(node, source),
        "bats_test_function" => parse_bats_test_function(node, source),
        _ => None,
    }
}

fn parse_bats_at_test(node: Node, source: &str) -> Option<SpecNode> {
    let args = command_arguments(node);
    if args.is_empty() {
        return None;
    }
    let brace_idx = args.iter().position(|arg| node_text(*arg, source).as_deref() == Some("{"));
    let name_args = match brace_idx {
        Some(0) => return None,
        Some(idx) => &args[..idx],
        None if next_code_sibling_is_compound(node) => &args[..],
        None => return None,
    };
    let name = join_bash_args(name_args, source);
    if name.is_empty() {
        return None;
    }
    Some(SpecNode::spec(name, node.start_position().row + 1))
}

fn next_code_sibling_is_compound(node: Node) -> bool {
    let mut next = node.next_named_sibling();
    while let Some(sib) = next {
        if sib.kind() == "comment" {
            next = sib.next_named_sibling();
            continue;
        }
        return sib.kind() == "compound_statement";
    }
    false
}

fn parse_bats_test_function(node: Node, source: &str) -> Option<SpecNode> {
    let mut args = command_arguments(node).into_iter().filter_map(|arg| extract_bash_arg_text(arg, source));
    let mut description: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut after_double_dash = false;

    while let Some(arg) = args.next() {
        if after_double_dash {
            positional.push(arg);
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
        } else if arg == "--description" {
            if let Some(val) = args.next() {
                description = Some(val);
            }
        } else if let Some(val) = arg.strip_prefix("--description=") {
            description = Some(val.to_string());
        } else if arg == "--tags" {
            args.next();
        } else if !arg.starts_with('-') {
            positional.push(arg);
        }
    }

    let name = description
        .filter(|d| !d.is_empty())
        .or_else(|| (!positional.is_empty()).then(|| positional.join(" ")))?;
    Some(SpecNode::spec(name, node.start_position().row + 1))
}

fn collect_shell_functions(node: Node, source: &str, out: &mut Vec<SpecNode>) {
    if is_non_code_bash_node(node.kind()) {
        return;
    }
    if node.kind() == "function_definition" {
        if let Some(name_node) = node.child_by_field_name("name")
            && let Some(raw_name) = node_text(name_node, source)
            && is_shell_test_name(&raw_name)
        {
            out.push(SpecNode::spec(normalize_shell_test_name(&raw_name), node.start_position().row + 1));
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_shell_functions(child, source, out);
    }
}

fn is_shell_test_name(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("test_") {
        !rest.is_empty()
    } else if let Some(rest) = name.strip_prefix("test") {
        rest.starts_with(|c: char| c.is_ascii_uppercase())
    } else {
        false
    }
}

fn normalize_shell_test_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("test_") {
        rest.replace('_', " ")
    } else if let Some(rest) = name.strip_prefix("test") {
        rest.to_string()
    } else {
        name.to_string()
    }
}

fn walk_shellspec(node: Node, source: &str, stack: &mut Vec<ShellSpecFrame>, out: &mut Vec<SpecNode>) {
    if is_non_code_bash_node(node.kind()) || node.kind() == "function_definition" {
        return;
    }
    if node.kind() == "command" {
        handle_shellspec_command(node, source, stack, out);
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_shellspec(child, source, stack, out);
    }
}

fn handle_shellspec_command(node: Node, source: &str, stack: &mut Vec<ShellSpecFrame>, out: &mut Vec<SpecNode>) {
    let Some(cmd) = command_name_text(node, source) else {
        return;
    };
    let args = command_arguments(node);

    if matches!(stack.last(), Some(ShellSpecFrame::Opaque)) {
        if cmd == "End" {
            stack.pop();
        }
        return;
    }

    if matches!(stack.last(), Some(ShellSpecFrame::Spec(_))) {
        if cmd == "End" {
            if let Some(frame) = stack.pop() {
                attach_shellspec_frame(frame, stack, out);
            }
        } else if is_shellspec_opaque_opener(&cmd) && args.is_empty() && !command_has_redirect(node) {
            stack.push(ShellSpecFrame::Opaque);
        }
        return;
    }

    let line = node.start_position().row + 1;
    if is_shellspec_group_opener(&cmd) {
        let name = args.first().and_then(|a| extract_bash_arg_text(*a, source)).unwrap_or_default();
        if name.is_empty() {
            stack.push(ShellSpecFrame::AnonymousGroup);
        } else {
            stack.push(ShellSpecFrame::Group(SpecNode::group(name, line, Vec::new())));
        }
    } else if is_shellspec_spec_opener(&cmd) {
        let name = args.first().and_then(|a| extract_bash_arg_text(*a, source)).unwrap_or_default();
        if name.is_empty() {
            stack.push(ShellSpecFrame::Opaque);
        } else {
            stack.push(ShellSpecFrame::Spec(SpecNode::spec(name, line)));
        }
    } else if cmd == "Todo" {
        if let Some(name) = args.first().and_then(|a| extract_bash_arg_text(*a, source))
            && !name.is_empty()
        {
            attach_shellspec_node(SpecNode::spec(name, line), stack, out);
        }
    } else if is_shellspec_opaque_opener(&cmd) && args.is_empty() && !command_has_redirect(node) {
        stack.push(ShellSpecFrame::Opaque);
    } else if cmd == "End"
        && let Some(frame) = stack.pop()
    {
        attach_shellspec_frame(frame, stack, out);
    }
}

fn attach_shellspec_frame(frame: ShellSpecFrame, stack: &mut [ShellSpecFrame], out: &mut Vec<SpecNode>) {
    match frame {
        ShellSpecFrame::Group(node) | ShellSpecFrame::Spec(node) => attach_shellspec_node(node, stack, out),
        ShellSpecFrame::AnonymousGroup | ShellSpecFrame::Opaque => {}
    }
}

fn attach_shellspec_node(node: SpecNode, stack: &mut [ShellSpecFrame], out: &mut Vec<SpecNode>) {
    if let Some(ShellSpecFrame::Group(parent)) = stack.iter_mut().rev().find(|f| matches!(f, ShellSpecFrame::Group(_))) {
        parent.children.push(node);
    } else {
        out.push(node);
    }
}

fn command_has_redirect(node: Node) -> bool {
    if node.parent().is_some_and(|p| p.kind() == "redirected_statement") {
        return true;
    }
    let mut cursor = node.walk();
    node.children_by_field_name("redirect", &mut cursor).next().is_some()
}

fn is_shellspec_group_opener(cmd: &str) -> bool {
    matches!(
        cmd,
        "Describe" | "Context" | "ExampleGroup" | "xDescribe" | "fDescribe" | "xContext" | "fContext" | "xExampleGroup" | "fExampleGroup"
    )
}

fn is_shellspec_spec_opener(cmd: &str) -> bool {
    matches!(
        cmd,
        "It" | "Example" | "Specify" | "xIt" | "fIt" | "xExample" | "fExample" | "xSpecify" | "fSpecify"
    )
}

fn is_shellspec_opaque_opener(cmd: &str) -> bool {
    matches!(
        cmd,
        "Data" | "Data:raw" | "Data:expand" | "Parameters" | "Parameters:block" | "Parameters:dynamic" | "Parameters:matrix"
    )
}

pub(crate) fn is_non_code_bash_node(kind: &str) -> bool {
    matches!(
        kind,
        "comment" | "string" | "raw_string" | "ansi_c_string" | "heredoc_body" | "command_substitution" | "process_substitution"
    )
}

pub(crate) fn command_name_text(node: Node, source: &str) -> Option<String> {
    let name_node = node.child_by_field_name("name")?;
    node_text(name_node, source)
}

pub(crate) fn command_arguments(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children_by_field_name("argument", &mut cursor).collect()
}

fn join_bash_args(args: &[Node], source: &str) -> String {
    args.iter().filter_map(|arg| extract_bash_arg_text(*arg, source)).collect::<Vec<_>>().join(" ")
}

pub(crate) fn extract_bash_arg_text(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "raw_string" => {
            let text = node_text(node, source)?;
            Some(text.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(&text).to_string())
        }
        "ansi_c_string" => {
            let text = node_text(node, source)?;
            Some(text.strip_prefix("$'").and_then(|s| s.strip_suffix('\'')).unwrap_or(&text).to_string())
        }
        "string" => {
            let text = node_text(node, source)?;
            let inner = text.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(&text);
            Some(unescape_bash_double_quoted(inner))
        }
        "concatenation" => {
            let mut combined = String::new();
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.is_named()
                    && let Some(part) = extract_bash_arg_text(child, source)
                {
                    combined.push_str(&part);
                }
            }
            Some(combined)
        }
        _ => node_text(node, source),
    }
}

pub(crate) fn unescape_bash_double_quoted(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next()
        {
            match next {
                '"' | '\\' | '$' | '`' => out.push(next),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::parse::engine::parse_file;
    use crate::parse::registry::{FrameworkDef, all_frameworks, frameworks_for_file};
    use crate::parse::{SpecKind, SpecNode};
    use proptest::prelude::*;
    use std::path::Path;

    fn fw(name: &str) -> &'static FrameworkDef {
        all_frameworks().iter().find(|f| f.name == name).expect("framework")
    }

    fn parse(framework: &str, path: &str, source: &str) -> Vec<SpecNode> {
        parse_file(source, path, fw(framework)).map(|t| t.root).unwrap_or_default()
    }

    fn names(nodes: &[SpecNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn shell_function_tests_carry_the_line_they_start_on() {
        let nodes = parse("shell", "parser_test.sh", "#!/bin/sh\n\n\ntest_reads_input() {\n  true\n}\n");
        assert_eq!(names(&nodes), ["reads input"]);
        assert_eq!(nodes[0].line, 4);
    }

    #[test]
    fn shellspec_groups_and_specs_carry_the_line_they_start_on() {
        let nodes = parse("shellspec", "spec/parser_spec.sh", "\n\nDescribe 'parser'\n  It 'reads'\n  End\nEnd\n");
        assert_eq!(names(&nodes), ["parser"]);
        assert_eq!(nodes[0].line, 3);
        assert_eq!(nodes[0].children[0].line, 4);
    }

    #[test]
    fn shellspec_calls_inside_a_helper_function_are_not_specs() {
        let source = "helper() {\n  It 'made by a helper'\n  End\n}\n\nDescribe 'parser'\n  It 'reads'\n  End\nEnd\n";
        assert_eq!(names(&parse("shellspec", "spec/parser_spec.sh", source)), ["parser"]);
    }

    #[test]
    fn shell_file_matching_covers_bats_shunit2_extensionless_and_shellspec() {
        assert!(frameworks_for_file(Path::new("tests/cli.bats")).iter().any(|f| f.name == "bats"));
        assert!(frameworks_for_file(Path::new("smoke.bats")).iter().any(|f| f.name == "bats"));

        for path in [
            "parser_test.sh",
            "scripts/parser_test.sh",
            "parser-test.sh",
            "test_parser.sh",
            "parser.test.sh",
            "test/smoke.sh",
            "tests/sub/smoke.bash",
            "test/smoke",
            "tests/sub/check",
        ] {
            assert!(
                frameworks_for_file(Path::new(path)).iter().any(|f| f.name == "shell"),
                "{path} should match shell"
            );
        }

        assert!(frameworks_for_file(Path::new("spec/calc_spec.sh")).iter().any(|f| f.name == "shellspec"));
        assert!(frameworks_for_file(Path::new("tests/calc_spec.sh")).iter().any(|f| f.name == "shellspec"));
        assert!(!frameworks_for_file(Path::new("tests/calc_spec.sh")).iter().any(|f| f.name == "shell"));

        assert!(frameworks_for_file(Path::new("scripts/deploy.sh")).is_empty());
        assert!(frameworks_for_file(Path::new("scripts/deploy")).is_empty());
        assert!(frameworks_for_file(Path::new("tests/notes.txt")).is_empty());
    }

    #[test]
    fn bats_parses_at_test_and_bats_test_function() {
        let source = r#"#!/usr/bin/env bats

setup() {
  true
}

helper_fn() {
  true
}

@test "addition using bc" {
  result="$(echo 2+2 | bc)"
  [ "$result" -eq 4 ]
}

@test 'single quoted test' {
  true
}

@test "one liner" { true; }

@test "brace on next line"
{
  true
}

# @test "commented out" {
#   true
# }

bats_test_function --description "dynamic test" -- helper_fn
bats_test_function --tags slow --description='equals desc' -- helper_fn
bats_test_function -- fallback_fn
"#;
        let root = parse("bats", "tests/math.bats", source);
        assert_eq!(
            names(&root),
            vec![
                "addition using bc",
                "single quoted test",
                "one liner",
                "brace on next line",
                "dynamic test",
                "equals desc",
                "fallback_fn",
            ]
        );
        assert!(root.iter().all(|n| n.kind == SpecKind::Spec));
    }

    #[test]
    fn shunit2_and_plain_scripts_parse_both_function_spellings() {
        let source = r#"#!/bin/sh

oneTimeSetUp() {
  true
}

test_validates_email() {
  assertEquals 1 1
}

testRejectsEmptyInput() {
  assertTrue 0
}

function test_keyword_style {
  true
}

function testKeywordWithParens() {
  true
}

helper() {
  true
}

test() {
  true
}

testing() {
  true
}
"#;
        let root = parse("shell", "tests/user_test.sh", source);
        assert_eq!(names(&root), vec!["validates email", "RejectsEmptyInput", "keyword style", "KeywordWithParens"]);
    }

    #[test]
    fn extensionless_script_requires_shell_shebang() {
        let bash_script = "#!/usr/bin/env bash\ntest_smoke() {\n  true\n}\n";
        assert_eq!(names(&parse("shell", "tests/smoke", bash_script)), vec!["smoke"]);

        let bats_script = "#!/usr/bin/env bats\n@test \"runs smoke\" {\n  true\n}\n";
        assert_eq!(names(&parse("shell", "tests/smoke", bats_script)), vec!["runs smoke"]);

        let no_shebang = "test_smoke() {\n  true\n}\n";
        assert!(parse("shell", "tests/smoke", no_shebang).is_empty());

        let python_shebang = "#!/usr/bin/env python3\ntest_smoke() {\n  true\n}\n";
        assert!(parse("shell", "tests/smoke", python_shebang).is_empty());
    }

    #[test]
    fn plain_script_without_test_functions_shows_nothing() {
        let source = r#"#!/usr/bin/env bash
# test_fake_in_comment
echo "test_fake_in_echo"
echo "Running testSomething..."

setup() {
  echo "test_inside_helper"
}
"#;
        assert!(parse("shell", "tests/helper.sh", source).is_empty());
    }

    #[test]
    fn shellspec_parses_nested_describe_context_it_and_opaque_blocks() {
        let source = r#"Describe 'Calculator'
  Include lib/calc.sh

  Context 'addition'
    Parameters
      1 2 3
      4 5 9
    End

    It 'adds two numbers'
      When call add 1 2
      The output should eq 3
    End

    It 'reads stdin'
      Data
        #|hello
        #|world
      End
      When call count_lines
      The output should eq 2
    End

    Todo 'handles overflow'
  End

  Describe "subtraction"
    Example "subtracts numbers"
      When call sub 5 2
      The output should eq 3
    End
  End
End
"#;
        let root = parse("shellspec", "spec/calc_spec.sh", source);
        assert_eq!(names(&root), vec!["Calculator"]);
        assert_eq!(root[0].kind, SpecKind::Group);
        assert_eq!(names(&root[0].children), vec!["addition", "subtraction"]);
        assert_eq!(
            names(&root[0].children[0].children),
            vec!["adds two numbers", "reads stdin", "handles overflow"]
        );
        assert_eq!(names(&root[0].children[1].children), vec!["subtracts numbers"]);
    }

    #[test]
    fn bats_ignores_test_prefixed_helper_functions_and_handles_escapes() {
        let source = r#"#!/usr/bin/env bats

test_helper_setup() {
  true
}

@test "handles \"quoted\" values" {
  test_helper_setup
}

bats_test_function --tags api check_endpoint /status
"#;
        let root = parse("bats", "tests/api.bats", source);
        assert_eq!(names(&root), vec!["handles \"quoted\" values", "check_endpoint /status"]);
    }

    #[test]
    fn bats_at_test_ignores_calls_without_body_and_reports_line_numbers() {
        let source = r#"#!/usr/bin/env bats

@test "stray label without block"
echo "still plain shell"

@test "checks exit status" {
  true
}

@test "brace after comment"
# explanation
{
  true
}

@test "trailing stray label"
"#;
        let root = parse("bats", "tests/exit_status.bats", source);
        let reported: Vec<(&str, usize)> = root.iter().map(|n| (n.name.as_str(), n.line)).collect();
        assert_eq!(reported, vec![("checks exit status", 6), ("brace after comment", 10)]);
    }

    #[test]
    fn bats_test_function_handles_flags_trailing_options_and_line_numbers() {
        let source = r#"#!/usr/bin/env bats

bats_test_function --unknown -q check_flag_skip
bats_test_function check_dangling_desc --description
bats_test_function --description
bats_test_function check_dangling_tags --tags
bats_test_function --tags smoke check_tagged
bats_test_function -- run_probe --verbose
"#;
        let root = parse("bats", "tests/flags.bats", source);
        let reported: Vec<(&str, usize)> = root.iter().map(|n| (n.name.as_str(), n.line)).collect();
        assert_eq!(
            reported,
            vec![
                ("check_flag_skip", 3),
                ("check_dangling_desc", 4),
                ("check_dangling_tags", 6),
                ("check_tagged", 7),
                ("run_probe --verbose", 8),
            ]
        );
    }

    #[test]
    fn shellspec_inline_data_modifiers_and_unclosed_blocks() {
        let source = r#"xDescribe 'Skipped suite'
  fIt 'focused case'
    Data "inline payload"
    When call parse
    The status should be success
  End
  Specify 'another case'
    When call run
  End
End
Describe 'Unclosed'
  It 'survives truncation'
"#;
        let root = parse("shellspec", "spec/extra_spec.sh", source);
        assert_eq!(names(&root), vec!["Skipped suite", "Unclosed"]);
        assert_eq!(names(&root[0].children), vec!["focused case", "another case"]);
        assert_eq!(names(&root[1].children), vec!["survives truncation"]);
    }

    #[test]
    fn shellspec_redirected_data_and_anonymous_context_preserve_all_specs() {
        let source = r#"Describe 'Suite'
  Data <<'EOF'
    suite data
EOF

  Context
    BeforeEach 'setup_alt'
    It 'inside anonymous context'
      When call echo "End"
      The output should eq "End"
    End
  End

  It 'with Data heredoc'
    Data <<'EOF'
      It 'fake in heredoc'
      End
EOF
    When call cat
  End

  It 'with Data herestring'
    Data <<< "hello"
    When call cat
  End

  It 'with Data:raw heredoc'
    Data:raw <<'EOF'
      $RAW
EOF
    When call cat
  End

  It 'with Data block'
    Data
      #|line
      #|End
    End
    When call cat
  End

  It 'survives after all'
    When call true
  End
End
"#;
        let root = parse("shellspec", "spec/data_spec.sh", source);
        assert_eq!(names(&root), vec!["Suite"]);
        assert_eq!(
            names(&root[0].children),
            vec![
                "inside anonymous context",
                "with Data heredoc",
                "with Data herestring",
                "with Data:raw heredoc",
                "with Data block",
                "survives after all",
            ]
        );
    }

    proptest! {
        #[test]
        fn extensionless_shell_scripts_require_a_recognized_shell_shebang(
            (shebang, accepted) in prop_oneof![
                Just(("#!/bin/sh", true)),
                Just(("#!/usr/bin/env bash", true)),
                Just(("#!/usr/bin/env -S dash -e", true)),
                Just(("#!/bin/zsh", true)),
                Just(("#!/usr/bin/env python3", false)),
                Just(("#!/usr/bin/env ruby", false)),
                Just(("# no shebang", false)),
            ],
        ) {
            let source = format!("{shebang}\ntest_alpha() {{\n  true\n}}\n");
            let found = parse("shell", "tests/smoke", &source);
            prop_assert_eq!(found.len(), usize::from(accepted));
        }

        #[test]
        fn shell_test_functions_are_outlined_iff_named_test_underscore_or_test_capital(
            (name, expected) in prop_oneof![
                "[a-z]{2,8}".prop_map(|s| (format!("test_{s}"), true)),
                "[A-Z][a-z]{2,8}".prop_map(|s| (format!("test{s}"), true)),
                "[a-z]{2,8}".prop_map(|s| (format!("test{s}"), false)),
                "[a-z]{2,8}".prop_map(|s| (format!("helper_{s}"), false)),
            ],
            use_keyword in proptest::bool::ANY,
        ) {
            let source = if use_keyword {
                format!("function {name} {{\n  true\n}}\n")
            } else {
                format!("{name}() {{\n  true\n}}\n")
            };
            let found = parse("shell", "tests/sample_test.sh", &source);
            prop_assert_eq!(found.len(), usize::from(expected));
        }

        #[test]
        fn bats_at_test_preserves_the_exact_test_description(
            desc in "[a-zA-Z0-9][a-zA-Z0-9 _-]{1,24}",
            single_quoted in proptest::bool::ANY,
        ) {
            let quoted = if single_quoted {
                format!("'{desc}'")
            } else {
                format!("\"{desc}\"")
            };
            let source = format!("@test {quoted} {{\n  true\n}}\n");
            let found = parse("bats", "tests/sample.bats", &source);
            prop_assert_eq!(found.len(), 1);
            prop_assert_eq!(&found[0].name, &desc);
        }
    }
}
