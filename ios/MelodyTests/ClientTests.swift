import XCTest
import Security
import UIKit
@testable import Melody

final class ClientTests: XCTestCase {
    @MainActor
    func testNoteColorsInLightAndDarkMode() throws {
        func check(_ swatch: String, _ style: UIUserInterfaceStyle, _ rgb: [CGFloat]) throws {
            let named = try XCTUnwrap(UIColor(named: swatch))
            let color = named.resolvedColor(with: UITraitCollection(userInterfaceStyle: style))
            var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
            XCTAssertTrue(color.getRed(&red, green: &green, blue: &blue, alpha: &alpha))
            for (actual, expected) in zip([red, green, blue], rgb) {
                XCTAssertEqual(actual * 255, expected, accuracy: 1, swatch)
            }
            XCTAssertEqual(alpha, 1, accuracy: 0.001)
        }
        let blue: [CGFloat] = [0, 157, 212]
        try check("AccentColor", .light, [0, 118, 169])
        try check("AccentColor", .dark, blue)
        for style in [UIUserInterfaceStyle.light, .dark] {
            try check("NoteBlue", style, blue)
            try check("NoteInk", style, [0, 36, 64])
        }
    }

    func testRoutingSurvivesLockAndStopsUsingAChangedRelay() throws {
        var saved = Profile(credential: Data(), remote: true)
        XCTAssertEqual(saved.mode, .relay)
        saved.remote = false
        XCTAssertEqual(saved.mode, .auto)
        saved.route = .auto
        saved.relaySuspended = true
        let restored = try JSONDecoder().decode(Profile.self, from: JSONEncoder().encode(saved))
        XCTAssertEqual(restored.mode, .auto)
        XCTAssertEqual(restored.requestMode, .direct)
    }

    func testKeychainStoresReceiptsWithoutCloudSyncAndRemovesThem() throws {
        let keychain = Keychain()
        let item = UUID().uuidString
        defer { try? keychain.remove(item) }
        let pending = Pending(id: UUID().uuidString, space: "test", fingerprint: "synthetic", date: Date())
        try keychain.save(item, [pending])
        let one: [Pending]? = try keychain.load(item)
        XCTAssertEqual(one?.first?.id, pending.id)
        var query = Keychain.key(item)
        XCTAssertEqual(query[kSecUseDataProtectionKeychain as String] as? Bool, true)
        query[kSecReturnAttributes as String] = true
        var ref: CFTypeRef?
        XCTAssertEqual(SecItemCopyMatching(query as CFDictionary, &ref), errSecSuccess)
        let attrs = try XCTUnwrap(ref as? Fields)
        XCTAssertEqual(attrs[kSecAttrAccessible as String] as? String, kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String)
        XCTAssertNotEqual(attrs[kSecAttrSynchronizable as String] as? Bool, true)
        try keychain.save(item, [Pending]())
        let none: [Pending]? = try keychain.load(item)
        XCTAssertEqual(none?.count, 0)
        try keychain.remove(item)
        let cleared: [Pending]? = try keychain.load(item)
        XCTAssertNil(cleared)
    }

    @MainActor
    func testOnlyConfirmedAbsenceAllowsDismissingAnOldReceipt() {
        let item = Pending(id: "item", space: "test", fingerprint: "synthetic", date: Date())
        let recent = item.date.addingTimeInterval(120)
        let later = recent.addingTimeInterval(1)
        let missing = Reply(["code": 200, "value": ["recorded": false]]).receipt
        XCTAssertFalse(item.canDismiss(after: missing, at: recent))
        XCTAssertTrue(item.canDismiss(after: missing, at: later))
        XCTAssertFalse(item.canDismiss(after: Reply(["code": 200, "value": ["recorded": true]]).receipt, at: later))
        for fields: Fields in [["code": 200], ["code": 503, "value": ["recorded": false]],
                               ["code": 200, "value": ["recorded": 0]]] {
            let state = Reply(fields).receipt
            XCTAssertEqual(state, .uncertain)
            XCTAssertFalse(item.canDismiss(after: state, at: later))
        }
    }

    @MainActor
    func testApprovalDigestAndTagNormalization() throws {
        XCTAssertEqual(try Client.fingerprint(["type":"answer","accept":true]),
                       try Client.fingerprint(["accept":true,"type":"answer"]))
        XCTAssertNotEqual(try Client.fingerprint(["type":"answer","accept":true]),
                          try Client.fingerprint(["type":"answer","accept":false]))
        XCTAssertEqual(" 红茶, 绿茶，红茶 \n 茶园".items, ["红茶","绿茶","茶园"])
        XCTAssertTrue(Phase.unknown.active)
        XCTAssertFalse(Phase.blocked.active)
    }

    @MainActor
    func testBridgeRejectsNonTLSBeforeEnrollment() async {
        let reply = await Client.exchange(["server":"http://localhost"])
        XCTAssertEqual(reply.code, 400)
        XCTAssertNil(reply.device)
    }
}
