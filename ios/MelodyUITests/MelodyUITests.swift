import XCTest

@MainActor
final class MelodyUITests: XCTestCase {
    private let app = XCUIApplication()

    private func button(_ label: String) -> XCUIElement {
        app.buttons[label].firstMatch
    }

    private func message(_ label: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    private func state() -> String {
        guard app.state == .runningForeground else { return "inactive" }
        let known = [
            "Passwords differ": "different",
            "Use 10 or more characters": "short",
            "Device key unavailable": "key",
            "Device storage unavailable": "storage",
            "Check connection": "other",
            "Check password": "vault",
            "Working…": "busy",
            "Join workspace": "setup",
            "Request access": "pair",
            "Create and continue": "create",
            "Unlock": "unlock",
        ]
        let labels = app.descendants(matching: .any).matching(
            NSPredicate(format: "label IN %@", Array(known.keys))
        ).allElementsBoundByIndex
        let result = labels.compactMap { known[$0.label] }.sorted().joined(separator: ",")
        return result.isEmpty ? "unknown" : result
    }

    private func press(_ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let target = button(label)
        guard target.waitForExistence(timeout: 25) else {
            XCTFail("Missing button in state \(state())", file: file, line: line)
            return
        }
        if !target.isHittable { app.swipeUp() }
        guard target.isHittable else {
            XCTFail("Unreachable button in state \(state())", file: file, line: line)
            return
        }
        target.tap()
    }

    private func expect(_ label: String, file: StaticString = #filePath, line: UInt = #line) {
        guard message(label).waitForExistence(timeout: 15) else {
            XCTFail("Missing notice in state \(state())", file: file, line: line)
            return
        }
    }

    private func secure(_ label: String) -> XCUIElement {
        app.secureTextFields[label].firstMatch
    }

    private func checkLength(_ count: Int, of field: XCUIElement, file: StaticString = #filePath, line: UInt = #line) -> Bool {
        let condition = NSPredicate(format: "value != nil AND value != placeholderValue AND value.length == %d", count)
        let updated = XCTNSPredicateExpectation(predicate: condition, object: field)
        if XCTWaiter.wait(for: [updated], timeout: 8) == .completed { return true }
        let actual = field.value as? String
        let state: String
        if actual == nil {
            state = "unavailable"
        } else if actual == field.placeholderValue || actual?.isEmpty == true {
            state = "empty"
        } else {
            state = (actual?.count ?? 0) < count ? "short" : "long"
        }
        XCTFail("Secure field length mismatch (\(state))", file: file, line: line)
        return false
    }

    private func enter(_ value: String, in label: String, file: StaticString = #filePath, line: UInt = #line) {
        let field = secure(label)
        guard field.waitForExistence(timeout: 12) else {
            XCTFail("Missing secure field in state \(state())", file: file, line: line)
            return
        }
        if !field.isHittable { app.swipeUp() }
        XCTAssertTrue(field.isHittable, file: file, line: line)
        field.tap()
        let prefix = value.prefix(8)
        field.typeText(String(prefix))
        guard checkLength(prefix.count, of: field, file: file, line: line) else { return }
        if prefix.count < value.count {
            field.typeText(String(value.dropFirst(prefix.count)))
            _ = checkLength(value.count, of: field, file: file, line: line)
        }
    }

    private func expectEmptyInvitation(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10), file: file, line: line)
        let field = secure("Single-use invitation")
        XCTAssertTrue(field.exists, file: file, line: line)
        let value = field.value as? String ?? ""
        XCTAssertTrue(value.isEmpty || value == field.placeholderValue, file: file, line: line)
    }

    func testPairingSurvivesAnAppSwitchButNotARelaunch() {
        continueAfterFailure = false
        let passphrase = String(UInt64.random(in: 1_000_000_000_000_000...9_999_999_999_999_999))
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        enter(passphrase, in: "Master password")
        enter(passphrase, in: "Repeat password")
        press("Create and continue")
        press("Join workspace")
        press("Scan QR code")
        expect("No valid invitation. Try again or enter it manually.")
        enter("invalid", in: "Single-use invitation")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10))
        let invitation = secure("Single-use invitation")
        XCTAssertTrue(invitation.waitForExistence(timeout: 8))
        _ = checkLength(7, of: invitation)
        press("Request access")
        expect("Invitation expired")
        press("Back")
        press("Join workspace")
        expectEmptyInvitation()
        enter("another", in: "Single-use invitation")
        app.terminate()
        app.launch()
        XCTAssertTrue(button("Unlock").waitForExistence(timeout: 10))
        XCTAssertFalse(button("Request access").exists)
        enter(String(passphrase.dropLast()), in: "Master password")
        press("Unlock")
        expect("Check password")
        enter(passphrase, in: "Master password")
        press("Unlock")
        press("Join workspace")
        expectEmptyInvitation()
    }
}
