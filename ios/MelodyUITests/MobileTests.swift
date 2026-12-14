import XCTest

final class MobileTests: XCTestCase {
    @MainActor
    func testMobileWorkspace() throws {
        #if MELODY_TEST && targetEnvironment(simulator)
        continueAfterFailure = false
        let originalAppearance = XCUIDevice.shared.appearance
        defer { XCUIDevice.shared.appearance = originalAppearance }
        XCUIDevice.shared.appearance = .light
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN"]
        app.launch()
        func artifact(_ label: String) {
            XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "current-route").firstMatch.exists)
            XCTAssertFalse(app.segmentedControls["route"].exists)
            XCTAssertFalse(app.buttons["logout"].exists)
            let image = XCTAttachment(data: XCUIScreen.main.screenshot().pngRepresentation, uniformTypeIdentifier: "public.png")
            image.name = label
            image.lifetime = .keepAlways
            add(image)
        }
        func state() -> String {
            var signals: [String] = []
            for (key, value) in [
                ("identity", "协调端身份、"), ("network", "无法取得协调端"), ("keychain", "钥匙串"),
                ("expired", "配对码无效"), ("decode", "无法读取空间"), ("direct", "无法验证直连"),
                ("pending", "等待确认"), ("remote", "中继连接或身份"), ("invalid", "无法识别设备"),
                ("loading", "正在同步会话"), ("switch", "中继连接"), ("busy", "正在核验身份")
            ] where app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", value)).firstMatch.exists {
                signals.append(key)
            }
            if app.alerts.firstMatch.exists { signals.append("alert") }
            if app.buttons["pair"].exists { signals.append("unpaired") }
            if app.tabBars.firstMatch.exists { signals.append("tabs") }
            if app.navigationBars["会话"].exists { signals.append("list") }
            if app.navigationBars["新建会话"].exists { signals.append("editor") }
            if app.buttons["session-settings"].exists { signals.append("conversation") }
            if app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Offline Notes")).firstMatch.exists {
                signals.append("created")
            }
            return "signals-" + signals.joined(separator: "-")
        }
        func expect(_ element: XCUIElement, _ label: String, line: UInt = #line) {
            if !element.waitForExistence(timeout: 25) {
                XCTFail("Missing " + label + " " + state(), line: line)
            }
        }
        func tap(_ element: XCUIElement, _ label: String, scroll: Bool = true, line: UInt = #line) {
            if label == "relay" || label == "logout" {
                for _ in 0..<3 where !element.exists { app.swipeUp() }
            }
            expect(element, label, line: line)
            if scroll {
                for _ in 0..<3 where !element.isHittable { app.swipeUp() }
            }
            let enabled = NSPredicate(format: "enabled == true")
            let available = XCTNSPredicateExpectation(predicate: enabled, object: element)
            if XCTWaiter.wait(for: [available], timeout: 20) != .completed {
                XCTFail("Disabled " + label + " " + state(), line: line)
            }
            if !scroll, #available(iOS 18.0, *), !element.wait(for: \.isHittable, toEqual: true, timeout: 15) {
                XCTFail("Not hittable " + label + " " + state(), line: line)
            }
            element.tap()
        }
        let pair = app.buttons["pair"]
        expect(pair, "initial")
        XCTAssertFalse(pair.isEnabled)
        artifact("01-pairing")
        app.terminate()
        XCUIDevice.shared.appearance = .dark
        app.launch()
        expect(pair, "dark-pairing")
        XCTAssertFalse(pair.isEnabled)
        artifact("09-ios-dark")
        app.terminate()
        XCUIDevice.shared.appearance = .light
        app.launchArguments.append("--fixture")
        app.launch()
        tap(pair, "pair")
        let inbox = app.navigationBars["会话"]
        expect(inbox, "inbox")
        artifact("02-inbox")
        tap(app.tabBars.buttons["待办"], "pending")
        artifact("03-pending")
        let pending = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "地图搜索体验")).firstMatch
        tap(pending, "session")
        expect(app.buttons["approve"], "approval")
        XCTAssertFalse(app.staticTexts["work-info"].exists)
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "composer").firstMatch.exists)
        artifact("04-approval")
        tap(app.buttons["approve"], "approve")
        let confirm = app.buttons.matching(NSPredicate(format: "identifier == %@ OR label == %@", "confirm-operation", "确认执行")).firstMatch
        tap(confirm, "confirm")
        let record = app.staticTexts["decision-content"]
        expect(record, "history")
        XCTAssertEqual(record.label, "npm run test:search")
        let field = app.descendants(matching: .any).matching(identifier: "composer").firstMatch
        tap(field, "composer")
        field.typeText("Verify offline search")
        tap(app.buttons["send"], "steer")
        expect(app.staticTexts["Verify offline search"], "steered")
        app.terminate()
        app.launchArguments.removeLast()
        app.launch()
        expect(inbox, "restored")
        tap(app.tabBars.buttons["管理"], "settings")
        func connection(_ value: String) -> XCUIElement {
            app.descendants(matching: .any).matching(
                NSPredicate(format: "identifier == %@ AND value == %@", "current-route", value)
            ).firstMatch
        }
        let automatic = app.buttons.matching(NSPredicate(format: "label == %@", "自动")).firstMatch
        let relayOnly = app.buttons.matching(NSPredicate(format: "label == %@", "仅中继")).firstMatch
        for _ in 0..<3 where !automatic.exists { app.swipeUp() }
        expect(automatic, "connection modes")
        XCTAssertTrue(automatic.isSelected)
        expect(connection("直连"), "preferred direct")
        tap(relayOnly, "relay")
        expect(connection("中继连接"), "switched")
        XCTAssertTrue(relayOnly.isSelected)
        tap(app.tabBars.buttons["Bot"], "bots")
        artifact("05-bots")
        tap(app.tabBars.buttons["会话"], "inbox")
        expect(inbox, "inbox")
        tap(app.buttons["new"], "create menu", scroll: false)
        tap(app.buttons["新建会话"], "new session", scroll: false)
        let name = app.textFields["session-name"]
        tap(name, "name")
        name.typeText("Offline Notes")
        XCTAssertEqual(name.value as? String, "Offline Notes")
        tap(app.buttons["commit"], "create session")
        expect(app.navigationBars["Offline Notes"], "created")
        let chat = app.descendants(matching: .any).matching(identifier: "composer").firstMatch
        tap(chat, "message")
        chat.typeText("Check release")
        tap(app.buttons["send"], "send")
        expect(app.staticTexts["Check release"], "sent")
        tap(app.navigationBars["Offline Notes"].buttons.firstMatch, "back")
        tap(app.tabBars.buttons["管理"], "settings")
        tap(app.buttons["logout"], "logout")
        tap(app.buttons["确认退出"], "confirm logout")
        expect(pair, "cleared")
        XCTAssertFalse(pair.isEnabled)
        app.terminate()
        app.launch()
        expect(pair, "signed out")
        XCTAssertFalse(pair.isEnabled)
        #else
        throw XCTSkip("请通过隔离的模拟器验收脚本运行此用例。")
        #endif
    }
}
