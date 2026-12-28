import XCTest
import Testing

/* outer /* nested comment */ func testCommentedOut() {} */

class GenericBase<T>: XCTestCase {
    func testShared() {}
}

final class AccountTests: GenericBase<String> {
    func testCreatesAccount() async throws {}
    func testTypedThrows() throws(MyError) {}
    override func testShared() {}
    func testRawStrings() {
        let a = #" } func testFake() {} "#
        let b = """
        }
        func testFakeMulti() {}
        """
        _ = (a, b)
    }
    func testWithParam(_ id: Int) {}
}

#if os(macOS)
extension AccountTests {
    func testDeletesAccount() {}
}
#endif

@Suite(#"Billing "Suite""#, .tags(.billing))
struct BillingTests {
    @Test(/* leading */ "charges card", .disabled("sandbox"))
    func charge() {}

    @Test(arguments: [1, 2, 3])
    func retries(attempt: Int) {}

    @Test("dict args", arguments: ["a": 1, "b": 2])
    func dictArgs(k: String, v: Int) {}

    @Test("""
        multiline display
        second line
        """)
    func multiDisplay() {}

    @Test func `handles zero balance!`() {}

    struct Nested {
        @Test func nestedDirect() {}
    }
}

extension BillingTests.Nested {
    @Test func nestedFromExt() {}
}

@Test("top level health")
func checkHealth() {}
