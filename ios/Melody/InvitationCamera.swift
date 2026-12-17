import AVFoundation
import UIKit
import VisionKit

@_cdecl("melody_scan")
func requestScan(_ id: UInt64) {
    DispatchQueue.main.async { InvitationCamera.shared.start(id) }
}

@MainActor
final class InvitationCamera: NSObject, DataScannerViewControllerDelegate {
    static let shared = InvitationCamera()
    private var ticket: UInt64?
    private var scanner: DataScannerViewController?

    func start(_ id: UInt64) {
        guard ticket == nil, DataScannerViewController.isSupported else {
            melody_scanned(id, nil, 0)
            return
        }
        ticket = id
        Task { @MainActor in
            let granted = await AVCaptureDevice.requestAccess(for: .video)
            guard ticket == id else { return }
            guard granted else {
                cancel()
                return
            }
            presentWhenActive()
        }
    }

    func presentWhenActive() {
        guard let id = ticket, scanner == nil, ClientLifetime.shared.canPresent,
              AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
              let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
                .first(where: { $0.activationState == .foregroundActive }) else { return }
        guard DataScannerViewController.isAvailable,
              let presenter = scene.keyWindow?.rootViewController,
              presenter.presentedViewController == nil else {
            cancel()
            return
        }
        let camera = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .accurate, recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false, isHighlightingEnabled: true
        )
        scanner = camera
        camera.delegate = self
        camera.modalPresentationStyle = .fullScreen
        let close = UIButton(type: .close)
        close.translatesAutoresizingMaskIntoConstraints = false
        close.addTarget(self, action: #selector(cancel), for: .touchUpInside)
        camera.overlayContainerView.addSubview(close)
        NSLayoutConstraint.activate([
            close.topAnchor.constraint(equalTo: camera.overlayContainerView.safeAreaLayoutGuide.topAnchor, constant: 16),
            close.trailingAnchor.constraint(equalTo: camera.overlayContainerView.safeAreaLayoutGuide.trailingAnchor, constant: -16),
            close.widthAnchor.constraint(equalToConstant: 48),
            close.heightAnchor.constraint(equalToConstant: 48)
        ])
        presenter.present(camera, animated: true) {
            guard self.ticket == id else { return }
            do { try camera.startScanning() } catch { self.cancel() }
        }
    }

    func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
                     allItems: [RecognizedItem]) {
        guard dataScanner === scanner else { return }
        for case .barcode(let barcode) in addedItems {
            if let text = barcode.payloadStringValue, text.utf8.count <= 512 {
                finish(text)
                return
            }
        }
    }

    func dataScanner(_ dataScanner: DataScannerViewController, becameUnavailableWithError error: DataScannerViewController.ScanningUnavailable) {
        if dataScanner === scanner { cancel() }
    }

    @objc func cancel() { finish(nil) }

    private func finish(_ text: String?) {
        guard let id = ticket else { return }
        ticket = nil
        scanner?.stopScanning()
        scanner?.dismiss(animated: false)
        scanner = nil
        if let text {
            Array(text.utf8).withUnsafeBufferPointer {
                melody_scanned(id, $0.baseAddress, $0.count)
            }
        } else {
            melody_scanned(id, nil, 0)
        }
    }
}
