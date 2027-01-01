import SafariServices
import SwiftUI

/// First start: GitHub, the repository with the vault, the master password.
struct ConnectView: View {
    private struct Login: Codable {
        let device_code: String, user_code: String, verification_uri: String
        let expires_in: Int, interval: Int
        let install_url: String?
    }

    @EnvironmentObject private var model: Model
    @State private var login: Login?
    @State private var showSite = false
    @State private var installURL: URL?
    @State private var signedIn = false
    @State private var repos: [String]?
    @State private var repo = ""
    @State private var password = ""
    @State private var quick = QuickUnlock.available
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                if signedIn { vault } else { github }
                if let error = error ?? model.error { Section { Text(error).foregroundStyle(.red) } }
            }
            .navigationTitle("Подключить базу")
            .sheet(isPresented: $showSite) {
                if let url = login.flatMap({ URL(string: $0.verification_uri) }) { SafariView(url: url).ignoresSafeArea() }
            }
        }
        .task {
            if model.state.signed_in {
                signedIn = true
                await loadRepos()
            }
        }
    }

    @ViewBuilder private var github: some View {
        if let login {
            Section {
                HStack {
                    Text(login.user_code).font(.title.monospaced().bold())
                    Spacer()
                    Button("Копировать") { UIPasteboard.general.string = login.user_code }
                }
                Button("Открыть GitHub") {
                    UIPasteboard.general.string = login.user_code
                    showSite = true
                }
            } footer: {
                Text("Введите этот код на странице GitHub. Он уже скопирован, его можно вставить.")
            }
            Section { HStack(spacing: 10) { ProgressView(); Text("Жду подтверждения") } }
        } else {
            Section {
                Button { Task { await signIn() } } label: {
                    HStack { Text("Войти через GitHub"); if busy { Spacer(); ProgressView() } }
                }
                .disabled(busy)
            } footer: {
                Text("База хранится зашифрованной в вашем репозитории GitHub, в том же, что и на компьютере.")
            }
        }
    }

    @ViewBuilder private var vault: some View {
        Section {
            if let repos {
                if repos.isEmpty {
                    Text("Sandiq не видит ни одного закрытого репозитория.")
                    if let installURL { Link("Дать доступ к репозиторию", destination: installURL) }
                    Button("Проверить ещё раз") { Task { await loadRepos() } }
                } else {
                    Picker("Репозиторий", selection: $repo) { ForEach(repos, id: \.self) { Text($0).tag($0) } }
                }
            } else {
                HStack(spacing: 10) { ProgressView(); Text("Ищу репозитории") }
            }
        }
        Section {
            SecureField("Мастер-пароль", text: $password).textContentType(.password)
            if QuickUnlock.available { Toggle("Открывать по \(QuickUnlock.name)", isOn: $quick) }
        } footer: {
            Text("Тот же мастер-пароль, что на компьютере. Он не покидает этот телефон.")
        }
        Section {
            Button { Task { await connect() } } label: {
                HStack { Text("Подключить"); if busy { Spacer(); ProgressView() } }
            }
            .disabled(busy || repo.isEmpty || password.isEmpty)
        }
    }

    private func signIn() async {
        busy = true
        error = nil
        do {
            let l: Login = try await Core.call("login_start")
            login = l
            busy = false
            installURL = l.install_url.flatMap(URL.init)
            let json = try JSONEncoder().encode(l)
            let deadline = Date.now.addingTimeInterval(Double(l.expires_in))
            while true {
                do {
                    let _: Nothing = try await Core.call("login_wait", json: json)
                    break
                } catch let e as CoreError where e.kind == "offline" && Date.now < deadline {
                    // iOS cut the connection while another app was in front
                    try await Task.sleep(for: .seconds(l.interval))
                }
            }
            showSite = false
            login = nil
            signedIn = true
            await loadRepos()
        } catch {
            busy = false
            showSite = false
            login = nil
            self.error = error.localizedDescription
        }
    }

    private func loadRepos() async {
        repos = nil
        error = nil
        do {
            let found: [String] = try await Core.call("repos")
            repos = found
            repo = found.first { $0.lowercased().contains("vault") || $0.lowercased().contains("sandiq") } ?? found.first ?? ""
        } catch let e as CoreError where e.kind == "github" {
            signedIn = false
            error = e.text
        } catch {
            repos = []
            self.error = error.localizedDescription
        }
    }

    private func connect() async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            try await Core.run("connect", ["repo": repo, "password": password])
            password = ""
            if quick {
                do { try await model.enableQuickUnlock() } catch { model.error = error.localizedDescription }
            }
            await model.opened()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct SafariView: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> SFSafariViewController { SFSafariViewController(url: url) }
    func updateUIViewController(_ c: SFSafariViewController, context: Context) {}
}
