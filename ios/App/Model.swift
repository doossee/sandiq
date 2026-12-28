import SwiftUI

@MainActor
final class Model: ObservableObject {
    enum Stage { case loading, connect, locked, open }

    @Published private(set) var stage = Stage.loading
    @Published private(set) var state = VaultState()
    @Published private(set) var entries: [Entry] = []
    @Published private(set) var syncing = false
    @Published var query = "" { didSet { Task { await reload() } } }
    @Published var error: String?
    /// The master password was changed on another device.
    @Published var askNewPassword = false
    /// Records another password manager offers, kept until the vault is open.
    @Published var transfer: UUID?

    private var leftAt: Date?
    private static let lockAfter: TimeInterval = 5 * 60

    func start() async {
        guard stage == .loading else { return }
        do {
            #if DEBUG
            if CommandLine.arguments.contains("--fresh") { Demo.erase() }
            if CommandLine.arguments.contains("--demo") {
                state = try await Demo.prepare()
                return await opened()
            }
            #endif
            state = try await Core.call("open", ["home": Core.home.path, "device": "iPhone"])
            stage = !state.initialized ? .connect : state.unlocked ? .open : .locked
        } catch {
            self.error = error.localizedDescription
            stage = .connect
        }
    }

    /// The vault has just been opened or connected.
    func opened() async {
        await refresh()
        stage = .open
        await Suggestions.update()
        await sync()
    }

    func refresh() async {
        if let s: VaultState = try? await Core.call("state") { state = s }
        await reload()
    }

    func reload() async {
        let q = query
        let found: [Entry]? = try? await Core.call("entries", ["query": q])
        if q == query, let found { entries = found }
    }

    func sync(password: String? = nil, loud: Bool = false) async {
        guard !syncing, stage == .open else { return }
        syncing = true
        defer { syncing = false }
        do {
            let args: [String: Any] = password.map { ["password": $0] } ?? [:]
            let r: SyncAnswer = try await Core.call("sync", args)
            if password != nil, QuickUnlock.isOn { try await enableQuickUnlock() }
            if !r.warnings.isEmpty { error = r.warnings.joined(separator: "\n") }
        } catch let e as CoreError {
            if e.kind == "remote_password" {
                askNewPassword = true
            } else if loud || password != nil {
                error = e.text
            }
        } catch let e {
            error = e.localizedDescription
        }
        await refresh()
        await Suggestions.update()
    }

    /// Runs a change, shows it, then sends it. False: it failed.
    @discardableResult
    func change(_ work: () async throws -> Void) async -> Bool {
        do {
            try await work()
        } catch {
            self.error = error.localizedDescription
            return false
        }
        await refresh()
        Task { await sync() }
        return true
    }

    func enableQuickUnlock() async throws {
        let key: String = try await Core.call("key")
        try QuickUnlock.save(key)
    }

    func lock() async {
        try? await Core.run("lock")
        entries = []
        if !query.isEmpty { query = "" }
        stage = .locked
    }

    func phaseChanged(_ phase: ScenePhase) {
        switch phase {
        case .background:
            leftAt = .now
        case .active:
            defer { leftAt = nil }
            guard stage == .open, let leftAt else { return }
            if Date.now.timeIntervalSince(leftAt) > Self.lockAfter {
                Task { await lock() }
            } else {
                Task { await sync() }
            }
        default:
            break
        }
    }
}

/// Passwords and codes leave the clipboard after a minute and are not sent to
/// the person's other devices.
enum Clipboard {
    static func copy(_ s: String) {
        UIPasteboard.general.setItems([["public.utf8-plain-text": s]], options: [.localOnly: true, .expirationDate: Date.now.addingTimeInterval(60)])
        UINotificationFeedbackGenerator().notificationOccurred(.success)
    }
}
