pub mod shell;
pub mod shell_analyze;
pub mod shell_helpers;
pub mod shell_print;
pub mod swift;
pub mod swift_syntax;

use crate::parse::SpecNode;
use crate::parse::registry::FrameworkDef;
use crate::parse::shared::SharedExampleRegistry;
use tree_sitter::Node;

pub fn language(name: &str) -> Option<tree_sitter::Language> {
    match name {
        "ruby" => Some(tree_sitter_ruby::LANGUAGE.into()),
        "rust" => Some(tree_sitter_rust::LANGUAGE.into()),
        "python" => Some(tree_sitter_python::LANGUAGE.into()),
        "javascript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "go" => Some(tree_sitter_go::LANGUAGE.into()),
        "elixir" => Some(tree_sitter_elixir::LANGUAGE.into()),
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        "php" => Some(tree_sitter_php::LANGUAGE_PHP.into()),
        "swift" => Some(tree_sitter_swift::LANGUAGE.into()),
        "bash" => Some(tree_sitter_bash::LANGUAGE.into()),
        _ => None,
    }
}

pub fn parse(handler: &str, root: Node, source: &str, path: &str, framework: &FrameworkDef, shared: Option<&SharedExampleRegistry>) -> Vec<SpecNode> {
    match handler {
        "swift" => swift::parse(root, source, path, framework, shared),
        "bats" => shell::parse_bats(root, source),
        "shell" => shell::parse_shell(root, source, path),
        "shellspec" => shell::parse_shellspec(root, source),
        _ => Vec::new(),
    }
}

pub fn scan_types(handler: &str, root: Node, source: &str, framework: &FrameworkDef, registry: &mut SharedExampleRegistry) {
    if handler == "swift" {
        swift::scan_types(root, source, framework, registry);
    }
}

pub fn has_inheritance_keyword(handler: &str, content: &str) -> bool {
    if handler == "swift" { swift::has_inheritance_keyword(content) } else { false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn unknown_language_name_never_returns_a_grammar(
            name in "[a-z]{1,12}",
        ) {
            let known = ["ruby", "rust", "python", "javascript", "go", "elixir", "java", "php", "swift", "bash"];
            prop_assert_eq!(language(&name).is_some(), known.contains(&name.as_str()));
        }
    }
}
