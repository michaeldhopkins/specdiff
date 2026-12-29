use tree_sitter::Parser;

/// The bash grammar's scanner passes characters above 255 to C's `isdigit`, which reads out of
/// bounds on glibc and can crash. Non-ASCII bytes are masked one for one, so node offsets still
/// match `source`.
pub(crate) fn parse_source(parser: &mut Parser, language: &str, source: &str) -> Option<tree_sitter::Tree> {
    if language != "bash" || source.is_ascii() {
        return parser.parse(source, None);
    }
    let masked: Vec<u8> = source.bytes().map(|byte| if byte.is_ascii() { byte } else { b'x' }).collect();
    parser.parse(&masked, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shell_source_is_masked() {
        let mut parser = Parser::new();
        parser.set_language(&tree_sitter_python::LANGUAGE.into()).expect("python grammar");
        let tree = parse_source(&mut parser, "python", "\u{201c}").expect("a tree");
        assert!(tree.root_node().has_error(), "a curly quote is not Python; masked, it would read as a name");
    }

    proptest::proptest! {
        #[test]
        fn a_masked_tree_spans_the_same_bytes_as_its_source(source in ".{0,80}") {
            let mut parser = Parser::new();
            parser.set_language(&tree_sitter_bash::LANGUAGE.into()).expect("bash grammar");
            let tree = parse_source(&mut parser, "bash", &source).expect("a tree");
            let ascii: String = source.bytes().map(|byte| if byte.is_ascii() { char::from(byte) } else { 'x' }).collect();
            let plain = parser.parse(&ascii, None).expect("a tree");
            proptest::prop_assert_eq!(tree.root_node().byte_range(), plain.root_node().byte_range());
            proptest::prop_assert_eq!(tree.root_node().to_sexp(), plain.root_node().to_sexp());
            proptest::prop_assert!(tree.root_node().end_byte() <= source.len());
        }
    }
}
