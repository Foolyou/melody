import Foundation
import Network
import UIKit

@main
@MainActor
final class ClientLifetime: NSObject {
    static let shared = ClientLifetime()

    static func main() {
        shared.observe()
        guard let workspace = try? workspaceDirectory() else { fatalError("Protected storage unavailable") }
        #if DEBUG && targetEnvironment(simulator)
        if CommandLine.arguments.contains("-VerifyMelodyTestVault") {
            let storage = workspace.appendingPathComponent("client/default")
            let header = storage.appendingPathComponent("vault.header")
            let database = storage.appendingPathComponent("vault.sqlite")
            do {
                let size = try header.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
                let file = try FileHandle(forReadingFrom: database)
                defer { try? file.close() }
                guard size > 0, try file.seekToEnd() >= 4096 else { fatalError("Incomplete test vault") }
                try file.seek(toOffset: 0)
                guard let prefix = try file.read(upToCount: 16), prefix.count == 16,
                      prefix != Data("SQLite format 3\0".utf8) else { fatalError("Invalid test vault format") }
            } catch {
                fatalError("Test vault unavailable")
            }
        }
        #endif
        melody_start(workspace.path)
    }

    private var curtain: UIWindow?
    private var hiddenSince: ContinuousClock.Instant?
    private var ticket: UInt64 = 0
    private let monitor = NWPathMonitor()

    func observe() {
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(cover), name: UIScene.willDeactivateNotification, object: nil)
        center.addObserver(self, selector: #selector(resume), name: UIScene.didActivateNotification, object: nil)
        center.addObserver(self, selector: #selector(suspend), name: UIScene.didEnterBackgroundNotification, object: nil)
        center.addObserver(self, selector: #selector(locked), name: UIApplication.protectedDataWillBecomeUnavailableNotification, object: nil)
        center.addObserver(self, selector: #selector(unlocked), name: UIApplication.protectedDataDidBecomeAvailableNotification, object: nil)
        monitor.pathUpdateHandler = { path in
            melody_network(path.status == .satisfied)
        }
        monitor.start(queue: DispatchQueue(label: "Melody.Network"))
    }

    @objc private func cover(_ note: Notification) {
        guard let scene = note.object as? UIWindowScene else { return }
        shield(scene)
    }

    private func shield(_ scene: UIWindowScene) {
        ticket &+= 1
        if hiddenSince == nil { hiddenSince = .now }
        guard curtain == nil else { return }
        let window = UIWindow(windowScene: scene)
        let controller = UIViewController()
        controller.view.backgroundColor = .systemBackground
        controller.view.accessibilityViewIsModal = true
        let symbol = UIImageView(image: UIImage(named: "Note"))
        symbol.contentMode = .scaleAspectFit
        symbol.clipsToBounds = true
        symbol.layer.cornerRadius = 13.5
        symbol.layer.cornerCurve = .continuous
        symbol.translatesAutoresizingMaskIntoConstraints = false
        controller.view.addSubview(symbol)
        NSLayoutConstraint.activate([
            symbol.widthAnchor.constraint(equalToConstant: 48),
            symbol.heightAnchor.constraint(equalToConstant: 48),
            symbol.centerXAnchor.constraint(equalTo: controller.view.centerXAnchor),
            symbol.centerYAnchor.constraint(equalTo: controller.view.centerYAnchor)
        ])
        window.rootViewController = controller
        window.windowLevel = .alert + 1
        window.isHidden = false
        curtain = window
    }

    @objc private func suspend(_ note: Notification) {
        cover(note)
        InvitationCamera.shared.cancel()
    }

    @objc private func locked(_ note: Notification) {
        if let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene {
            shield(scene)
        }
        melody_protected_data(false)
        InvitationCamera.shared.cancel()
    }

    @objc private func unlocked(_ note: Notification) {
        melody_protected_data(true)
        if curtain?.windowScene?.activationState == .foregroundActive { resume(note) }
    }

    @objc private func resume(_ note: Notification) {
        let available = UIApplication.shared.isProtectedDataAvailable
        melody_protected_data(available)
        guard available else { return }
        let expired = hiddenSince.map { $0.duration(to: .now) >= .seconds(300) } ?? false
        hiddenSince = nil
        if expired { InvitationCamera.shared.cancel() }
        melody_resume(ticket, expired)
    }

    var canPresent: Bool {
        curtain == nil && UIApplication.shared.isProtectedDataAvailable
    }

    func reveal(_ id: UInt64) {
        guard id == ticket, UIApplication.shared.isProtectedDataAvailable,
              curtain?.windowScene?.activationState == .foregroundActive else { return }
        curtain?.isHidden = true
        curtain = nil
        InvitationCamera.shared.presentWhenActive()
    }
}

@_cdecl("melody_uncover")
func uncover(_ ticket: UInt64) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { ClientLifetime.shared.reveal(ticket) }
}

func workspaceDirectory() throws -> URL {
    let files = FileManager.default
    var base = try files.url(for: .applicationSupportDirectory, in: .userDomainMask,
                             appropriateFor: nil, create: true)
        .appendingPathComponent("MelodyRust", isDirectory: true)
    #if DEBUG && targetEnvironment(simulator)
    if CommandLine.arguments.contains("-MelodyPairingTestWorkspace") {
        base.appendPathComponent("PairingUITest", isDirectory: true)
    } else if CommandLine.arguments.contains("-MelodyServerTestWorkspace") {
        base.appendPathComponent("ServerUITest", isDirectory: true)
    }
    #endif
    let attributes: [FileAttributeKey: Any] = [.protectionKey: FileProtectionType.complete]
    try files.createDirectory(at: base, withIntermediateDirectories: true, attributes: attributes)
    try files.setAttributes(attributes, ofItemAtPath: base.path)
    var flags = URLResourceValues()
    flags.isExcludedFromBackup = true
    try base.setResourceValues(flags)
    guard try base.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true
        else { throw CocoaError(.fileWriteNoPermission) }
    return base
}
