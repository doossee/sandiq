#if DEBUG
import AuthenticationServices

/// A vault with made-up records for the simulator: `--demo`.
enum Demo {
    static let password = "plum raven tiger ocean lamp"

    static func prepare() async throws -> VaultState {
        if #available(iOS 26.0, *) {
            // without this line in Info.plist other managers do not offer Sandiq
            let declared = Bundle.main.object(forInfoDictionaryKey: "NSUserActivityTypes") as? [String] ?? []
            NSLog("SANDIQ transfer activity %@ declared %d", ASCredentialExchangeActivity, declared.contains(ASCredentialExchangeActivity) ? 1 : 0)
        }
        try? FileManager.default.removeItem(at: Core.home)
        let _: VaultState = try await Core.call("open", ["home": Core.home.path, "device": "Simulator"])
        let state: VaultState = try await Core.call("create", ["password": password])
        let records: [[String: Any]] = [
            ["title": "GitHub", "username": "demo@example.com", "password": "demo-git-1", "urls": ["https://github.com"], "otp": "JBSWY3DPEHPK3PXP"],
            ["title": "Почта", "username": "demo@example.com", "password": "demo-mail-2", "urls": ["https://mail.example.com"], "notes": "Запасная почта: demo2@example.com"],
            ["title": "Local", "username": "local-user", "password": "demo-local-3", "urls": ["http://localhost:8765"]],
            ["title": "Банк", "username": "+7 900 000-00-00", "password": "demo-bank-4", "urls": ["https://bank.example.org"]],
        ]
        for r in records { try await Core.run("save", ["data": r]) }
        try await Core.run("passkey_register", ["relying_party": "example.com", "username": "demo@example.com", "user_handle": Data("demo".utf8).base64url])
        return state
    }
}
#endif
