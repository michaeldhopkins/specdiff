use crate::parse::engine::node_text;
use crate::parse::handlers::shell::unescape_bash_double_quoted;
use crate::parse::handlers::shell_analyze::{Env, VarBinding};
use tree_sitter::Node;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ParamRef {
    Pos(usize),
    Rest(usize),
}

#[derive(Debug, Clone)]
pub(crate) enum Piece {
    Literal(String),
    Param(ParamRef),
    Dynamic,
}

pub(crate) fn is_pure_ansi_text(raw: &str) -> bool {
    let unescaped = unescape_escapes(raw);
    unescaped.contains('\x1b') && strip_leading_ws_and_ansi(&unescaped).is_empty()
}

pub(crate) fn echo_pieces(args: &[Node], source: &str, env: &Env) -> Vec<Piece> {
    let mut idx = 0;
    let mut interpret_escapes = false;
    while let Some(raw) = args.get(idx).and_then(|a| node_text(*a, source)) {
        let Some(flags) = raw
            .strip_prefix('-')
            .filter(|f| !f.is_empty() && f.chars().all(|c| matches!(c, 'n' | 'e' | 'E')))
        else {
            break;
        };
        if flags.contains('e') {
            interpret_escapes = true;
        }
        if flags.contains('E') {
            interpret_escapes = false;
        }
        idx += 1;
    }
    let mut raw_pieces = Vec::new();
    for arg in &args[idx..] {
        let mut arg_pieces = node_to_pieces(*arg, source, env);
        if interpret_escapes {
            unescape_literal_pieces(&mut arg_pieces);
        }
        raw_pieces.extend(arg_pieces);
        raw_pieces.push(Piece::Literal(" ".to_string()));
    }
    coalesce_pieces(raw_pieces)
}

pub(crate) fn printf_pieces(args: &[Node], source: &str, env: &Env) -> Option<Vec<Piece>> {
    let mut idx = 0;
    if let Some(&first) = args.first() {
        let raw = node_text(first, source)?;
        if raw == "-v" {
            return None;
        }
        if raw == "--" {
            idx = 1;
        }
    }
    let fmt_node = *args.get(idx)?;
    let val_args = &args[idx + 1..];
    let mut out = Vec::new();
    let mut val_idx = 0usize;
    for piece in node_to_pieces(fmt_node, source, env) {
        match piece {
            Piece::Param(p) => out.push(Piece::Param(p)),
            Piece::Dynamic => out.push(Piece::Dynamic),
            Piece::Literal(fmt) => expand_printf_literal(&fmt, val_args, &mut val_idx, source, env, &mut out),
        }
    }
    Some(coalesce_pieces(out))
}

fn expand_printf_literal(fmt: &str, val_args: &[Node], val_idx: &mut usize, source: &str, env: &Env, out: &mut Vec<Piece>) {
    let unescaped = unescape_escapes(fmt);
    let bytes = unescaped.as_bytes();
    let mut i = 0;
    let mut lit = String::new();
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let Some(ch) = unescaped[i..].chars().next() else { break };
            lit.push(ch);
            i += ch.len_utf8();
        } else if bytes.get(i + 1) == Some(&b'%') {
            lit.push('%');
            i += 2;
        } else if let Some((end, extra_stars, conv)) = parse_printf_spec(&unescaped[i..]) {
            if !lit.is_empty() {
                out.push(Piece::Literal(std::mem::take(&mut lit)));
            }
            *val_idx = val_idx.saturating_add(extra_stars);
            if let Some(&arg_node) = val_args.get(*val_idx) {
                let mut arg_pieces = node_to_pieces(arg_node, source, env);
                if conv == b'b' {
                    unescape_literal_pieces(&mut arg_pieces);
                }
                out.extend(arg_pieces);
            }
            *val_idx = val_idx.saturating_add(1);
            i += end;
        } else {
            lit.push('%');
            i += 1;
        }
    }
    if !lit.is_empty() {
        out.push(Piece::Literal(lit));
    }
}

fn unescape_literal_pieces(pieces: &mut [Piece]) {
    for p in pieces {
        if let Piece::Literal(s) = p {
            *s = unescape_escapes(s);
        }
    }
}

fn parse_printf_spec(s: &str) -> Option<(usize, usize, u8)> {
    let bytes = s.as_bytes();
    let mut rest = bytes.get(1..)?;
    let mut stars = 0usize;
    let flags = rest.iter().take_while(|b| matches!(b, b'-' | b'+' | b' ' | b'#' | b'0')).count();
    rest = &rest[flags..];
    let advance_width = |r: &mut &[u8], count: &mut usize| {
        if let Some(tail) = r.strip_prefix(b"*") {
            *count += 1;
            *r = tail;
        } else {
            let digits = r.iter().take_while(|b| b.is_ascii_digit()).count();
            *r = &r[digits..];
        }
    };
    advance_width(&mut rest, &mut stars);
    if let Some(tail) = rest.strip_prefix(b".") {
        rest = tail;
        advance_width(&mut rest, &mut stars);
    }
    let (&conv, tail) = rest.split_first()?;
    matches!(
        conv,
        b's' | b'b' | b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'c' | b'q' | b'a' | b'A'
    )
    .then_some((bytes.len() - tail.len(), stars, conv))
}

pub(crate) fn node_to_pieces(node: Node, source: &str, env: &Env) -> Vec<Piece> {
    match node.kind() {
        "raw_string" => literal_text_of_node(node, source).map_or_else(Vec::new, |s| vec![Piece::Literal(s)]),
        "ansi_c_string" => literal_text_of_node(node, source).map_or_else(Vec::new, |s| vec![Piece::Literal(unescape_escapes(&s))]),
        "simple_expansion" | "expansion" => vec![resolve_expansion_piece(node, source, env)],
        "string" => {
            let mut out = Vec::new();
            let mut cursor = node.walk();
            for child in node.children(&mut cursor).filter(|c| c.is_named()) {
                match child.kind() {
                    "string_content" => {
                        if let Some(t) = node_text(child, source) {
                            out.push(Piece::Literal(unescape_bash_double_quoted(&t)));
                        }
                    }
                    "simple_expansion" | "expansion" => out.push(resolve_expansion_piece(child, source, env)),
                    _ => out.push(Piece::Dynamic),
                }
            }
            out
        }
        "concatenation" => {
            let mut out = Vec::new();
            let mut cursor = node.walk();
            for child in node.children(&mut cursor).filter(|c| c.is_named()) {
                out.extend(node_to_pieces(child, source, env));
            }
            out
        }
        "command_substitution" | "arithmetic_expansion" => vec![Piece::Dynamic],
        _ => node_text(node, source).map_or_else(Vec::new, |s| vec![Piece::Literal(s)]),
    }
}

pub(crate) fn exact_param_of_node(node: Node, source: &str, env: &Env) -> Option<ParamRef> {
    match coalesce_pieces(node_to_pieces(node, source, env)).as_slice() {
        [Piece::Param(p)] => Some(*p),
        _ => None,
    }
}

pub(crate) fn literal_text_of_node(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "raw_string" => node_text(node, source).map(|t| t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(&t).to_string()),
        "ansi_c_string" => node_text(node, source).map(|t| t.strip_prefix("$'").and_then(|s| s.strip_suffix('\'')).unwrap_or(&t).to_string()),
        "string" => {
            let mut combined = String::new();
            let mut cursor = node.walk();
            for child in node.children(&mut cursor).filter(|c| c.is_named()) {
                if child.kind() != "string_content" {
                    return None;
                }
                combined.push_str(&unescape_bash_double_quoted(&node_text(child, source)?));
            }
            Some(combined)
        }
        "word" | "number" => node_text(node, source),
        _ => None,
    }
}

fn resolve_expansion_piece(node: Node, source: &str, env: &Env) -> Piece {
    let Some(var_name) = expansion_var_name(node, source) else {
        return Piece::Dynamic;
    };
    if matches!(var_name.as_str(), "@" | "*") {
        return Piece::Param(ParamRef::Rest(1 + env.shift_offset));
    }
    if let Ok(n) = var_name.parse::<usize>()
        && n >= 1
    {
        return Piece::Param(ParamRef::Pos(n + env.shift_offset));
    }
    match env.vars.get(&var_name) {
        Some(VarBinding::Param(p)) => Piece::Param(*p),
        Some(VarBinding::Literal(s)) => Piece::Literal(s.clone()),
        None => Piece::Dynamic,
    }
}

fn expansion_var_name(node: Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            if node_text(child, source).is_some_and(|t| matches!(t.as_str(), "#" | "!")) {
                return None;
            }
            continue;
        }
        return matches!(child.kind(), "variable_name" | "special_variable_name")
            .then(|| node_text(child, source))
            .flatten();
    }
    None
}

fn coalesce_pieces(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match (out.last_mut(), piece) {
            (Some(Piece::Literal(prev)), Piece::Literal(next)) => prev.push_str(&next),
            (_, p) => out.push(p),
        }
    }
    out
}

pub(crate) fn collect_piece_params(pieces: &[Piece]) -> Vec<ParamRef> {
    let mut out = Vec::new();
    for piece in pieces {
        if let Piece::Param(p) = piece
            && !out.contains(p)
        {
            out.push(*p);
        }
    }
    out
}

pub(crate) fn extract_result_print_params(pieces: &[Piece]) -> Option<Vec<ParamRef>> {
    let first_idx = pieces
        .iter()
        .position(|p| !matches!(p, Piece::Literal(s) if strip_leading_ws_and_ansi(s).is_empty()))?;
    let Piece::Literal(first) = &pieces[first_idx] else {
        return None;
    };
    let (rest, bracketed) = match_result_word_prefix(first)?;
    if !bracketed && rest.is_empty() && matches!(pieces.get(first_idx + 1), Some(Piece::Param(_))) {
        return None;
    }
    let params = collect_piece_params(pieces);
    (!params.is_empty()).then_some(params)
}

pub(crate) fn starts_with_result_word(s: &str) -> bool {
    match_result_word_prefix(s).is_some()
}

fn match_result_word_prefix(s: &str) -> Option<(&str, bool)> {
    let trimmed = strip_leading_ws_and_ansi(s);
    let (bracketed, body) = trimmed.strip_prefix('[').map_or((false, trimmed), |r| (true, r));
    let after_word = match_not_ok_prefix(body)
        .or_else(|| strip_ascii_ci_prefix(body, "pass"))
        .or_else(|| strip_ascii_ci_prefix(body, "fail"))
        .or_else(|| strip_ascii_ci_prefix(body, "ok"))?;
    if bracketed {
        after_word.strip_prefix(']').map(|r| (r, true))
    } else if after_word.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
        None
    } else {
        Some((after_word, false))
    }
}

fn match_not_ok_prefix(s: &str) -> Option<&str> {
    let rest = strip_ascii_ci_prefix(s, "not")?;
    let trimmed = rest.trim_start_matches([' ', '\t']);
    (trimmed.len() < rest.len()).then(|| strip_ascii_ci_prefix(trimmed, "ok")).flatten()
}

fn strip_ascii_ci_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

fn strip_leading_ws_and_ansi(mut s: &str) -> &str {
    loop {
        let before = s;
        s = s.trim_ascii_start();
        if let Some(after_esc) = s.strip_prefix("\x1b[") {
            let bytes = after_esc.as_bytes();
            let mut i = 0;
            while bytes.get(i).is_some_and(|b| b.is_ascii_digit() || matches!(b, b';' | b'?')) {
                i += 1;
            }
            if bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
                s = &after_esc[i + 1..];
            }
        }
        if s.len() == before.len() {
            return s;
        }
    }
}

fn unescape_escapes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && let Some((ch, consumed)) = decode_escape(&bytes[i + 1..])
        {
            out.push(ch);
            i += 1 + consumed;
        } else if let Some(ch) = s[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn decode_escape(after: &[u8]) -> Option<(char, usize)> {
    let (&first, rest) = after.split_first()?;
    match first {
        b'n' => Some(('\n', 1)),
        b't' => Some(('\t', 1)),
        b'r' => Some(('\r', 1)),
        b'e' | b'E' => Some(('\x1b', 1)),
        b'x' => parse_radix_escape(rest, 2, 16).map(|(ch, n)| (ch, 1 + n)),
        b'0'..=b'7' => {
            if first == b'0' && rest.first().is_some_and(|b| matches!(b, b'0'..=b'7')) {
                parse_radix_escape(rest, 3, 8).map(|(ch, n)| (ch, 1 + n))
            } else {
                parse_radix_escape(after, 3, 8)
            }
        }
        _ => None,
    }
}

fn parse_radix_escape(bytes: &[u8], max_len: usize, radix: u32) -> Option<(char, usize)> {
    let slice = &bytes[..max_len.min(bytes.len())];
    let len = slice.iter().take_while(|b| (**b as char).is_digit(radix)).count();
    let digits = std::str::from_utf8(&slice[..len]).ok()?;
    u8::from_str_radix(digits, radix).ok().map(|v| (v as char, len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn result_word_matching_is_case_insensitive_and_ignores_leading_whitespace_and_ansi(
            ws in "[ \t]{0,6}",
            ansi in prop_oneof![Just(""), Just("\x1b[32m"), Just("\x1b[1;31m")],
            word in prop_oneof![Just("ok"), Just("OK"), Just("Pass"), Just("FAIL"), Just("not ok"), Just("NOT OK")],
            sep in prop_oneof![Just(" "), Just(": "), Just(" - "), Just("\t")],
        ) {
            let line = format!("{ws}{ansi}{word}{sep}");
            prop_assert!(starts_with_result_word(&line));
            let pieces = vec![Piece::Literal(line), Piece::Param(ParamRef::Pos(2))];
            prop_assert_eq!(extract_result_print_params(&pieces), Some(vec![ParamRef::Pos(2)]));
        }

        #[test]
        fn unescape_escapes_never_panics_on_arbitrary_input(s in ".{0,128}") {
            let out = unescape_escapes(&s);
            prop_assert!(out.len() <= s.len());
        }
    }
}
