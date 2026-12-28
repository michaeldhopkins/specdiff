import XCTest
import Testing

final class CartTests: BaseTestCase {
    func testAddsItem() {}
    func testRemovesLegacyCoupon() {}
    func test_applies_shipping_rate() {}
}

@Suite("Checkout")
struct CheckoutTests {
    @Test("validates card number")
    func validatesCard() {}

    @Test("rejects expired card", .disabled("pending gateway update"))
    func rejectsExpired() {}

    @Test("applies discount code")
    func appliesDiscount() {}

    @Test("rounds currency totals", arguments: [10, 20, 30])
    func roundsCurrency(cents: Int) {}

    @Test("estimates domestic delivery")
    func domesticDelivery() {}

    @Suite("Shipping")
    struct ShippingTests {
        @Test("calculates weight tier")
        func weightTier() {}
    }
}

@Test("formats receipt summary")
func formatReceipt() {}
