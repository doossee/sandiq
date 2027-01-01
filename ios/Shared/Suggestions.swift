import AuthenticationServices

/// What iOS offers above the keyboard: logins, sites and passkey names, never
/// the passwords themselves. iOS keeps this list on the phone.
enum Suggestions {
    private struct Identity: Decodable {
        struct Passkey: Decodable {
            let relying_party: String
            let username: String
            let credential_id: String
            let user_handle: String
        }
        let id: String
        let title: String
        let username: String
        let hosts: [String]
        let password: Bool
        let otp: Bool
        let passkey: Passkey?
    }

    static func update() async {
        let store = ASCredentialIdentityStore.shared
        let enabled = await withCheckedContinuation { done in
            store.getState { done.resume(returning: $0.isEnabled) }
        }
        guard enabled, let found: [Identity] = try? await Core.call("identities") else { return }
        var all: [any ASCredentialIdentity] = []
        for i in found {
            for host in Set(i.hosts) {
                let service = ASCredentialServiceIdentifier(identifier: host, type: .domain)
                if i.password {
                    all.append(ASPasswordCredentialIdentity(serviceIdentifier: service, user: i.username, recordIdentifier: i.id))
                }
                if i.otp, #available(iOS 18.0, *) {
                    all.append(ASOneTimeCodeCredentialIdentity(
                        serviceIdentifier: service, label: i.username.isEmpty ? i.title : i.username, recordIdentifier: i.id))
                }
            }
            if let p = i.passkey, let cred = Data(base64url: p.credential_id), let user = Data(base64url: p.user_handle) {
                all.append(ASPasskeyCredentialIdentity(
                    relyingPartyIdentifier: p.relying_party, userName: p.username, credentialID: cred, userHandle: user, recordIdentifier: i.id))
            }
        }
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            store.replaceCredentialIdentities(all) { _, _ in done.resume() }
        }
    }

    static func clear() {
        ASCredentialIdentityStore.shared.removeAllCredentialIdentities(nil)
    }
}
