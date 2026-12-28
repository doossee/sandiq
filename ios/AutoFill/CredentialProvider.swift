import AuthenticationServices
import SwiftUI

/// What iOS opens when a password, a code or a passkey is needed in an app or
/// on a site.
final class CredentialProvider: ASCredentialProviderViewController {
    // MARK: a list to choose from

    override func prepareCredentialList(for services: [ASCredentialServiceIdentifier]) {
        unlocked { self.choose(services.map(\.identifier), passkeys: nil, codes: false) }
    }

    override func prepareCredentialList(for services: [ASCredentialServiceIdentifier], requestParameters: ASPasskeyCredentialRequestParameters) {
        unlocked { self.choose(services.map(\.identifier), passkeys: requestParameters, codes: false) }
    }

    @available(iOS 18.0, *)
    override func prepareOneTimeCodeCredentialList(for services: [ASCredentialServiceIdentifier]) {
        unlocked { self.choose(services.map(\.identifier), passkeys: nil, codes: true) }
    }

    // MARK: a suggestion tapped above the keyboard

    override func provideCredentialWithoutUserInteraction(for request: any ASCredentialRequest) {
        // every fill needs the face, the finger or the master password
        fail(.userInteractionRequired)
    }

    override func prepareInterfaceToProvideCredential(for request: any ASCredentialRequest) {
        unlocked {
            let id = request.credentialIdentity.recordIdentifier ?? ""
            Task {
                switch request.type {
                case .password:
                    await self.fillPassword(id)
                case .passkeyAssertion:
                    if let r = request as? ASPasskeyCredentialRequest, let who = r.credentialIdentity as? ASPasskeyCredentialIdentity {
                        await self.signIn(site: who.relyingPartyIdentifier, credential: who.credentialID.base64url, hash: r.clientDataHash)
                    } else {
                        self.fail(.failed)
                    }
                case .oneTimeCode:
                    if #available(iOS 18.0, *) { await self.fillCode(id) }
                default:
                    self.fail(.failed)
                }
            }
        }
    }

    // MARK: new passkeys and passwords

    override func prepareInterface(forPasskeyRegistration request: any ASCredentialRequest) {
        guard let r = request as? ASPasskeyCredentialRequest, let who = r.credentialIdentity as? ASPasskeyCredentialIdentity,
              r.supportedAlgorithms.contains(.ES256)
        else { return fail(.failed) }
        unlocked(title: "Новый passkey для \(who.relyingPartyIdentifier)") {
            Task {
                struct Made: Decodable { let credential_id: String, attestation: String }
                do {
                    let made: Made = try await Core.call("passkey_register", [
                        "relying_party": who.relyingPartyIdentifier, "username": who.userName, "user_handle": who.userHandle.base64url,
                    ])
                    guard let id = Data(base64url: made.credential_id), let attestation = Data(base64url: made.attestation) else {
                        return self.fail(.failed)
                    }
                    await Suggestions.update()
                    await self.extensionContext.completeRegistrationRequest(using: ASPasskeyRegistrationCredential(
                        relyingParty: who.relyingPartyIdentifier, clientDataHash: r.clientDataHash, credentialID: id, attestationObject: attestation))
                } catch {
                    self.show(error)
                }
            }
        }
    }

    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        fail(.userInteractionRequired)
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for request: ASSavePasswordRequest) {
        unlocked(title: "Сохранить пароль в Sandiq?") {
            Task {
                do {
                    try await Core.run("save_login", [
                        "service": request.serviceIdentifier.identifier, "title": request.title ?? "",
                        "username": request.credential.user, "password": request.credential.password,
                    ])
                    await Suggestions.update()
                    await self.extensionContext.completeSavePasswordRequest()
                } catch {
                    self.show(error)
                }
            }
        }
    }

    @available(iOS 26.2, *)
    override func performWithoutUserInteraction(generatePasswordsRequest: ASGeneratePasswordsRequest) {
        Task {
            guard let password: String = try? await Core.call("generate") else { return self.fail(.failed) }
            await self.extensionContext.completeGeneratePasswordRequest(results: [ASGeneratedPassword(kind: .strong, value: password)])
        }
    }

    override func prepareInterfaceForExtensionConfiguration() {
        unlocked(title: "Включить автозаполнение Sandiq") {
            Task {
                await Suggestions.update()
                self.extensionContext.completeExtensionConfigurationRequest()
            }
        }
    }

    // MARK: answers

    private func fillPassword(_ id: String) async {
        do {
            let e: EntryDetail = try await Core.call("entry", ["id": id])
            await extensionContext.completeRequest(withSelectedCredential: ASPasswordCredential(user: e.data.username, password: e.data.password))
        } catch {
            fail(.credentialIdentityNotFound)
        }
    }

    @available(iOS 18.0, *)
    private func fillCode(_ id: String) async {
        do {
            let c: Code = try await Core.call("code", ["id": id])
            await extensionContext.completeOneTimeCodeRequest(using: ASOneTimeCodeCredential(code: c.code))
        } catch {
            fail(.credentialIdentityNotFound)
        }
    }

    private func signIn(site: String, credential: String, hash: Data) async {
        struct Signed: Decodable { let user_handle: String, authenticator_data: String, signature: String }
        do {
            let s: Signed = try await Core.call("passkey_assert", [
                "relying_party": site, "credential_id": credential, "client_data_hash": hash.base64url,
            ])
            guard let user = Data(base64url: s.user_handle), let auth = Data(base64url: s.authenticator_data),
                  let signature = Data(base64url: s.signature), let id = Data(base64url: credential)
            else { return fail(.failed) }
            await extensionContext.completeAssertionRequest(using: ASPasskeyAssertionCredential(
                userHandle: user, relyingParty: site, signature: signature, clientDataHash: hash, authenticatorData: auth, credentialID: id))
        } catch {
            fail(.credentialIdentityNotFound)
        }
    }

    private func fail(_ code: ASExtensionError.Code) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: code.rawValue))
    }

    // MARK: screens

    /// Opens the vault, then goes on. iOS may keep this process between
    /// requests: lock first, so that each one asks again.
    private func unlocked(title: String = "Sandiq", then next: @escaping () -> Void) {
        Task {
            let state: VaultState? = try? await Core.call("open", ["home": Core.home.path])
            guard state?.initialized == true else {
                return present(ContentUnavailableView(
                    "База ещё не подключена", systemImage: "lock.iphone", description: Text("Откройте приложение Sandiq и подключите базу.")))
            }
            try? await Core.run("lock")
            present(UnlockView(title: title) { next() })
        }
    }

    private func choose(_ services: [String], passkeys: ASPasskeyCredentialRequestParameters?, codes: Bool) {
        present(ChooseView(services: services, site: passkeys?.relyingPartyIdentifier, allowed: passkeys?.allowedCredentials ?? [], codes: codes) { pick in
            Task {
                switch pick {
                case .entry(let e):
                    if codes {
                        if #available(iOS 18.0, *) { await self.fillCode(e.id) }
                    } else {
                        await self.fillPassword(e.id)
                    }
                case .passkey(let credential):
                    if let p = passkeys { await self.signIn(site: p.relyingPartyIdentifier, credential: credential, hash: p.clientDataHash) }
                }
            }
        })
    }

    private func show(_ error: Error) {
        present(ContentUnavailableView("Не получилось", systemImage: "exclamationmark.triangle", description: Text(error.localizedDescription)))
    }

    private func present(_ content: some View) {
        children.forEach { $0.view.removeFromSuperview(); $0.removeFromParent() }
        let host = UIHostingController(rootView: NavigationStack {
            content.toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Отмена") { [weak self] in self?.fail(.userCanceled) } }
            }
        })
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }
}

private struct ChooseView: View {
    enum Pick { case entry(Entry), passkey(String) }
    struct Passkey: Decodable, Identifiable {
        let id: String, username: String, credential_id: String
    }

    let services: [String]
    let site: String?
    let allowed: [Data]
    let codes: Bool
    let onPick: (Pick) -> Void

    @State private var fitting: [Entry] = []
    @State private var others: [Entry] = []
    @State private var passkeys: [Passkey] = []
    @State private var query = ""

    var body: some View {
        List {
            if query.isEmpty {
                if !passkeys.isEmpty {
                    Section("Passkey") {
                        ForEach(passkeys) { p in
                            Button { onPick(.passkey(p.credential_id)) } label: {
                                Label(p.username.isEmpty ? site ?? "" : p.username, systemImage: "person.badge.key")
                            }
                        }
                    }
                }
                if !fitting.isEmpty { Section("Для этого сайта") { rows(fitting) } }
            }
            Section(query.isEmpty ? "Все" : "Найдено") { rows(others) }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Поиск")
        .navigationTitle(codes ? "Код 2FA" : "Пароли")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            fitting = usable((try? await Core.call("match", ["services": services])) ?? [])
            if let site {
                let ids = Set(allowed.map(\.base64url))
                let found: [Passkey] = (try? await Core.call("passkeys", ["services": [site]])) ?? []
                passkeys = found.filter { ids.isEmpty || ids.contains($0.credential_id) }
            }
        }
        .task(id: query) {
            let found: [Entry] = (try? await Core.call("entries", ["query": query])) ?? []
            if !Task.isCancelled { others = usable(found) }
        }
    }

    private func usable(_ list: [Entry]) -> [Entry] {
        list.filter { codes ? $0.has_otp : $0.has_password }
    }

    private func rows(_ list: [Entry]) -> some View {
        ForEach(list) { e in
            Button { onPick(.entry(e)) } label: { EntryRow(entry: e) }.tint(.primary)
        }
    }
}
