import AppKit
@preconcurrency import ScreenCaptureKit
import Security
import SwiftUI
import XCTest
@testable import Melody

private final class TemporaryCredentials: CredentialStorage {
    private var values: [String: Data] = [:]
    var empty: Bool { values.isEmpty }

    func load<Value: Decodable>(_ item: String) throws -> Value? {
        try values[item].map { try JSONDecoder().decode(Value.self, from: $0) }
    }

    func save<Value: Encodable>(_ item: String, _ value: Value) throws {
        values[item] = try JSONEncoder().encode(value)
    }

    func remove(_ item: String) throws {
        values.removeValue(forKey: item)
    }
}

final class MacClientTests: XCTestCase {
    func testDeviceOnlyKeychain() {
        let query = Keychain.key("account")
        XCTAssertEqual(query[kSecUseDataProtectionKeychain as String] as? Bool, true)
        XCTAssertEqual(query[kSecAttrSynchronizable as String] as? Bool, false)
        XCTAssertNil(query[kSecAttrAccessGroup as String])
    }

    @MainActor
    func testPrimaryButtonUsesNotePalette() throws {
        for scheme in [ColorScheme.light, .dark] {
            let button = Button {} label: {
                Rectangle().frame(width: 16, height: 12)
            }
            .melodyPrimary()
            .environment(\.colorScheme, scheme)
            let renderer = ImageRenderer(content: button)
            renderer.scale = 2
            let bitmap = NSBitmapImageRep(cgImage: try XCTUnwrap(renderer.cgImage))
            func check(_ x: Int, _ expected: [CGFloat]) throws {
                let color = try XCTUnwrap(bitmap.colorAt(x: x, y: bitmap.pixelsHigh / 2)?.usingColorSpace(.sRGB))
                let channels = [color.redComponent, color.greenComponent, color.blueComponent]
                for (channel, value) in zip(channels, expected) {
                    XCTAssertEqual(channel * 255, value, accuracy: 5)
                }
                XCTAssertEqual(color.alphaComponent, 1, accuracy: 0.01)
            }
            try check(bitmap.pixelsWide / 2, [0, 36, 64])
            try check(bitmap.pixelsWide / 4, [0, 157, 212])
        }
    }

    @MainActor
    func testRejectsInsecureEnrollment() async {
        let reply = await Client.exchange(["server": "http://localhost"])
        XCTAssertEqual(reply.code, 400)
        XCTAssertNil(reply.device)
    }

    @MainActor
    func testMacWorkspaceWithIsolatedCoordinator() async throws {
        guard let file = Bundle(for: Self.self).url(forResource: "Synthetic", withExtension: "json") else {
            throw XCTSkip("请通过隔离的 Mac 验收脚本运行集成用例。")
        }
        let credentials = TemporaryCredentials()
        let store = Store(credentials: credentials)
        store.activate()
        XCTAssertFalse(store.paired)
        XCTAssertFalse(store.canNavigate)
        try await capture(store, name: "07-mac-pairing", content: Pairing())
        var fields: Fields = try JSONDecoder().decode([String: String].self, from: Data(contentsOf: file))
        fields["remote"] = true
        var wrong = fields
        let pin = try XCTUnwrap(fields["pin"] as? String)
        wrong["pin"] = (pin.first == "0" ? "1" : "0") + String(pin.dropFirst())
        await store.pair(wrong)
        XCTAssertFalse(store.paired)
        XCTAssertTrue(credentials.empty)
        await store.pair(fields)
        XCTAssertTrue(store.paired)
        await store.refresh()
        XCTAssertTrue(store.canNavigate)
        XCTAssertTrue(store.canAct)
        let space = try XCTUnwrap(store.board?.space)
        let session = try XCTUnwrap(space.pending.first)
        store.open(session.id)
        await store.refresh()
        let current = try XCTUnwrap(store.board?.focus)
        let ask = try XCTUnwrap(current.ask)
        let run = try XCTUnwrap(current.current)
        XCTAssertEqual(current.phase, .approval)
        let board = try XCTUnwrap(store.board)
        try await capture(store, name: "06-mac-approval", content: MacWorkspace(board: board))
        try await capture(store, name: "08-mac-dark", appearance: .darkAqua, content: MacWorkspace(board: board))
        let otherCredentials = TemporaryCredentials()
        let other = Store(credentials: otherCredentials)
        let otherID = try await enroll(other, via: store, using: fields)
        other.open(session.id)
        await other.refresh()
        XCTAssertTrue(other.board?.focus?.ask?.id == ask.id)
        let denied = await other.perform(["type": "newSpace", "name": "受限空间", "strict": true])
        XCTAssertNil(denied)
        XCTAssertTrue(other.canAct)

        let answer: Fields = ["type": "answer", "run": run, "requestId": ask.id, "accept": true]
        let approved = await store.perform(answer)
        XCTAssertNotNil(approved)
        try await waitForUpdate(store) { session in
            session.phase == .running && session.ask == nil &&
                session.messages?.contains { $0.approval?.command == "npm run test:search" } == true
        }
        XCTAssertNil(store.board?.focus?.ask)
        let duplicate = await store.perform(answer)
        XCTAssertNil(duplicate)
        XCTAssertTrue(store.board?.focus?.messages?.contains { $0.approval?.command == "npm run test:search" } == true)
        let steered = await store.perform(["type": "steer", "run": run, "text": "补充离线搜索"])
        XCTAssertNotNil(steered)
        try await waitForUpdate(store) { $0.messages?.contains { $0.text == "补充离线搜索" } == true }
        await other.refresh()
        XCTAssertNil(other.board?.focus?.ask)
        XCTAssertTrue(other.board?.focus?.messages?.contains { $0.text == "补充离线搜索" } == true)
        let revoked = await store.perform(["type": "revokeClient", "client": otherID])
        XCTAssertNotNil(revoked)
        await other.refresh()
        XCTAssertFalse(other.paired)
        XCTAssertFalse(other.canAct)
        XCTAssertNil(other.board)
        XCTAssertTrue(otherCredentials.empty)
        XCTAssertTrue(store.canAct)
        XCTAssertTrue(store.board?.focus?.id == session.id)
        let forgottenID = try await enroll(other, via: store, using: fields)
        XCTAssertTrue(forgottenID != otherID)
        await other.leave(local: true)
        XCTAssertTrue(otherCredentials.empty)
        other.suspend()
        other.activate()
        XCTAssertFalse(other.paired)
        await store.refresh()
        XCTAssertTrue(store.board?.clients.contains { $0.id == forgottenID } == true)
        let removed = await store.perform(["type": "revokeClient", "client": forgottenID])
        XCTAssertNotNil(removed)
        store.suspend()
        XCTAssertFalse(store.paired)
        XCTAssertFalse(store.canAct)
        XCTAssertNil(store.board)
        let blocked = await store.perform(answer)
        XCTAssertNil(blocked)
        store.activate()
        await store.refresh()
        XCTAssertEqual(store.board?.focus?.id, session.id)
        XCTAssertNotNil(store.relay)
        XCTAssertEqual(store.mode, .auto)
        XCTAssertFalse(store.remote)
        store.chooseRoute(.direct)
        await store.refresh()
        XCTAssertFalse(store.remote)
        XCTAssertTrue(store.online)
        store.chooseRoute(.relay)
        await store.refresh()
        XCTAssertTrue(store.remote && store.online)
        let node = try XCTUnwrap(space.nodes.first)
        let project = try XCTUnwrap(node.info.projects.first)
        let created = await store.perform(["type": "session", "name": "发布检查", "node": node.id,
                                           "project": project, "bot": "", "independent": true])
        let id = try XCTUnwrap(created?.id)
        store.showCreatedSession(id, in: space.id)
        store.editorDismissed()
        await store.refresh()
        XCTAssertEqual(store.path, [id])
        XCTAssertEqual(store.board?.focus?.id, id)
        let sent = await store.perform(["type": "send", "session": id, "mode": "chat", "node": node.id,
                                        "text": "检查发布记录", "requires": [String]()])
        XCTAssertNotNil(sent)
        try await waitForUpdate(store) { $0.messages?.contains { $0.text == "检查发布记录" } == true }
        store.open(session.id)
        await store.refresh()
        XCTAssertEqual(store.path, [session.id])
        XCTAssertFalse(store.board?.focus?.messages?.contains { $0.text == "检查发布记录" } == true)
        let createdSpace = await store.perform(["type": "newSpace", "name": "另一空间", "strict": false])
        let second = try XCTUnwrap(createdSpace?.id)
        store.choose(second)
        XCTAssertTrue(store.path.isEmpty)
        XCTAssertNil(store.board)
        XCTAssertFalse(store.canAct)
        await store.refresh()
        XCTAssertEqual(store.board?.space.id, second)
        store.open(session.id)
        XCTAssertTrue(store.path.isEmpty)
        await store.leave()
        XCTAssertFalse(store.paired)
        XCTAssertTrue(credentials.empty)
        store.suspend()
        store.activate()
        XCTAssertFalse(store.paired)
    }

    @MainActor
    private func enroll(_ member: Store, via owner: Store, using fields: Fields) async throws -> String {
        let invitation = await owner.perform(["type": "pair", "target": "client"])
        var payload = fields
        payload["code"] = try XCTUnwrap(invitation?.value["code"] as? String)
        payload["name"] = "接续设备"
        member.activate()
        await member.pair(payload)
        await member.refresh()
        XCTAssertTrue(member.paired)
        XCTAssertFalse(member.canAct)
        XCTAssertNil(member.board)
        XCTAssertFalse(member.waiting.isEmpty)
        await owner.refresh()
        let request = try XCTUnwrap(owner.board?.clients.first {
            $0.pending == true && $0.fingerprint == member.waiting
        })
        let confirmed = await owner.perform(["type": "confirmClient", "client": request.id,
                                             "fingerprint": member.waiting])
        XCTAssertNotNil(confirmed)
        await member.refresh()
        XCTAssertTrue(member.canAct)
        XCTAssertTrue(member.board?.me.owner == false)
        XCTAssertTrue(member.board?.me.id == request.id)
        XCTAssertTrue(member.board?.space.id == owner.board?.space.id)
        return request.id
    }

    @MainActor
    private func waitForUpdate(_ store: Store, line: UInt = #line, until matches: (Session) -> Bool) async throws {
        let deadline = ContinuousClock.now.advanced(by: .seconds(10))
        while ContinuousClock.now < deadline {
            if let focus = store.board?.focus, matches(focus) { return }
            try await Task.sleep(for: .milliseconds(80))
            await store.refresh()
        }
        XCTFail("未收到执行端确认", line: line)
    }

    @MainActor
    private func capture<Content: View>(_ store: Store, name: String, appearance: NSAppearance.Name = .aqua,
                                        content: Content) async throws {
        guard #available(macOS 14.4, *) else { throw XCTSkip("窗口截图需要 macOS 14.4 或更高版本。") }
        let size = NSRect(x: 0, y: 0, width: 1120, height: 760)
        let style: NSWindow.StyleMask = [.titled, .closable, .miniaturizable, .resizable]
        let window = NSWindow(contentRect: size, styleMask: style, backing: .buffered, defer: false)
        window.title = "Melody"
        window.appearance = NSAppearance(named: appearance)
        window.isReleasedWhenClosed = false
        let screen = content.environment(store).tint(.melody).frame(minWidth: 880, minHeight: 620)
        window.contentView = NSHostingView(rootView: screen)
        window.setContentSize(size.size)
        window.center()
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        try await Task.sleep(for: .milliseconds(900))
        let available = try await SCShareableContent.currentProcess
        let target = try XCTUnwrap(available.windows.first { $0.windowID == CGWindowID(window.windowNumber) })
        let filter = SCContentFilter(desktopIndependentWindow: target)
        let configuration = SCStreamConfiguration()
        configuration.width = Int(target.frame.width * window.backingScaleFactor)
        configuration.height = Int(target.frame.height * window.backingScaleFactor)
        configuration.showsCursor = false
        configuration.ignoreShadowsSingleWindow = true
        let frame = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)
        let bitmap = NSBitmapImageRep(cgImage: frame)
        XCTAssertGreaterThanOrEqual(bitmap.pixelsWide, 880, "\(name) width \(bitmap.pixelsWide)")
        if name == "06-mac-approval" || name == "08-mac-dark" {
            let area = CGRect(x: 22, y: 90, width: 245, height: 420)
                .applying(CGAffineTransform(scaleX: window.backingScaleFactor, y: window.backingScaleFactor))
            let sidebar = try XCTUnwrap(frame.cropping(to: area))
            let bytes = try XCTUnwrap(NSBitmapImageRep(cgImage: sidebar).representation(using: .png, properties: [:]))
            XCTAssertGreaterThan(bytes.count, 6000, "会话侧栏未渲染")
        }
        let image = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
        XCTAssertGreaterThan(image.count, 12000)
        let artifact = XCTAttachment(data: image, uniformTypeIdentifier: "public.png")
        artifact.name = name
        artifact.lifetime = .keepAlways
        add(artifact)
    }
}
