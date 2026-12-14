import CryptoKit
import Foundation
import Security

enum StorageFailure: Error { case keychain, corrupted }

enum RouteMode: String, Codable, CaseIterable {
    case auto, direct, relay

    var label: String {
        switch self {
        case .auto: "自动"
        case .direct: "仅直连"
        case .relay: "仅中继"
        }
    }
}

struct Profile: Codable {
    let credential: Data
    var remote = false
    var route: RouteMode?
    var relaySuspended: Bool?
    var requestMode: RouteMode { relaySuspended == true ? .direct : mode }
    var mode: RouteMode { route ?? (remote ? .relay : .auto) }
    var space = ""
    var id: String { identity["id"] as? String ?? "" }
    var server: String { identity["server"] as? String ?? "" }
    var relay: String? { (identity["relay"] as? Fields)?["url"] as? String }
    var identity: Fields { (try? JSONSerialization.jsonObject(with: credential)) as? Fields ?? [:] }
}

struct Pending: Codable, Identifiable {
    let id, space, fingerprint: String
    let date: Date

    func canDismiss(after status: ReceiptStatus, at now: Date) -> Bool {
        status == .absent && now.timeIntervalSince(date) > 120
    }
}

enum ReceiptStatus { case recorded, absent, uncertain }

protocol CredentialStorage {
    func load<Value: Decodable>(_ item: String) throws -> Value?
    func save<Value: Encodable>(_ item: String, _ value: Value) throws
    func remove(_ item: String) throws
}

struct Keychain: CredentialStorage {
    static func key(_ item: String) -> Fields {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: (Bundle.main.bundleIdentifier ?? "melody") + ".v3",
         kSecAttrAccount as String: item,
         kSecUseDataProtectionKeychain as String: true,
         kSecAttrSynchronizable as String: false]
    }

    func load<Value: Decodable>(_ item: String) throws -> Value? {
        var query = Self.key(item)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var ref: CFTypeRef?
        let result = SecItemCopyMatching(query as CFDictionary, &ref)
        if result == errSecItemNotFound { return nil }
        guard result == errSecSuccess, let data = ref as? Data else { throw StorageFailure.keychain }
        return try JSONDecoder().decode(Value.self, from: data)
    }

    func save<Value: Encodable>(_ item: String, _ value: Value) throws {
        let query = Self.key(item)
        let attributes: Fields = [
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: try JSONEncoder().encode(value)
        ]
        let status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            let complete = query.merging(attributes) { _, new in new }
            guard SecItemAdd(complete as CFDictionary, nil) == errSecSuccess else { throw StorageFailure.keychain }
        } else if status != errSecSuccess {
            throw StorageFailure.keychain
        }
    }

    func remove(_ item: String) throws {
        let result = SecItemDelete(Self.key(item) as CFDictionary)
        if result != errSecSuccess && result != errSecItemNotFound { throw StorageFailure.keychain }
    }
}

@MainActor
struct Reply {
    let code: Int
    let message: String
    let value: Fields
    let device: Fields?
    let relayChanged: Bool
    let viaRelay: Bool
    var id: String? { value["id"] as? String }
    var receipt: ReceiptStatus {
        guard code == 200, let flag = value["recorded"] as? NSNumber,
              CFGetTypeID(flag) == CFBooleanGetTypeID() else { return .uncertain }
        return flag.boolValue ? .recorded : .absent
    }

    init(_ body: Fields) {
        code = body["code"] as? Int ?? 503
        message = body["message"] as? String ?? "操作未确认，请核对原任务。"
        value = body["value"] as? Fields ?? [:]
        device = body["device"] as? Fields
        relayChanged = body["relayChanged"] as? Bool ?? false
        viaRelay = body["remote"] as? Bool ?? false
    }
}

@MainActor
enum Client {
    private nonisolated static func send(_ input: Data) -> Data {
        var request = input
        request.append(0)
        defer { request.resetBytes(in: 0..<request.count) }
        return request.withUnsafeBytes { buffer in
            guard let first = buffer.bindMemory(to: CChar.self).baseAddress,
                  let pointer = MelodyExchange(first) else { return Data() }
            let size = strlen(pointer)
            defer {
                UnsafeMutableRawPointer(pointer).initializeMemory(as: UInt8.self, repeating: 0, count: size)
                free(pointer)
            }
            return Data(bytes: pointer, count: size)
        }
    }

    static func exchange(_ payload: Fields) async -> Reply {
        guard let request = try? JSONSerialization.data(withJSONObject: payload) else { return Reply([:]) }
        let response = await Task.detached(priority: .userInitiated) { send(request) }.value
        return Reply((try? JSONSerialization.jsonObject(with: response)) as? Fields ?? [:])
    }

    static func call(_ profile: Profile, _ call: Fields, scope: Fields? = nil) async -> Reply {
        var fields: Fields = ["device": profile.identity, "mode": profile.requestMode.rawValue, "call": call]
        fields["scope"] = scope
        return await exchange(fields)
    }

    static func fingerprint(_ action: Fields) throws -> String {
        let bytes = try JSONSerialization.data(withJSONObject: action, options: [.sortedKeys])
        return Data(SHA256.hash(data: bytes)).base64EncodedString()
    }
}
