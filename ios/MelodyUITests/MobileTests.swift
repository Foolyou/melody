import XCTest

final class MobileTests: XCTestCase {
    @MainActor
    func testMobileWorkspace() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN"]
        app.launch()
        func artifact(_ label: String) {
            let image = XCTAttachment(data: XCUIScreen.main.screenshot().pngRepresentation, uniformTypeIdentifier: "public.png")
            image.name = label
            image.lifetime = .keepAlways
            add(image)
        }
        func tap(_ element: XCUIElement, _ label: String) {
            if !element.waitForExistence(timeout: 4) && label == "relay" { app.swipeUp() }
            XCTAssertTrue(element.waitForExistence(timeout: 18), "Missing " + label)
            for _ in 0..<3 where !element.isHittable { app.swipeUp() }
            let enabled = NSPredicate(format: "enabled == true")
            let available = XCTNSPredicateExpectation(predicate: enabled, object: element)
            XCTAssertEqual(XCTWaiter.wait(for: [available], timeout: 12), .completed, "Disabled " + label)
            element.tap()
        }
        let pair = app.buttons["pair"]
        XCTAssertTrue(pair.waitForExistence(timeout: 12))
        XCTAssertFalse(pair.isEnabled)
        artifact("01-pairing")
        app.terminate()
        app.launchArguments.append("--fixture")
        app.launch()
        tap(pair, "pair")
        let inbox = app.navigationBars["会话"]
        XCTAssertTrue(inbox.waitForExistence(timeout: 18))
        artifact("02-inbox")
        tap(app.tabBars.buttons["待办"], "pending")
        artifact("03-pending")
        let pending = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "地图搜索体验")).firstMatch
        tap(pending, "session")
        XCTAssertTrue(app.buttons["approve"].waitForExistence(timeout: 15))
        artifact("04-approval")
        tap(app.buttons["approve"], "approve")
        let confirm = app.buttons["确认执行"]
        tap(confirm, "confirm")
        let field = app.descendants(matching: .any).matching(identifier: "composer").firstMatch
        tap(field, "composer")
        field.typeText("Verify offline search")
        tap(app.buttons["send"], "steer")
        XCTAssertTrue(app.staticTexts["Verify offline search"].waitForExistence(timeout: 15))
        app.terminate()
        app.launchArguments.removeLast()
        app.launch()
        XCTAssertTrue(inbox.waitForExistence(timeout: 15))
        tap(app.tabBars.buttons["管理"], "settings")
        tap(app.buttons["route"], "relay")
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "切回直连")).firstMatch.waitForExistence(timeout: 12))
        tap(app.tabBars.buttons["Bot"], "bots")
        artifact("05-bots")
        tap(app.tabBars.buttons["会话"], "inbox")
        tap(app.buttons["new"], "create menu")
        tap(app.buttons["新建会话"], "new session")
        let name = app.textFields["session-name"]
        tap(name, "name")
        name.typeText("Offline Notes")
        tap(app.buttons["commit"], "create session")
        XCTAssertTrue(app.navigationBars["Offline Notes"].waitForExistence(timeout: 15))
        let chat = app.descendants(matching: .any).matching(identifier: "composer").firstMatch
        tap(chat,"message")
        chat.typeText("Check release")
        tap(app.buttons["send"],"send")
        XCTAssertTrue(app.staticTexts["Check release"].waitForExistence(timeout: 15))
    }
}
