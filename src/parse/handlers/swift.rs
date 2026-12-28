use crate::parse::SpecNode;
use crate::parse::engine::node_text;
use crate::parse::handlers::swift_syntax::{
    extract_attr_display_name, find_swift_attribute, normalize_type_name, try_swift_testing_function, try_xctest_method,
};
use crate::parse::registry::FrameworkDef;
use crate::parse::shared::SharedExampleRegistry;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

struct SwiftContext<'a> {
    source: &'a str,
    local_classes: HashMap<String, Vec<String>>,
    local_xctest_methods: HashMap<String, Vec<SpecNode>>,
    shared: Option<&'a SharedExampleRegistry>,
}

pub fn parse(root: Node, source: &str, _path: &str, _framework: &FrameworkDef, shared: Option<&SharedExampleRegistry>) -> Vec<SpecNode> {
    let mut local_classes = HashMap::new();
    let mut local_xctest_methods = HashMap::new();
    collect_local_classes(root, source, &mut local_classes, &mut local_xctest_methods);
    collect_extension_xctest_methods(root, source, &mut local_xctest_methods);
    let ctx = SwiftContext {
        source,
        local_classes,
        local_xctest_methods,
        shared,
    };
    parse_scope(root, &ctx)
}

pub fn has_inheritance_keyword(content: &str) -> bool {
    content.contains(':') || content.contains("extension ")
}

pub fn scan_types(root: Node, source: &str, _framework: &FrameworkDef, registry: &mut SharedExampleRegistry) {
    let mut local_classes = HashMap::new();
    let mut local_xctest_methods = HashMap::new();
    collect_local_classes(root, source, &mut local_classes, &mut local_xctest_methods);

    let mut extension_methods: HashMap<String, Vec<SpecNode>> = HashMap::new();
    collect_extension_xctest_methods(root, source, &mut extension_methods);

    for (name, refs) in local_classes {
        let mut specs = local_xctest_methods.remove(&name).unwrap_or_default();
        if let Some(extra) = extension_methods.remove(&name) {
            specs.extend(extra);
        }
        registry.register_type(name.clone(), specs);
        registry.set_type_refs(name, refs);
    }
}

fn collect_local_classes(node: Node, source: &str, classes: &mut HashMap<String, Vec<String>>, methods: &mut HashMap<String, Vec<SpecNode>>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "class_declaration" {
            let decl_kind = declaration_kind(child, source);
            if decl_kind.as_deref() == Some("class")
                && let Some(name) = type_declaration_name(child, source)
            {
                let supers = supertypes(child, source);
                classes.entry(name.clone()).or_default().extend(supers);
                if let Some(body) = child.child_by_field_name("body") {
                    let body_methods = collect_direct_xctest_methods(body, source);
                    methods.entry(name).or_default().extend(body_methods);
                }
            }
            if let Some(body) = child.child_by_field_name("body") {
                collect_local_classes(body, source, classes, methods);
            }
        }
    }
}

fn collect_extension_xctest_methods(node: Node, source: &str, out: &mut HashMap<String, Vec<SpecNode>>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "class_declaration"
            && declaration_kind(child, source).as_deref() == Some("extension")
            && let Some(name) = type_declaration_name(child, source)
            && let Some(body) = child.child_by_field_name("body")
        {
            out.entry(name).or_default().extend(collect_direct_xctest_methods(body, source));
        }
    }
}

fn collect_direct_xctest_methods(body: Node, source: &str) -> Vec<SpecNode> {
    let mut out = Vec::new();
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        if child.kind() == "function_declaration"
            && find_swift_attribute(child, source, "Test").is_none()
            && let Some(spec) = try_xctest_method(child, source)
        {
            out.push(spec);
        }
    }
    out
}

struct ScopeExtensions<'a> {
    by_type: HashMap<String, Vec<Node<'a>>>,
    claimed: HashSet<String>,
}

fn parse_scope(scope: Node, ctx: &SwiftContext<'_>) -> Vec<SpecNode> {
    let mut by_type: HashMap<String, Vec<Node>> = HashMap::new();
    let mut cursor = scope.walk();
    for child in scope.children(&mut cursor) {
        if child.kind() == "class_declaration"
            && declaration_kind(child, ctx.source).as_deref() == Some("extension")
            && let Some(target) = type_declaration_name(child, ctx.source)
        {
            by_type.entry(target).or_default().push(child);
        }
    }

    let mut exts = ScopeExtensions {
        by_type,
        claimed: HashSet::new(),
    };
    let mut results = Vec::new();
    let mut cursor = scope.walk();
    for child in scope.children(&mut cursor) {
        match child.kind() {
            "function_declaration" => {
                if let Some(spec) = try_swift_testing_function(child, ctx.source) {
                    results.push(spec);
                }
            }
            "class_declaration" => {
                let kind = declaration_kind(child, ctx.source);
                if kind.as_deref() == Some("extension") {
                    continue;
                }
                if let Some(raw_name) = type_declaration_name(child, ctx.source)
                    && let Some(group) = parse_type_declaration(child, kind.as_deref(), &raw_name, &raw_name, &mut exts, ctx)
                {
                    results.push(group);
                }
            }
            _ => {}
        }
    }

    let mut cursor = scope.walk();
    let mut emitted_orphan_extensions: HashSet<String> = HashSet::new();
    for child in scope.children(&mut cursor) {
        if child.kind() == "class_declaration"
            && declaration_kind(child, ctx.source).as_deref() == Some("extension")
            && let Some(target) = type_declaration_name(child, ctx.source)
            && !exts.claimed.contains(&target)
            && emitted_orphan_extensions.insert(target.clone())
            && let Some(group) = parse_standalone_extensions(&target, &mut exts, ctx)
        {
            results.push(group);
        }
    }

    results
}

fn parse_type_declaration(
    node: Node,
    decl_kind: Option<&str>,
    raw_name: &str,
    qualified_name: &str,
    exts: &mut ScopeExtensions<'_>,
    ctx: &SwiftContext<'_>,
) -> Option<SpecNode> {
    let suite_attr = find_swift_attribute(node, ctx.source, "Suite");
    let supers = supertypes(node, ctx.source);
    let is_xctest = decl_kind == Some("class") && is_xctest_class(raw_name, &supers, ctx);

    let mut own_children = Vec::new();
    if let Some(body) = node.child_by_field_name("body") {
        collect_body_members(body, is_xctest, qualified_name, exts, ctx, &mut own_children);
    }

    let ext_nodes: Vec<Node> = exts.by_type.get(qualified_name).cloned().unwrap_or_default();
    for ext in ext_nodes {
        if let Some(body) = ext.child_by_field_name("body") {
            collect_body_members(body, is_xctest, qualified_name, exts, ctx, &mut own_children);
        }
    }

    let mut children = if is_xctest {
        let own_names: HashSet<&str> = own_children
            .iter()
            .filter(|n| n.kind == crate::parse::SpecKind::Spec)
            .map(|n| n.name.as_str())
            .collect();
        let mut seen_inherited: HashSet<String> = HashSet::new();
        inherited_xctest_specs(raw_name, &supers, ctx)
            .into_iter()
            .filter(|n| !own_names.contains(n.name.as_str()) && seen_inherited.insert(n.name.clone()))
            .collect()
    } else {
        Vec::new()
    };
    children.extend(own_children);

    if children.is_empty() && suite_attr.is_none() {
        return None;
    }

    exts.claimed.insert(qualified_name.to_string());
    let display_name = suite_attr
        .and_then(|attr| extract_attr_display_name(attr, ctx.source))
        .unwrap_or_else(|| raw_name.to_string());

    Some(SpecNode::group(display_name, node.start_position().row + 1, children))
}

fn parse_standalone_extensions(target: &str, exts: &mut ScopeExtensions<'_>, ctx: &SwiftContext<'_>) -> Option<SpecNode> {
    let extensions: Vec<Node> = exts.by_type.get(target).cloned().unwrap_or_default();
    let is_xctest = is_known_xctest_type(target, ctx);
    let mut children = Vec::new();
    for ext in &extensions {
        if let Some(body) = ext.child_by_field_name("body") {
            collect_body_members(body, is_xctest, target, exts, ctx, &mut children);
        }
    }
    if children.is_empty() {
        return None;
    }
    let line = extensions.first().map_or(1, |n| n.start_position().row + 1);
    Some(SpecNode::group(target, line, children))
}

fn collect_body_members(
    body: Node,
    is_xctest: bool,
    enclosing_qualified: &str,
    exts: &mut ScopeExtensions<'_>,
    ctx: &SwiftContext<'_>,
    out: &mut Vec<SpecNode>,
) {
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        match child.kind() {
            "function_declaration" => {
                if let Some(spec) = try_swift_testing_function(child, ctx.source) {
                    out.push(spec);
                } else if is_xctest && let Some(spec) = try_xctest_method(child, ctx.source) {
                    out.push(spec);
                }
            }
            "class_declaration" => {
                let kind = declaration_kind(child, ctx.source);
                if kind.as_deref() != Some("extension")
                    && let Some(name) = type_declaration_name(child, ctx.source)
                {
                    let nested_qualified = format!("{enclosing_qualified}.{name}");
                    if let Some(nested) = parse_type_declaration(child, kind.as_deref(), &name, &nested_qualified, exts, ctx) {
                        out.push(nested);
                    }
                }
            }
            _ => {}
        }
    }
}

fn is_xctest_class(name: &str, supers: &[String], ctx: &SwiftContext<'_>) -> bool {
    let mut visited = HashSet::new();
    visited.insert(name.to_string());
    let mut stack: Vec<String> = supers.to_vec();

    while let Some(sup) = stack.pop() {
        let tail = sup.rsplit('.').next().unwrap_or(&sup);
        if tail == "XCTestCase" {
            return true;
        }
        if !visited.insert(sup.clone()) {
            continue;
        }
        let in_file_set = type_exists_in_file_set(&sup, tail, ctx);
        if in_file_set && (tail.ends_with("TestCase") || tail.ends_with("Tests")) {
            return true;
        }
        if let Some(next) = ctx.local_classes.get(&sup).or_else(|| ctx.local_classes.get(tail)) {
            stack.extend(next.iter().cloned());
        }
        if let Some(registry) = ctx.shared
            && let Some(next) = registry.type_refs(&sup).or_else(|| registry.type_refs(tail))
        {
            stack.extend(next.iter().cloned());
        }
    }

    false
}

fn is_known_xctest_type(name: &str, ctx: &SwiftContext<'_>) -> bool {
    let tail = name.rsplit('.').next().unwrap_or(name);
    if !type_exists_in_file_set(name, tail, ctx) {
        return false;
    }
    if tail.ends_with("TestCase") || tail.ends_with("Tests") {
        return true;
    }
    let supers: Vec<String> = ctx
        .shared
        .and_then(|r| r.type_refs(name).or_else(|| r.type_refs(tail)))
        .map(|s| s.to_vec())
        .unwrap_or_default();
    is_xctest_class(name, &supers, ctx)
}

fn type_exists_in_file_set(full: &str, tail: &str, ctx: &SwiftContext<'_>) -> bool {
    ctx.local_classes.contains_key(full) || ctx.local_classes.contains_key(tail) || ctx.shared.is_some_and(|r| r.has_type(full) || r.has_type(tail))
}

fn inherited_xctest_specs(name: &str, supers: &[String], ctx: &SwiftContext<'_>) -> Vec<SpecNode> {
    let mut visited = HashSet::new();
    visited.insert(name.to_string());
    let mut specs = Vec::new();
    for sup in supers {
        collect_inherited_from_super(sup, &mut visited, ctx, &mut specs);
    }
    specs
}

fn collect_inherited_from_super(sup: &str, visited: &mut HashSet<String>, ctx: &SwiftContext<'_>, out: &mut Vec<SpecNode>) {
    let tail = sup.rsplit('.').next().unwrap_or(sup);
    if tail == "XCTestCase" || !visited.insert(tail.to_string()) {
        return;
    }
    if let Some(registry) = ctx.shared {
        let resolved = registry.resolve_type(sup);
        if !resolved.is_empty() {
            out.extend(resolved);
            return;
        }
        if tail != sup {
            let resolved = registry.resolve_type(tail);
            if !resolved.is_empty() {
                out.extend(resolved);
                return;
            }
        }
    }
    if let Some(next_supers) = ctx.local_classes.get(sup).or_else(|| ctx.local_classes.get(tail)) {
        for next in next_supers {
            collect_inherited_from_super(next, visited, ctx, out);
        }
    }
    if let Some(local) = ctx.local_xctest_methods.get(sup).or_else(|| ctx.local_xctest_methods.get(tail)) {
        out.extend(local.iter().cloned());
    }
}

fn declaration_kind(node: Node, source: &str) -> Option<String> {
    node.child_by_field_name("declaration_kind").and_then(|n| node_text(n, source))
}

fn type_declaration_name(node: Node, source: &str) -> Option<String> {
    let name_node = node.child_by_field_name("name")?;
    let raw = node_text(name_node, source)?;
    let trimmed = normalize_type_name(raw.trim());
    (!trimmed.is_empty()).then_some(trimmed)
}

fn supertypes(node: Node, source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "inheritance_specifier"
            && let Some(inherits) = child.child_by_field_name("inherits_from")
            && let Some(text) = node_text(inherits, source)
        {
            let cleaned = normalize_type_name(text.trim());
            if !cleaned.is_empty() {
                out.push(cleaned);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::parse::engine::{parse_file, parse_file_with_shared};
    use crate::parse::registry::{FrameworkDef, all_frameworks, frameworks_for_file};
    use crate::parse::shared::{SharedExampleRegistry, scan_for_definitions};
    use crate::parse::{SpecKind, SpecNode};
    use proptest::prelude::*;
    use std::path::Path;

    fn swift_fw() -> &'static FrameworkDef {
        all_frameworks().iter().find(|f| f.name == "swift").expect("swift framework")
    }

    fn parse_swift(source: &str) -> Vec<SpecNode> {
        parse_file(source, "Tests/AppTests/SampleTests.swift", swift_fw())
            .map(|t| t.root)
            .unwrap_or_default()
    }

    fn names(nodes: &[SpecNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn swift_file_matching_accepts_test_paths_and_skips_sources() {
        assert!(
            frameworks_for_file(Path::new("Tests/AppTests/AuthTests.swift"))
                .iter()
                .any(|f| f.name == "swift")
        );
        assert!(frameworks_for_file(Path::new("AppTests/LoginTests.swift")).iter().any(|f| f.name == "swift"));
        assert!(frameworks_for_file(Path::new("AuthTests.swift")).iter().any(|f| f.name == "swift"));
        assert!(frameworks_for_file(Path::new("BaseTestCase.swift")).iter().any(|f| f.name == "swift"));
        assert!(frameworks_for_file(Path::new("Sources/App/Auth.swift")).is_empty());
    }

    #[test]
    fn xctest_class_with_sync_async_and_throws_methods() {
        let source = r#"
import XCTest

final class AccountTests: XCTestCase {
    func testCreatesAccount() {}
    func testFetchesAsync() async {}
    func testRejectsBadInput() throws {}
    func testSyncsRemotely() async throws {}
    func test_snake_case_name() {}
    func testTakesParameter(_ value: Int) {}
    func testDefaultParameter(count: Int = 1) {}
    func testReturnsValue() -> Int { 1 }
    private func testPrivateHelper() {}
    static func testStaticHelper() {}
    func regularHelper() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].name, "AccountTests");
        assert_eq!(root[0].kind, SpecKind::Group);
        assert_eq!(
            names(&root[0].children),
            vec!["CreatesAccount", "FetchesAsync", "RejectsBadInput", "SyncsRemotely", "snake case name"]
        );
    }

    #[test]
    fn xctest_module_qualified_and_protocol_conformance() {
        let source = r#"
class QualifiedTests: Sendable, XCTest.XCTestCase {
    func testQualified() {}
}
class PlainHelper {
    func testNotATest() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].name, "QualifiedTests");
        assert_eq!(names(&root[0].children), vec!["Qualified"]);
    }

    #[test]
    fn xctest_inherits_same_file_and_cross_file_test_base_classes() {
        let base_source = r#"
class SharedTestCase {
    func setUpHelper() {}
}
class BaseTests: XCTestCase {
    func testBaseCheck() {}
}
"#;
        let child_source = r#"
class ProfileTests: SharedTestCase {
    func testUpdatesProfile() {}
}
class DerivedTests: BaseTests {
    func testDerivedCheck() {}
}
class Unrelated: UnknownBase {
    func testIgnored() {}
}
"#;
        let mut registry = SharedExampleRegistry::default();
        scan_for_definitions(base_source, swift_fw(), &mut registry);
        scan_for_definitions(child_source, swift_fw(), &mut registry);

        let tree = parse_file_with_shared(child_source, "Tests/AppTests/ProfileTests.swift", swift_fw(), Some(&registry)).expect("parsed");
        assert_eq!(names(&tree.root), vec!["ProfileTests", "DerivedTests"]);
        assert_eq!(names(&tree.root[0].children), vec!["UpdatesProfile"]);
        assert_eq!(names(&tree.root[1].children), vec!["BaseCheck", "DerivedCheck"]);
    }

    #[test]
    fn xctest_extension_joins_class_group() {
        let source = r#"
class OrderTests: XCTestCase {
    func testPlacesOrder() {}
}

extension OrderTests {
    func testCancelsOrder() async throws {}
    func testWithArg(_ id: Int) {}
}

extension String {
    func testNotATestClass() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].name, "OrderTests");
        assert_eq!(names(&root[0].children), vec!["PlacesOrder", "CancelsOrder"]);
    }

    #[test]
    fn swift_testing_suite_display_name_and_bare_types() {
        let source = r#"
import Testing

@Suite("User Authentication", .tags(.auth))
struct AuthTests {
    @Test("logs in with valid credentials")
    func login() async throws {}

    @Test func logsOut() {}
}

struct BareTests {
    @Test func checksHealth() {}
}

struct PlainModel {
    func helper() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["User Authentication", "BareTests"]);
        assert_eq!(names(&root[0].children), vec!["logs in with valid credentials", "logsOut"]);
        assert_eq!(names(&root[1].children), vec!["checksHealth"]);
    }

    #[test]
    fn swift_testing_traits_do_not_change_name() {
        let source = r#"
@Suite(.disabled("maintenance"), .tags(.slow))
struct BillingTests {
    @Test(.disabled("known bug"), .tags(.billing))
    func chargesCard() {}

    @Test("issues refund", .disabled, .tags(.billing))
    func refund() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["BillingTests"]);
        assert_eq!(names(&root[0].children), vec!["chargesCard", "issues refund"]);
    }

    #[test]
    fn swift_testing_parameterized_arguments() {
        let source = r#"
struct ParserTests {
    @Test("parses numbers", arguments: [1, 2, 3])
    func parsesNumbers(n: Int) {}

    @Test(arguments: ["a", "b"], [10, 20, 30])
    func pairs(label: String, count: Int) {}

    @Test(arguments: zip([1, 2], ["x", "y"]))
    func zipped(n: Int, s: String) {}

    @Test(arguments: 1...4)
    func closedRange(n: Int) {}

    @Test(arguments: cases)
    func dynamicCases(n: Int) {}
}
"#;
        let root = parse_swift(source);
        let specs = &root[0].children;
        assert_eq!(names(specs), vec!["parses numbers", "pairs", "zipped", "closedRange", "dynamicCases"]);
        assert_eq!(specs[0].parameterized.as_ref().map(|p| p.case_count), Some(3));
        assert_eq!(specs[1].parameterized.as_ref().map(|p| p.case_count), Some(6));
        assert_eq!(specs[2].parameterized.as_ref().map(|p| p.case_count), Some(2));
        assert_eq!(specs[3].parameterized.as_ref().map(|p| p.case_count), Some(4));
        assert!(specs[4].parameterized.is_none());
    }

    #[test]
    fn swift_testing_free_functions_nested_suites_and_backquoted_names() {
        let source = r#"
@Test("free top-level test")
func checkTop() {}

@Test func `handles spaces and punctuation!`() {}

@Suite("Outer")
struct OuterSuite {
    @Suite("Inner")
    struct InnerSuite {
        @Test func nestedCheck() {}
    }

    enum BareInner {
        @Testing.Test("inside enum")
        static func checkEnum() {}
    }
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["free top-level test", "handles spaces and punctuation!", "Outer"]);
        assert_eq!(root[0].kind, SpecKind::Spec);
        assert_eq!(root[1].kind, SpecKind::Spec);
        assert_eq!(root[2].kind, SpecKind::Group);
        assert_eq!(names(&root[2].children), vec!["Inner", "BareInner"]);
        assert_eq!(names(&root[2].children[0].children), vec!["nestedCheck"]);
        assert_eq!(names(&root[2].children[1].children), vec!["inside enum"]);
    }

    #[test]
    fn swift_xctest_and_swift_testing_coexist_without_duplicates() {
        let source = r#"
import XCTest
import Testing

class LegacyTests: XCTestCase {
    func testOldFlow() {}
}

@Suite("Modern")
struct ModernTests {
    @Test("new flow")
    func newFlow() {}
}

class HybridTests: XCTestCase {
    func testLegacyCase() {}

    @Test func testAnnotatedCase() {}

    @Test("renamed annotated")
    func testWithDisplay() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["LegacyTests", "Modern", "HybridTests"]);
        assert_eq!(names(&root[0].children), vec!["OldFlow"]);
        assert_eq!(names(&root[1].children), vec!["new flow"]);
        assert_eq!(names(&root[2].children), vec!["LegacyCase", "testAnnotatedCase", "renamed annotated"]);
    }

    #[test]
    fn swift_conditional_compilation_blocks_and_extra_forms() {
        let source = r#"
#if canImport(Testing)
@Suite("Conditional")
struct ConditionalTests {
    @Test("escaped \"quote\"")
    func escaped() {}

    @Test(arguments: 1..<4)
    func halfOpen(n: Int) {}
}

extension ConditionalTests {
    @Test func fromExtension() {}
}
#endif

class LocalBaseTestCase {}

class SubFromLocal: LocalBaseTestCase {
    @MainActor func testOnMain() async throws -> Void {}
    func testUnitReturn() -> () {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["Conditional", "SubFromLocal"]);
        assert_eq!(names(&root[0].children), vec!["escaped \"quote\"", "halfOpen", "fromExtension"]);
        assert_eq!(root[0].children[1].parameterized.as_ref().map(|p| p.case_count), Some(3));
        assert_eq!(names(&root[1].children), vec!["OnMain", "UnitReturn"]);
    }

    #[test]
    fn xctest_cross_file_extension_is_outlined_when_class_is_in_file_set() {
        let class_source = "class PaymentTests: XCTestCase {\n    func testCharges() {}\n}\n";
        let ext_source = "extension PaymentTests {\n    func testRefunds() {}\n}\n";
        let mut registry = SharedExampleRegistry::default();
        scan_for_definitions(class_source, swift_fw(), &mut registry);
        let tree = parse_file_with_shared(ext_source, "Tests/AppTests/PaymentTests+Refund.swift", swift_fw(), Some(&registry)).expect("parsed");
        assert_eq!(names(&tree.root), vec!["PaymentTests"]);
        assert_eq!(names(&tree.root[0].children), vec!["Refunds"]);
    }

    #[test]
    fn xctest_subclass_inherits_base_extension_methods_in_same_file() {
        let source = r#"
class BaseTests: XCTestCase {}
extension BaseTests {
    func testFromBaseExtension() {}
}
class ChildTests: BaseTests {
    func testOwn() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["BaseTests", "ChildTests"]);
        assert_eq!(names(&root[0].children), vec!["FromBaseExtension"]);
        assert_eq!(names(&root[1].children), vec!["FromBaseExtension", "Own"]);
    }

    #[test]
    fn swift_testing_raw_multiline_and_commented_display_names() {
        let source = r###"
@Suite(#"Raw Suite "Name""#)
struct RawSuiteTests {
    @Test(#"handles "raw" quotes and \n literally"#)
    func rawDisplay() {}

    @Test(##"double "# hash"##)
    func doubleHashDisplay() {}

    @Test("""
        multiline display
        second line
        """)
    func multiDisplay() {}

    @Test(#"""
        raw multiline "display"
        """#)
    func rawMultiDisplay() {}

    @Test(/* leading */ "after comment", arguments: /* arg */ [1, /* mid */ 2])
    func withComments(n: Int) {}
}
"###;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec![r#"Raw Suite "Name""#]);
        let specs = &root[0].children;
        assert_eq!(
            names(specs),
            vec![
                r#"handles "raw" quotes and \n literally"#,
                r##"double "# hash"##,
                "multiline display second line",
                r#"raw multiline "display""#,
                "after comment",
            ]
        );
        assert_eq!(specs[4].parameterized.as_ref().map(|p| p.case_count), Some(2));
    }

    #[test]
    fn swift_testing_dictionary_literal_arguments_count() {
        let source = r#"
struct DictArgsTests {
    @Test("dict literal", arguments: ["a": 1, "b": 2, "c": 3])
    func dictTest(k: String, v: Int) {}

    @Test("empty dict", arguments: [:])
    func emptyDict(k: String, v: Int) {}
}
"#;
        let root = parse_swift(source);
        let specs = &root[0].children;
        assert_eq!(names(specs), vec!["dict literal", "empty dict"]);
        assert_eq!(specs[0].parameterized.as_ref().map(|p| p.case_count), Some(3));
        assert!(specs[1].parameterized.is_none());
    }

    #[test]
    fn xctest_generic_base_class_and_override_deduplication() {
        let source = r#"
class GenericBaseTests<T>: XCTestCase {
    func testFromGenericBase() {}
    func testInheritedOnly() {}
}

final class ConcreteTests: GenericBaseTests<String> {
    func testOwn() {}
    override func testFromGenericBase() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["GenericBaseTests", "ConcreteTests"]);
        assert_eq!(names(&root[0].children), vec!["FromGenericBase", "InheritedOnly"]);
        assert_eq!(names(&root[1].children), vec!["InheritedOnly", "Own", "FromGenericBase"]);
    }

    #[test]
    fn swift_qualified_nested_type_extension_joins_nested_group() {
        let source = r#"
@Suite("Outer Suite")
struct Outer {
    struct Inner {
        @Test func innerDirect() {}
    }
}

extension Outer.Inner {
    @Test func innerFromExtension() {}
}
"#;
        let root = parse_swift(source);
        assert_eq!(names(&root), vec!["Outer Suite"]);
        assert_eq!(names(&root[0].children), vec!["Inner"]);
        assert_eq!(names(&root[0].children[0].children), vec!["innerDirect", "innerFromExtension"]);
    }

    #[test]
    fn xctest_ignores_unregistered_test_named_superclass_and_extension() {
        let base_source = "class LedgerHarness: XCTestCase {\n    func testPostsEntry() {}\n}\n";
        let test_source = r#"class GhostSubclass: UnseenTestCase {
    func testShouldNotAppear() {}
}

extension PhantomTests {
    func testExtensionShouldNotAppear() {}
}

class RealSubclass: LedgerHarness {
    func testBalancesAccount() {}
}
"#;
        let mut registry = SharedExampleRegistry::default();
        scan_for_definitions(base_source, swift_fw(), &mut registry);
        scan_for_definitions(test_source, swift_fw(), &mut registry);

        let tree = parse_file_with_shared(test_source, "Tests/LedgerTests/GhostTests.swift", swift_fw(), Some(&registry)).expect("parsed");
        assert_eq!(names(&tree.root), vec!["RealSubclass"]);
        assert_eq!(tree.root[0].line, 9);
        assert_eq!(names(&tree.root[0].children), vec!["PostsEntry", "BalancesAccount"]);
    }

    #[test]
    fn xctest_cross_file_extension_on_non_tests_named_subclass_resolves_via_superclass() {
        let base_source = "class LedgerHarness: XCTestCase {\n    func testPostsEntry() {}\n}\n";
        let ext_source = "extension LedgerHarness {\n    func testReversesEntry() {}\n}\n";
        let mut registry = SharedExampleRegistry::default();
        scan_for_definitions(base_source, swift_fw(), &mut registry);

        let tree = parse_file_with_shared(ext_source, "Tests/LedgerTests/LedgerHarness+Reversal.swift", swift_fw(), Some(&registry)).expect("parsed");
        assert_eq!(names(&tree.root), vec!["LedgerHarness"]);
        assert_eq!(tree.root[0].line, 1);
        assert_eq!(names(&tree.root[0].children), vec!["ReversesEntry"]);
        assert_eq!(tree.root[0].children[0].line, 2);
    }

    proptest! {
        #[test]
        fn display_name_always_wins_over_function_name_regardless_of_traits(
            fn_name in "[a-z][a-zA-Z0-9]{2,12}",
            display in proptest::option::of("[a-zA-Z][a-zA-Z0-9 ]{2,20}"),
            disabled in proptest::bool::ANY,
            tagged in proptest::bool::ANY,
        ) {
            let mut attr_args = Vec::new();
            if let Some(ref d) = display {
                attr_args.push(format!("\"{d}\""));
            }
            if disabled {
                attr_args.push(".disabled(\"reason\")".to_string());
            }
            if tagged {
                attr_args.push(".tags(.fast)".to_string());
            }
            let attr = if attr_args.is_empty() {
                "@Test".to_string()
            } else {
                format!("@Test({})", attr_args.join(", "))
            };
            let source = format!("{attr}\nfunc {fn_name}() {{}}\n");
            let root = parse_swift(&source);
            prop_assert_eq!(root.len(), 1);
            let expected = display.unwrap_or(fn_name);
            prop_assert_eq!(&root[0].name, &expected);
        }

        #[test]
        fn xctest_methods_are_outlined_iff_they_start_with_test_and_take_no_parameters(
            prefix in prop_oneof![Just("test"), Just("check")],
            suffix in "[A-Z][a-z]{2,8}",
            has_param in proptest::bool::ANY,
        ) {
            let params = if has_param { "_ x: Int" } else { "" };
            let source = format!("class SampleTests: XCTestCase {{\n    func {prefix}{suffix}({params}) {{}}\n}}\n");
            let root = parse_swift(&source);
            let expected_count = usize::from(prefix == "test" && !has_param);
            let actual_count = root.first().map_or(0, |g| g.children.len());
            prop_assert_eq!(actual_count, expected_count);
        }

        #[test]
        fn an_xctest_method_with_test_attribute_is_never_listed_twice(
            suffix in "[A-Z][a-z]{2,8}",
        ) {
            let source = format!("class MixedTests: XCTestCase {{\n    @Test\n    func test{suffix}() {{}}\n}}\n");
            let root = parse_swift(&source);
            prop_assert_eq!(root.len(), 1);
            prop_assert_eq!(root[0].children.len(), 1);
        }
    }
}
