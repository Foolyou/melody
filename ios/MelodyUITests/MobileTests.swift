import XCTest
import UIKit

final class MobileTests: XCTestCase {
    @MainActor
    private func capture(_ app: XCUIApplication, _ name: String, dark: Bool? = nil) throws {
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "current-route").firstMatch.exists)
        XCTAssertFalse(app.segmentedControls["route"].exists)
        XCTAssertFalse(app.buttons["logout"].exists)
        let png = XCUIScreen.main.screenshot().pngRepresentation
        if let dark {
            let frame = try XCTUnwrap(UIImage(data: png)?.cgImage)
            let area = CGRect(x: 0, y: CGFloat(frame.height) * 0.22,
                              width: CGFloat(frame.width) / 2, height: CGFloat(frame.height) * 0.34)
            let panel = try XCTUnwrap(frame.cropping(to: area))
            let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
            let context = try XCTUnwrap(CGContext(data: nil, width: panel.width, height: panel.height,
                                                  bitsPerComponent: 8, bytesPerRow: panel.width * 4, space: space,
                                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.draw(panel, in: CGRect(x: 0, y: 0, width: CGFloat(panel.width), height: CGFloat(panel.height)))
            let bytes = try XCTUnwrap(context.data?.assumingMemoryBound(to: UInt8.self))
            var background = 0, fill = 0, ink = 0
            for row in 0..<panel.height {
                let edge = Int(bytes[(row * panel.width + panel.width / 30) * 4])
                if (dark ? edge < 50 : edge > 220) { background += 1 }
            }
            for i in stride(from: 0, to: panel.width * panel.height * 4, by: 4) where bytes[i] <= 5 {
                let green = Int(bytes[i + 1]), blue = Int(bytes[i + 2])
                if abs(green - 157) <= 5 && abs(blue - 212) <= 5 { fill += 1 }
                if abs(green - 36) <= 5 && abs(blue - 64) <= 5 { ink += 1 }
            }
            XCTAssertGreaterThan(background, panel.height * 9 / 10, "\(name) background \(background)")
            XCTAssertGreaterThan(fill, 5000, "\(name) fill \(fill)")
            XCTAssertGreaterThan(ink, 20, "\(name) ink \(ink)")
        }
        let image = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
        image.name = name
        image.lifetime = .keepAlways
        add(image)
    }

    @MainActor
    private func application() -> XCUIApplication {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN"]
        return app
    }

    @MainActor
    private func checkPairing(dark: Bool) throws {
        #if MELODY_TEST && targetEnvironment(simulator)
        let app = application()
        app.launch()
        defer { app.terminate() }
        let pair = app.buttons["pair"]
        XCTAssertTrue(pair.waitForExistence(timeout: 25))
        XCTAssertFalse(pair.isEnabled)
        try capture(app, dark ? "09-ios-dark" : "01-pairing", dark: dark)
        #else
        throw XCTSkip("请通过隔离的模拟器验收脚本运行此用例。")
        #endif
    }

    @MainActor
    func testLightPairing() throws {
        try checkPairing(dark: false)
    }

    @MainActor
    func testDarkPairing() throws {
        try checkPairing(dark: true)
    }

    @MainActor
    func testPairingResumesAfterBackground() throws {
        #if MELODY_TEST && targetEnvironment(simulator)
        let app = application()
        app.launch()
        defer { app.terminate() }

        let server = app.textFields["server"]
        let code = app.secureTextFields["code"]
        XCTAssertTrue(server.waitForExistence(timeout: 25))
        let emptyCode = code.value as? String
        let address = "relay.example.invalid"
        server.tap()
        server.typeText(address)

        func resume() {
            XCUIDevice.shared.press(.home)
            XCTAssertTrue(app.wait(for: .runningBackground, timeout: 3) || app.state == .runningBackgroundSuspended)
            app.activate()
            XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
            guard server.waitForExistence(timeout: 10) else {
                if app.staticTexts["连接工作空间"].exists { XCTFail("Pairing field missing") }
                else if app.buttons["pair"].exists { XCTFail("Pairing header missing") }
                else if app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "钥匙串")).count > 0 {
                    XCTFail("Pairing keychain unavailable")
                } else if app.scrollViews.firstMatch.exists { XCTFail("Pairing scroll view empty") }
                else { XCTFail("Pairing screen hidden") }
                return
            }
            XCTAssertEqual(server.value as? String, address)
        }

        resume()
        code.tap()
        code.typeText("1234567890")
        let filledCode = code.value as? String
        XCTAssertNotEqual(filledCode, emptyCode)
        resume()
        XCTAssertEqual(code.value as? String, filledCode)
        server.tap()
        resume()
        XCTAssertEqual(code.value as? String, filledCode)

        app.terminate()
        app.launch()
        XCTAssertTrue(code.waitForExistence(timeout: 25))
        XCTAssertEqual(code.value as? String, emptyCode)
        #else
        throw XCTSkip("请通过隔离的模拟器验收脚本运行此用例。")
        #endif
    }

    @MainActor
    func testMobileWorkspace() throws {
        #if MELODY_TEST && targetEnvironment(simulator)
        let app = application()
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
        app.launchArguments.append("--fixture")
        app.launch()
        let pair = app.buttons["pair"]
        tap(pair, "pair")
        let inbox = app.navigationBars["会话"]
        expect(inbox, "inbox")
        try capture(app, "02-inbox")
        tap(app.tabBars.buttons["待办"], "pending")
        try capture(app, "03-pending")
        let pending = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "地图搜索体验")).firstMatch
        tap(pending, "session")
        expect(app.buttons["approve"], "approval")
        XCTAssertFalse(app.staticTexts["work-info"].exists)
        XCTAssertFalse(app.descendants(matching: .any).matching(identifier: "composer").firstMatch.exists)
        try capture(app, "04-approval")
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
        try capture(app, "05-bots")
        tap(app.tabBars.buttons["会话"], "inbox")
        expect(inbox, "inbox")
        tap(app.buttons["new"], "create menu", scroll: false)
        tap(app.buttons["新建会话"], "new session", scroll: false)
        let name = app.textFields["session-name"]
        tap(name, "name")
        let title = "Offline Notes"
        name.typeText(title)
        let entered = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", title), object: name)
        guard XCTWaiter.wait(for: [entered], timeout: 10) == .completed, name.value as? String == title else {
            let observed = name.value as? String ?? ""
            let status: String
            if observed.isEmpty { status = "empty" }
            else if observed == title { status = "late" }
            else if title.hasPrefix(observed) { status = "partial" }
            else { status = "different" }
            XCTFail("Session name mismatch " + status)
            return
        }
        tap(app.buttons["commit"], "create session")
        expect(app.navigationBars[title], "created")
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
