use crate::parse::engine::node_text;
use crate::parse::handlers::shell::{command_arguments, command_name_text, extract_bash_arg_text, is_non_code_bash_node};
use crate::parse::handlers::shell_print::{
    ParamRef, collect_piece_params, echo_pieces, exact_param_of_node, extract_result_print_params, is_pure_ansi_text, literal_text_of_node,
    node_to_pieces, printf_pieces, starts_with_result_word,
};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VarBinding {
    Param(ParamRef),
    Literal(String),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Env {
    pub(crate) vars: HashMap<String, VarBinding>,
    pub(crate) shift_offset: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ArgFlow {
    pub(crate) exact: Option<ParamRef>,
    pub(crate) mentioned: Vec<ParamRef>,
}

#[derive(Debug, Clone)]
pub(crate) struct CallSite {
    pub(crate) callee: String,
    pub(crate) args: Vec<ArgFlow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct FunctionSummary {
    pub(crate) direct_prints: Vec<Vec<ParamRef>>,
    pub(crate) calls: Vec<CallSite>,
}

pub(crate) fn collect_top_level_ansi_vars(node: Node, source: &str, out: &mut HashMap<String, VarBinding>) {
    if is_non_code_bash_node(node.kind()) || node.kind() == "function_definition" {
        return;
    }
    if node.kind() == "variable_assignment"
        && let Some(name_node) = node.child_by_field_name("name")
        && name_node.kind() == "variable_name"
        && let Some(var_name) = node_text(name_node, source)
        && let Some(val_node) = node.child_by_field_name("value")
        && is_ansi_or_tput_value(val_node, source)
    {
        out.insert(var_name, VarBinding::Literal("\x1b[0m".to_string()));
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_top_level_ansi_vars(child, source, out);
    }
}

fn is_ansi_or_tput_value(node: Node, source: &str) -> bool {
    if node.kind() == "command_substitution" {
        return node_text(node, source).is_some_and(|t| t.contains("tput "));
    }
    literal_text_of_node(node, source).is_some_and(|raw| is_pure_ansi_text(&raw))
}

pub(crate) fn collect_function_summaries(
    node: Node,
    source: &str,
    base_vars: &HashMap<String, VarBinding>,
    summaries: &mut HashMap<String, FunctionSummary>,
    fn_order: &mut Vec<String>,
) {
    if is_non_code_bash_node(node.kind()) {
        return;
    }
    if node.kind() == "function_definition" {
        if let Some(name_node) = node.child_by_field_name("name")
            && let Some(name) = node_text(name_node, source)
            && let Some(body) = node.child_by_field_name("body")
        {
            if !summaries.contains_key(&name) {
                fn_order.push(name.clone());
            }
            let entry = summaries.entry(name).or_default();
            let mut env = Env {
                vars: base_vars.clone(),
                shift_offset: 0,
            };
            analyze_body(body, source, &mut env, entry);
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_function_summaries(child, source, base_vars, summaries, fn_order);
    }
}

fn analyze_body(node: Node, source: &str, env: &mut Env, summary: &mut FunctionSummary) {
    if is_non_code_bash_node(node.kind()) || node.kind() == "function_definition" {
        return;
    }
    match node.kind() {
        "declaration_command" => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.kind() == "variable_assignment" {
                    apply_assignment(child, source, env);
                } else if child.kind() == "variable_name"
                    && let Some(name) = node_text(child, source)
                {
                    env.vars.remove(&name);
                }
            }
        }
        "variable_assignment" => apply_assignment(node, source, env),
        "command" => analyze_command(node, source, env, summary),
        "subshell" | "for_statement" | "while_statement" | "until_statement" | "case_item" => {
            let mut inner = env.clone();
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                analyze_body(child, source, &mut inner, summary);
            }
        }
        "if_statement" => analyze_if(node, source, env, summary),
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                analyze_body(child, source, env, summary);
            }
        }
    }
}

fn analyze_if(node: Node, source: &str, env: &mut Env, summary: &mut FunctionSummary) {
    let mut branch_envs: Vec<Env> = Vec::new();
    let mut then_env = env.clone();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "elif_clause" | "else_clause" => {
                let mut b_env = env.clone();
                let mut bc = child.walk();
                for sub in child.children(&mut bc) {
                    analyze_body(sub, source, &mut b_env, summary);
                }
                branch_envs.push(b_env);
            }
            _ => analyze_body(child, source, &mut then_env, summary),
        }
    }
    branch_envs.insert(0, then_env);
    merge_branch_envs(env, &branch_envs);
}

fn merge_branch_envs(outer: &mut Env, branches: &[Env]) {
    let mut touched: HashSet<String> = HashSet::new();
    for b in branches {
        for (k, v) in &b.vars {
            if outer.vars.get(k) != Some(v) {
                touched.insert(k.clone());
            }
        }
        for k in outer.vars.keys() {
            if !b.vars.contains_key(k) {
                touched.insert(k.clone());
            }
        }
    }
    for key in touched {
        let mut all_same_param: Option<ParamRef> = None;
        let mut param_consistent = true;
        let mut result_literal: Option<String> = None;
        for b in branches {
            match b.vars.get(&key) {
                Some(VarBinding::Param(p)) => match all_same_param {
                    None => all_same_param = Some(*p),
                    Some(prev) if prev != *p => param_consistent = false,
                    _ => {}
                },
                Some(VarBinding::Literal(s)) => {
                    param_consistent = false;
                    if starts_with_result_word(s) {
                        result_literal.get_or_insert_with(|| s.clone());
                    }
                }
                None => param_consistent = false,
            }
        }
        if param_consistent && let Some(p) = all_same_param {
            outer.vars.insert(key, VarBinding::Param(p));
        } else if let Some(lit) = result_literal {
            outer.vars.insert(key, VarBinding::Literal(lit));
        } else {
            outer.vars.remove(&key);
        }
    }
}

fn apply_assignment(node: Node, source: &str, env: &mut Env) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    if name_node.kind() != "variable_name" {
        return;
    }
    let Some(var_name) = node_text(name_node, source) else {
        return;
    };
    let Some(val_node) = node.child_by_field_name("value") else {
        env.vars.remove(&var_name);
        return;
    };
    if let Some(p) = exact_param_of_node(val_node, source, env) {
        env.vars.insert(var_name, VarBinding::Param(p));
    } else if let Some(lit) = literal_text_of_node(val_node, source) {
        env.vars.insert(var_name, VarBinding::Literal(lit));
    } else {
        env.vars.remove(&var_name);
    }
}

fn analyze_command(node: Node, source: &str, env: &mut Env, summary: &mut FunctionSummary) {
    let Some((cmd_name, args)) = unwrap_command(node, source) else {
        return;
    };

    if cmd_name == "shift" {
        let step = args
            .first()
            .and_then(|a| extract_bash_arg_text(*a, source))
            .and_then(|t| t.parse::<usize>().ok())
            .unwrap_or(1);
        env.shift_offset = env.shift_offset.saturating_add(step);
        return;
    }

    if cmd_name == "echo" {
        if !redirects_stdout_to_file(node, source) {
            let pieces = echo_pieces(&args, source, env);
            if let Some(params) = extract_result_print_params(&pieces) {
                summary.direct_prints.push(params);
            }
        }
        return;
    }

    if cmd_name == "printf" {
        if !redirects_stdout_to_file(node, source)
            && let Some(pieces) = printf_pieces(&args, source, env)
            && let Some(params) = extract_result_print_params(&pieces)
        {
            summary.direct_prints.push(params);
        }
        return;
    }

    let arg_flows: Vec<ArgFlow> = args
        .iter()
        .map(|arg| {
            let exact = exact_param_of_node(*arg, source, env);
            let pieces = node_to_pieces(*arg, source, env);
            let mentioned = collect_piece_params(&pieces);
            ArgFlow { exact, mentioned }
        })
        .collect();

    summary.calls.push(CallSite {
        callee: cmd_name,
        args: arg_flows,
    });
}

fn unwrap_command<'a>(node: Node<'a>, source: &str) -> Option<(String, Vec<Node<'a>>)> {
    let mut cmd_name = command_name_text(node, source)?;
    let mut args = command_arguments(node);
    if matches!(cmd_name.as_str(), "command" | "builtin") {
        let mut iter = args.into_iter();
        let mut inner = None;
        for arg in iter.by_ref() {
            let t = node_text(arg, source)?;
            if t == "--" {
                inner = iter.next().and_then(|a| node_text(a, source));
                break;
            }
            if !t.starts_with('-') {
                inner = Some(t);
                break;
            }
        }
        cmd_name = inner?;
        args = iter.collect();
    }
    Some((cmd_name, args))
}

fn redirects_stdout_to_file(cmd: Node, source: &str) -> bool {
    let mut cursor = cmd.walk();
    for redir in cmd.children_by_field_name("redirect", &mut cursor) {
        if file_redirect_targets_stdout_file(redir, source) {
            return true;
        }
    }
    if let Some(parent) = cmd.parent()
        && parent.kind() == "redirected_statement"
    {
        let mut pcur = parent.walk();
        for redir in parent.children_by_field_name("redirect", &mut pcur) {
            if file_redirect_targets_stdout_file(redir, source) {
                return true;
            }
        }
    }
    false
}

fn file_redirect_targets_stdout_file(redir: Node, source: &str) -> bool {
    if redir.kind() != "file_redirect" {
        return false;
    }
    let descriptor = redir.child_by_field_name("descriptor").and_then(|d| node_text(d, source));
    let mut op = None;
    let mut cursor = redir.walk();
    for child in redir.children(&mut cursor) {
        if !child.is_named()
            && let Some(t) = node_text(child, source)
            && matches!(t.as_str(), ">" | ">>" | ">|" | "&>" | "&>>" | ">&")
        {
            op = Some(t);
            break;
        }
    }
    let Some(op) = op else {
        return false;
    };
    let affects_stdout = matches!(op.as_str(), "&>" | "&>>") || matches!(descriptor.as_deref(), None | Some("1"));
    if !affects_stdout {
        return false;
    }
    if op == ">&" {
        let mut dcur = redir.walk();
        let dest = redir.children_by_field_name("destination", &mut dcur).next().and_then(|d| node_text(d, source));
        return !matches!(dest.as_deref(), Some("1" | "2"));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tree_sitter::Parser;

    proptest! {
        #[test]
        fn shift_offset_accumulates_additively_across_sequential_shifts(
            a in 1usize..=4,
            b in 1usize..=4,
            slot in 1usize..=4,
        ) {
            let source = format!("f() {{ shift {a}; shift {b}; local msg=\"${slot}\"; echo \"ok $msg\"; }}\n");
            let mut parser = Parser::new();
            parser.set_language(&tree_sitter_bash::LANGUAGE.into()).expect("bash");
            let tree = parser.parse(&source, None).expect("parse");
            let mut summaries = HashMap::new();
            let mut order = Vec::new();
            collect_function_summaries(tree.root_node(), &source, &HashMap::new(), &mut summaries, &mut order);
            prop_assert_eq!(&summaries["f"].direct_prints, &vec![vec![ParamRef::Pos(a + b + slot)]]);
        }
    }
}
