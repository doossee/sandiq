import AuthenticationServices
import SwiftUI

/// Takes the records Apple Passwords (or another manager) hands over.
struct TransferView: View {
    let token: UUID

    private struct Report: Decodable {
        let added: Int, duplicates: Int, changed: Int, passkeys: Int, unsupported_passkeys: Int
    }

    @EnvironmentObject private var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var report: Report?
    @State private var skipped = 0
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Group {
                if let failure {
                    ContentUnavailableView("Перенос не удался", systemImage: "exclamationmark.triangle", description: Text(failure))
                } else if let r = report {
                    List {
                        Section {
                            LabeledContent("Новых записей", value: "\(r.added)")
                            LabeledContent("Passkey", value: "\(r.passkeys)")
                            if r.changed > 0 { LabeledContent("Отличались от ваших", value: "\(r.changed)") }
                            if r.duplicates > 0 { LabeledContent("Уже были", value: "\(r.duplicates)") }
                        }
                        if skipped + r.unsupported_passkeys > 0 {
                            Section {
                                if r.unsupported_passkeys > 0 { LabeledContent("Passkey другого вида", value: "\(r.unsupported_passkeys)") }
                                if skipped > 0 { LabeledContent("Другие данные", value: "\(skipped)") }
                            } header: {
                                Text("Не перенеслось")
                            } footer: {
                                Text("Например, карты и пароли Wi-Fi. Они остались в прежнем приложении: не удаляйте их оттуда.")
                            }
                        }
                    }
                } else {
                    ProgressView("Переношу")
                }
            }
            .navigationTitle(report == nil ? "Перенос" : "Готово")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if report != nil || failure != nil {
                    ToolbarItem(placement: .confirmationAction) { Button("Закрыть") { dismiss() } }
                }
            }
        }
        .interactiveDismissDisabled(report == nil && failure == nil)
        .task {
            guard #available(iOS 26.0, *) else { return }
            do {
                let data = try await ASCredentialImportManager().importCredentials(token: token)
                let (items, skipped) = Transfer.items(from: data)
                let r: Report = try await Core.call("import", json: JSONEncoder().encode(items))
                self.skipped = skipped
                report = r
                await model.refresh()
                Task { await model.sync() }
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}

@available(iOS 26.0, *)
enum Transfer {
    struct Item: Encodable {
        struct Passkey: Encodable {
            let credential_id: String, relying_party: String, username: String, user_handle: String, key: String
        }
        var title = "", username = "", password = "", notes = "", otp = ""
        var urls: [String] = [], tags: [String] = [], group: [String] = []
        var passkeys: [Passkey] = []
    }

    /// The records, and how many pieces have no place in the vault.
    static func items(from data: ASExportedCredentialData) -> ([Item], Int) {
        var skipped = 0
        var out: [Item] = []
        for item in data.accounts.flatMap(\.items) {
            var r = Item()
            r.title = item.title
            r.urls = item.scope?.urls.map(\.absoluteString) ?? []
            r.tags = item.tags
            var notes: [String] = []
            for credential in item.credentials {
                switch credential {
                case .basicAuthentication(let c):
                    r.username = c.userName?.value ?? r.username
                    r.password = c.password?.value ?? r.password
                case .passkey(let p):
                    r.passkeys.append(.init(
                        credential_id: p.credentialID.base64url, relying_party: p.relyingPartyIdentifier, username: p.userName,
                        user_handle: p.userHandle.base64url, key: p.key.base64url))
                case .totp(let t):
                    r.otp = uri(t, title: item.title)
                case .note(let n):
                    notes.append(n.content.value)
                default:
                    skipped += 1
                }
            }
            r.notes = notes.filter { !$0.isEmpty }.joined(separator: "\n\n")
            out.append(r)
        }
        return (out, skipped)
    }

    private static func uri(_ t: ASImportableCredential.TOTP, title: String) -> String {
        let algorithm = switch t.algorithm {
        case .sha256: "SHA256"
        case .sha512: "SHA512"
        default: "SHA1"
        }
        var c = URLComponents()
        c.scheme = "otpauth"
        c.host = "totp"
        c.path = "/" + (t.userName ?? title)
        c.queryItems = [
            .init(name: "secret", value: base32(t.secret)), .init(name: "issuer", value: t.issuer ?? title),
            .init(name: "algorithm", value: algorithm), .init(name: "digits", value: "\(t.digits)"), .init(name: "period", value: "\(t.period)"),
        ]
        return c.string ?? base32(t.secret)
    }

    private static func base32(_ data: Data) -> String {
        let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567")
        var out = "", buffer = 0, bits = 0
        for byte in data {
            buffer = (buffer << 8 | Int(byte)) & 0xffff
            bits += 8
            while bits >= 5 {
                bits -= 5
                out.append(alphabet[buffer >> bits & 31])
            }
        }
        if bits > 0 { out.append(alphabet[buffer << (5 - bits) & 31]) }
        return out
    }
}
