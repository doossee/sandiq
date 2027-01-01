import Foundation

/// An error from the Rust core, already worded for the person.
struct CoreError: LocalizedError {
    let text: String
    /// "password", "remote_password", "offline", "github", "repo", "other"
    let kind: String
    var errorDescription: String? { text }
}

private struct Answer<T: Decodable>: Decodable {
    let ok: T?
    let error: String?
    let kind: String?
}

/// For calls whose answer does not matter.
struct Nothing: Decodable {
    init(from decoder: Decoder) throws {}
    init() {}
}

/// Calls into crates/sandiq-mobile. They block (key derivation, network), so
/// they run on a queue of their own.
enum Core {
    private static let queue = DispatchQueue(label: "app.sandiq.core", qos: .userInitiated, attributes: .concurrent)

    /// The folder the app and the AutoFill extension share.
    static var home: URL {
        let fm = FileManager.default
        let base = fm.containerURL(forSecurityApplicationGroupIdentifier: "group.app.sandiq")
            ?? fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("Vault", isDirectory: true)
    }

    static func call<T: Decodable>(_ method: String, _ args: [String: Any] = [:], as type: T.Type = T.self) async throws -> T {
        try await call(method, json: JSONSerialization.data(withJSONObject: args))
    }

    static func call<T: Decodable>(_ method: String, json: Data) async throws -> T {
        try await withCheckedThrowingContinuation { done in
            queue.async {
                done.resume(with: Result { try finish(method, json) })
            }
        }
    }

    static func run(_ method: String, _ args: [String: Any] = [:]) async throws {
        let _: Nothing = try await call(method, args)
    }

    /// iOS kills an app it suspends while a file lock is held: ask for the time
    /// to finish.
    private static func finish<T: Decodable>(_ method: String, _ json: Data) throws -> T {
        let done = DispatchSemaphore(value: 0)
        ProcessInfo.processInfo.performExpiringActivity(withReason: "sandiq.\(method)") { expired in
            if !expired { done.wait() }
        }
        defer { done.signal() }
        guard let raw = sandiq_call(method, String(decoding: json, as: UTF8.self)) else {
            throw CoreError(text: "Нет ответа ядра", kind: "other")
        }
        defer { sandiq_free(raw) }
        let answer = try JSONDecoder().decode(Answer<T>.self, from: Data(bytes: raw, count: strlen(raw)))
        if let error = answer.error {
            throw CoreError(text: error, kind: answer.kind ?? "other")
        }
        if let ok = answer.ok { return ok }
        if let nothing = Nothing() as? T { return nothing }
        throw CoreError(text: "Пустой ответ ядра", kind: "other")
    }
}

// MARK: - What the core answers

struct VaultState: Decodable {
    var initialized = false
    var unlocked = false
    var signed_in = false
    var repo: String?
    var status: String?
}

struct Entry: Decodable, Identifiable, Hashable {
    let id: String
    let title: String
    let username: String
    let urls: [String]
    let has_password: Bool
    let has_otp: Bool
    let has_passkey: Bool
    let in_trash: Bool

    var name: String { title.isEmpty ? (site ?? "Без названия") : title }
    var site: String? {
        guard let first = urls.first else { return nil }
        let url = URL(string: first.contains("://") ? first : "https://\(first)")
        return url?.host()?.replacingOccurrences(of: "^www\\.", with: "", options: .regularExpression)
    }
}

struct Field: Codable, Hashable {
    var name: String
    var value: String
    var protected: Bool
}

struct EntryData: Codable, Hashable {
    var title = ""
    var username = ""
    var password = ""
    var urls: [String] = []
    var notes = ""
    var tags: [String] = []
    var fields: [Field] = []
    var otp = ""
}

struct EntryDetail: Decodable {
    struct Passkey: Decodable {
        let relying_party: String
        let username: String
    }
    let summary: Entry
    let data: EntryData
    let passkey: Passkey?
}

struct Code: Decodable {
    let code: String
    let remaining: Double
    let period: Double
}

struct SyncAnswer: Decodable {
    struct Outcome: Decodable { let result: String }
    let outcome: Outcome
    let warnings: [String]
}

extension Data {
    var base64url: String {
        base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    init?(base64url s: String) {
        var t = s.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while t.count % 4 != 0 { t += "=" }
        self.init(base64Encoded: t)
    }
}
