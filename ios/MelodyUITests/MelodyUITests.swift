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
            "Review invitation": "pair",
            "Create and continue": "create",
            "Unlock": "unlock",
        ]
        let labels = app.descendants(matching: .any).matching(
            NSPredicate(format: "label IN %@", Array(known.keys))
        ).allElementsBoundByIndex
        let result = labels.compactMap { known[$0.label] }.sorted().joined(separator: ",")
        return result.isEmpty ? "unknown" : result
    }

    private func press(_ label: String, atTop: Bool = false, file: StaticString = #filePath, line: UInt = #line) {
        let target = button(label)
        guard target.waitForExistence(timeout: 25) else {
            XCTFail("Missing button in state \(state())", file: file, line: line)
            return
        }
        if !target.isHittable {
            if atTop {
                app.swipeDown()
            } else {
                app.swipeUp()
            }
            let deadline = ContinuousClock.now.advanced(by: .seconds(4))
            while !target.isHittable && ContinuousClock.now < deadline {
                RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.2))
            }
            guard target.isHittable else {
                XCTFail("Unreachable button in state \(state())", file: file, line: line)
                return
            }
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
        let deadline = ContinuousClock.now.advanced(by: .seconds(15))
        var observed = "unavailable"
        repeat {
            if let snapshot = try? field.snapshot(), let text = snapshot.value as? String {
                let length = text == snapshot.placeholderValue ? 0 : text.count
                if length == count { return true }
                observed = length == 0 ? "empty" : (length < count ? "short" : "long")
            } else {
                observed = "unavailable"
            }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.2))
        } while ContinuousClock.now < deadline
        XCTFail("Secure field length mismatch at \(count) (\(observed))", file: file, line: line)
        return false
    }

    private func enter(_ value: String, in label: String, file: StaticString = #filePath, line: UInt = #line) {
        let field = secure(label)
        guard field.waitForExistence(timeout: 12) else {
            XCTFail("Missing secure field in state \(state())", file: file, line: line)
            return
        }
        if !field.isHittable {
            app.swipeUp()
            XCTAssertTrue(field.isHittable, file: file, line: line)
        }
        field.tap()
        for offset in stride(from: 0, to: value.count, by: 4) {
            let chunk = value.dropFirst(offset).prefix(4)
            field.typeText(String(chunk))
            guard checkLength(offset + chunk.count, of: field, file: file, line: line) else { return }
        }
    }

    private func expectEmptyInvitation(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(button("Review invitation").waitForExistence(timeout: 10), file: file, line: line)
        let field = secure("Single-use invitation")
        XCTAssertTrue(field.exists, file: file, line: line)
        let value = field.value as? String ?? ""
        XCTAssertTrue(value.isEmpty || value == field.placeholderValue, file: file, line: line)
    }

    private func createWorkspace(arguments: [String] = []) -> String {
        continueAfterFailure = false
        let passphrase = String(UInt64.random(in: 1_000_000_000_000_000...9_999_999_999_999_999))
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"] + arguments
        app.launch()
        enter(passphrase, in: "Master password")
        enter(passphrase, in: "Repeat password")
        press("Create and continue")
        press("Join workspace")
        return passphrase
    }

    func testInvitationSurvivesSwitchAndClearsOnExit() {
        _ = createWorkspace(arguments: ["-MelodyPairingTestWorkspace"])
        press("Scan QR code")
        expect("No valid invitation. Try again or enter it manually.")
        enter("invalid", in: "Single-use invitation")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(button("Review invitation").waitForExistence(timeout: 10))
        let invitation = secure("Single-use invitation")
        XCTAssertTrue(invitation.waitForExistence(timeout: 8))
        _ = checkLength(7, of: invitation)
        press("Review invitation")
        expect("Invalid invitation")
        press("Back", atTop: true)
        press("Join workspace")
        expectEmptyInvitation()
    }

    func testServerConstraintKeepsInvitationSeparate() {
        _ = createWorkspace(arguments: ["-MelodyServerTestWorkspace"])
        enter("invalid", in: "Single-use invitation")
        let invitation = secure("Single-use invitation")
        press("Specify server address")
        let address = message("Server address and port")
        XCTAssertTrue(address.waitForExistence(timeout: 10))
        XCTAssertFalse(secure("Single-use invitation").exists)
        XCTAssertFalse(button("Review invitation").exists)
        address.tap()
        address.typeText("demo.invalid:443")
        press("Apply address")
        XCTAssertTrue(button("Edit address").waitForExistence(timeout: 10))
        XCTAssertFalse(address.exists)
        _ = checkLength(7, of: secure("Single-use invitation"))
        press("Edit address")
        XCTAssertTrue(address.waitForExistence(timeout: 10))
        press("Cancel")
        XCTAssertTrue(button("Use invitation address").waitForExistence(timeout: 10))
        press("Review invitation")
        expect("The invitation does not match this server. No connection was made.")
        XCTAssertFalse(button("Request access").exists)
        _ = checkLength(7, of: invitation)
        press("Use invitation address")
        XCTAssertFalse(app.alerts.firstMatch.exists)
        XCTAssertTrue(button("Specify server address").waitForExistence(timeout: 10))
        _ = checkLength(7, of: invitation)
        press("Review invitation")
        expect("Invalid invitation")
        press("Back", atTop: true)
        press("Join workspace")
        expectEmptyInvitation()
    }

    func testRelaunchLocksVaultAndClearsInvitation() {
        let passphrase = createWorkspace()
        enter("another", in: "Single-use invitation")
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        app.launchArguments.append("-VerifyMelodyTestVault")
        app.launch()
        XCTAssertTrue(button("Unlock").waitForExistence(timeout: 10))
        XCTAssertFalse(button("Review invitation").exists)
        XCTAssertFalse(secure("Single-use invitation").exists)
        enter(String(passphrase.dropLast()), in: "Master password")
        press("Unlock")
        expect("Check password")
        enter(passphrase, in: "Master password")
        press("Unlock")
        press("Join workspace")
        expectEmptyInvitation()
    }
}
