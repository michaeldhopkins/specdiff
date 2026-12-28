use crate::parse::engine::node_text;
use crate::parse::{ParamInfo, SpecKind, SpecNode};
use tree_sitter::Node;

pub(crate) fn try_xctest_method(node: Node, source: &str) -> Option<SpecNode> {
    if has_disallowed_xctest_modifier(node, source) || has_any_parameter(node) || has_non_void_return_type(node, source) {
        return None;
    }
    let name_node = node.child_by_field_name("name")?;
    let raw_name = strip_backticks(&node_text(name_node, source)?);
    if !raw_name.starts_with("test") {
        return None;
    }
    Some(SpecNode::spec(normalize_xctest_name(&raw_name), node.start_position().row + 1))
}

pub(crate) fn try_swift_testing_function(node: Node, source: &str) -> Option<SpecNode> {
    let attr = find_swift_attribute(node, source, "Test")?;
    let name_node = node.child_by_field_name("name")?;
    let fallback = strip_backticks(&node_text(name_node, source)?);
    let name = extract_attr_display_name(attr, source).unwrap_or(fallback);
    if name.is_empty() {
        return None;
    }
    Some(SpecNode {
        name,
        kind: SpecKind::Spec,
        children: Vec::new(),
        line: node.start_position().row + 1,
        parameterized: extract_swift_test_arguments_count(attr, source),
        name_is_dynamic: false,
    })
}

pub(crate) fn find_swift_attribute<'a>(node: Node<'a>, source: &str, name: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut mc = child.walk();
            for m in child.children(&mut mc) {
                if m.kind() == "attribute" && attribute_has_name(m, source, name) {
                    return Some(m);
                }
            }
        }
    }
    None
}

pub(crate) fn extract_attr_display_name(attr: Node, source: &str) -> Option<String> {
    let mut after_open_paren = false;
    let mut cursor = attr.walk();
    for child in attr.children(&mut cursor) {
        if child.kind() == "(" {
            after_open_paren = true;
            continue;
        }
        if !after_open_paren {
            continue;
        }
        if child.kind() == ")" || child.kind() == "," {
            return None;
        }
        if child.is_named() {
            if matches!(child.kind(), "comment" | "multiline_comment") {
                continue;
            }
            return extract_swift_string(child, source).filter(|s| !s.is_empty());
        }
    }
    None
}

pub(crate) fn strip_backticks(name: &str) -> String {
    if name.len() >= 2 && name.starts_with('`') && name.ends_with('`') {
        name[1..name.len() - 1].to_string()
    } else {
        name.to_string()
    }
}

pub(crate) fn normalize_type_name(raw: &str) -> String {
    let mut no_generics = String::with_capacity(raw.len());
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => no_generics.push(ch),
            _ => {}
        }
    }
    no_generics
        .split('.')
        .map(|seg| strip_backticks(seg.trim()))
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

pub(crate) fn normalize_xctest_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("test_")
        && !rest.is_empty()
    {
        return rest.replace('_', " ");
    }
    if let Some(rest) = name.strip_prefix("test")
        && rest.starts_with(|c: char| c.is_ascii_uppercase())
    {
        return rest.to_string();
    }
    name.to_string()
}

fn has_disallowed_xctest_modifier(node: Node, source: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut mc = child.walk();
            for m in child.children(&mut mc) {
                let text = node_text(m, source).unwrap_or_default();
                if matches!(text.trim(), "private" | "fileprivate" | "static" | "class") {
                    return true;
                }
            }
        }
    }
    false
}

fn has_any_parameter(node: Node) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|c| c.kind() == "parameter")
}

fn has_non_void_return_type(node: Node, source: &str) -> bool {
    let mut saw_arrow = false;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "->" {
            saw_arrow = true;
        } else if saw_arrow && child.is_named() {
            if child.kind() == "function_body" {
                return false;
            }
            let text = node_text(child, source).unwrap_or_default();
            let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            return !matches!(compact.as_str(), "Void" | "()" | "Swift.Void");
        }
    }
    false
}

fn attribute_has_name(attr: Node, source: &str, expected: &str) -> bool {
    let mut cursor = attr.walk();
    for child in attr.children(&mut cursor) {
        if child.kind() == "user_type" {
            let text = node_text(child, source).unwrap_or_default();
            let trimmed = text.trim();
            return trimmed == expected || trimmed.rsplit('.').next() == Some(expected);
        }
    }
    false
}

fn extract_swift_string(node: Node, source: &str) -> Option<String> {
    if node.kind() == "raw_string_literal" {
        return extract_swift_raw_string(node, source);
    }
    let is_multiline = match node.kind() {
        "line_string_literal" => false,
        "multi_line_string_literal" => true,
        _ => return None,
    };
    let mut has_interpolation = false;
    let mut parts = String::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "line_str_text" | "multi_line_str_text" => {
                if let Some(t) = node_text(child, source) {
                    parts.push_str(&t);
                }
            }
            "\"" if is_multiline => parts.push('"'),
            "str_escaped_char" => {
                if let Some(t) = node_text(child, source) {
                    parts.push_str(&unescape_swift_char(&t));
                }
            }
            "interpolated_expression" => {
                has_interpolation = true;
            }
            _ => {}
        }
    }
    let raw_out = if !has_interpolation {
        parts
    } else {
        let raw = node_text(node, source)?;
        raw.trim_matches('"').to_string()
    };
    if is_multiline {
        Some(normalize_multiline_string(&raw_out))
    } else {
        Some(raw_out)
    }
}

fn extract_swift_raw_string(node: Node, source: &str) -> Option<String> {
    let raw = node_text(node, source)?;
    let hashes = raw.bytes().take_while(|&b| b == b'#').count();
    let inner = raw.get(hashes..raw.len().saturating_sub(hashes))?;
    if let Some(multi) = inner.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")) {
        Some(normalize_multiline_string(multi))
    } else if let Some(single) = inner.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Some(single.to_string())
    } else {
        Some(inner.to_string())
    }
}

fn normalize_multiline_string(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

fn unescape_swift_char(escaped: &str) -> String {
    match escaped {
        "\\\"" => "\"".to_string(),
        "\\'" => "'".to_string(),
        "\\\\" => "\\".to_string(),
        "\\n" => "\n".to_string(),
        "\\t" => "\t".to_string(),
        "\\r" => "\r".to_string(),
        other => other.to_string(),
    }
}

fn extract_swift_test_arguments_count(attr: Node, source: &str) -> Option<ParamInfo> {
    let mut cursor = attr.walk();
    let children: Vec<Node> = attr.children(&mut cursor).collect();
    let mut idx = 0;
    while idx < children.len() {
        let child = children[idx];
        if child.kind() == "simple_identifier"
            && node_text(child, source).as_deref() == Some("arguments")
            && children.get(idx + 1).is_some_and(|n| n.kind() == ":")
        {
            let mut arg_exprs = Vec::new();
            let mut j = idx + 2;
            while j < children.len() {
                let c = children[j];
                if c.kind() == ")" {
                    break;
                }
                if c.kind() == "," {
                    j += 1;
                    continue;
                }
                if c.kind() == "simple_identifier" && children.get(j + 1).is_some_and(|n| n.kind() == ":") {
                    break;
                }
                if c.is_named() && !matches!(c.kind(), "comment" | "multiline_comment") {
                    arg_exprs.push(c);
                }
                j += 1;
            }
            return count_swift_argument_exprs(&arg_exprs, source).map(|case_count| ParamInfo {
                case_count,
                labels: Vec::new(),
            });
        }
        idx += 1;
    }
    None
}

fn count_swift_argument_exprs(exprs: &[Node], source: &str) -> Option<usize> {
    match exprs {
        [single] => count_swift_collection(*single, source).filter(|&n| n > 0),
        [first, second] => {
            let a = count_swift_collection(*first, source)?;
            let b = count_swift_collection(*second, source)?;
            a.checked_mul(b).filter(|&n| n > 0)
        }
        _ => None,
    }
}

fn count_swift_collection(node: Node, source: &str) -> Option<usize> {
    match node.kind() {
        "array_literal" => {
            let mut cursor = node.walk();
            let count = node
                .children(&mut cursor)
                .filter(|c| c.is_named() && !matches!(c.kind(), "comment" | "multiline_comment"))
                .count();
            (count > 0).then_some(count)
        }
        "dictionary_literal" => {
            let mut cursor = node.walk();
            let count = node.children_by_field_name("key", &mut cursor).count();
            (count > 0).then_some(count)
        }
        "range_expression" => count_swift_range(node, source),
        "call_expression" => count_swift_zip(node, source),
        _ => None,
    }
}

fn count_swift_range(node: Node, source: &str) -> Option<usize> {
    let start: i64 = node_text(node.child_by_field_name("start")?, source)?.trim().replace('_', "").parse().ok()?;
    let end: i64 = node_text(node.child_by_field_name("end")?, source)?.trim().replace('_', "").parse().ok()?;
    let op = node_text(node.child_by_field_name("op")?, source)?;
    let diff = match op.as_str() {
        "..." => end.checked_sub(start)?.checked_add(1)?,
        "..<" => end.checked_sub(start)?,
        _ => return None,
    };
    usize::try_from(diff).ok().filter(|&n| n > 0)
}

fn count_swift_zip(node: Node, source: &str) -> Option<usize> {
    let mut cursor = node.walk();
    let mut callee = None;
    let mut suffix = None;
    for child in node.children(&mut cursor) {
        if child.kind() == "simple_identifier" && callee.is_none() {
            callee = node_text(child, source);
        } else if child.kind() == "call_suffix" {
            suffix = Some(child);
        }
    }
    if callee.as_deref() != Some("zip") {
        return None;
    }
    let suffix = suffix?;
    let mut sc = suffix.walk();
    let value_args = suffix.children(&mut sc).find(|c| c.kind() == "value_arguments")?;
    let mut ac = value_args.walk();
    let mut counts = Vec::new();
    for arg in value_args.children(&mut ac) {
        if arg.kind() == "value_argument"
            && let Some(val) = arg.child_by_field_name("value")
        {
            counts.push(count_swift_collection(val, source)?);
        }
    }
    if counts.len() == 2 {
        let m = counts[0].min(counts[1]);
        (m > 0).then_some(m)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_xctest_name, strip_backticks};
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn strip_backticks_unwraps_matching_outer_backticks_only(
            inner in "[a-zA-Z0-9 _!-]{1,20}",
        ) {
            let wrapped = format!("`{inner}`");
            prop_assert_eq!(strip_backticks(&wrapped), inner.clone());
            prop_assert_eq!(strip_backticks(&inner), inner);
        }

        #[test]
        fn normalize_xctest_name_never_returns_empty_for_non_empty_input(
            name in "test[A-Za-z0-9_]{0,16}",
        ) {
            let normalized = normalize_xctest_name(&name);
            prop_assert!(!normalized.is_empty());
        }
    }
}
