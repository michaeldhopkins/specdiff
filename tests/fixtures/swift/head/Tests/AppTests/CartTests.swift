import XCTest
import Testing

final class CartTests: BaseTestCase {
    func testAddsItem() {}
    func test_applies_standard_shipping_rate() {}
}

extension CartTests {
    func testSyncsCartRemotely() async throws {}
}

@Suite("Checkout")
struct CheckoutTests {
    @Test("validates card number")
    func validatesCard() {}

    @Test("applies promotional discount code")
    func appliesDiscount() {}

    @Test("rounds currency totals", arguments: [10, 20, 30, 40])
    func roundsCurrency(cents: Int) {}

    @Test("authorizes payment token", .tags(.billing))
    func authorizesToken() {}

    @Test func `handles empty cart cleanly!`() {}

    @Suite("Shipping")
    struct ShippingTests {
        @Test("calculates weight tier")
        func weightTier() {}

        @Test("estimates domestic delivery")
        func domesticDelivery() {}
    }
}

@Test("formats receipt summary")
func formatReceipt() {}
