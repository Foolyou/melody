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

    private func enter(_ value: String, at index: Int = 0, file: StaticString = #filePath, line: UInt = #line) {
        let field = app.secureTextFields.element(boundBy: index)
        XCTAssertTrue(field.waitForExistence(timeout: 12), file: file, line: line)
        field.tap()
        field.typeText(value)
        XCTAssertTrue((field.value as? String)?.count == value.count, "Unexpected input length", file: file, line: line)
    }

    private func expectEmptyInvitation(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10), file: file, line: line)
        let field = app.secureTextFields.firstMatch
        XCTAssertTrue(field.exists, file: file, line: line)
        let value = field.value as? String ?? ""
        XCTAssertTrue(value.isEmpty || value == field.placeholderValue, file: file, line: line)
    }

    func testPairingSurvivesAnAppSwitchButNotARelaunch() {
        continueAfterFailure = false
        let passphrase = String(UInt64.random(in: 1_000_000_000_000_000...9_999_999_999_999_999))
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        enter(passphrase)
        enter(passphrase, at: 1)
        press("Create and continue")
        press("Join workspace")
        press("Scan QR code")
        expect("No valid invitation. Try again or enter it manually.")
        enter("invalid")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10))
        let invitation = app.secureTextFields.firstMatch
        XCTAssertTrue(invitation.waitForExistence(timeout: 8))
        XCTAssertTrue((invitation.value as? String)?.count == 7)
        press("Request access")
        expect("Invitation expired")
        press("Back")
        press("Join workspace")
        expectEmptyInvitation()
        enter("another")
        app.terminate()
        app.launch()
        XCTAssertTrue(button("Unlock").waitForExistence(timeout: 10))
        XCTAssertFalse(button("Request access").exists)
        enter(String(passphrase.dropLast()))
        press("Unlock")
        expect("Check password")
        enter(passphrase)
        press("Unlock")
        press("Join workspace")
        expectEmptyInvitation()
    }
}
