import XCTest

@MainActor
final class MelodyUITests: XCTestCase {
    private let app = XCUIApplication()

    private func button(_ label: String) -> XCUIElement {
        app.buttons[label].firstMatch
    }

    private func press(_ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let target = button(label)
        XCTAssertTrue(target.waitForExistence(timeout: 20), file: file, line: line)
        if !target.isHittable { app.swipeUp() }
        XCTAssertTrue(target.isHittable, file: file, line: line)
        target.tap()
    }

    private func enter(_ value: String, at index: Int = 0, file: StaticString = #filePath, line: UInt = #line) {
        let field = app.secureTextFields.element(boundBy: index)
        XCTAssertTrue(field.waitForExistence(timeout: 12), file: file, line: line)
        field.tap()
        field.typeText(value)
    }

    func testPairingSurvivesAnAppSwitchButNotARelaunch() {
        continueAfterFailure = false
        let passphrase = String(UUID().uuidString.prefix(14)).lowercased()
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        enter(passphrase)
        enter(passphrase, at: 1)
        press("Create and continue")
        press("Join workspace")
        press("Scan QR code")
        XCTAssertTrue(app.staticTexts["No valid invitation. Try again or enter it manually."].waitForExistence(timeout: 10))
        enter("invalid")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10))
        let invitation = app.secureTextFields.firstMatch
        XCTAssertTrue(invitation.waitForExistence(timeout: 8))
        XCTAssertEqual((invitation.value as? String)?.count, 7)
        press("Request access")
        XCTAssertTrue(app.staticTexts["Invitation expired"].waitForExistence(timeout: 8))
        app.terminate()
        app.launch()
        XCTAssertTrue(button("Unlock").waitForExistence(timeout: 10))
        XCTAssertFalse(button("Request access").exists)
        enter(String(UUID().uuidString.prefix(12)))
        press("Unlock")
        XCTAssertTrue(app.staticTexts["Check password"].waitForExistence(timeout: 15))
        enter(passphrase)
        press("Unlock")
        press("Join workspace")
        XCTAssertTrue(button("Request access").waitForExistence(timeout: 10))
        let field = app.secureTextFields.firstMatch
        XCTAssertTrue(field.exists)
        let value = field.value as? String ?? ""
        XCTAssertTrue(value.isEmpty || value == field.placeholderValue)
    }
}
