import AuthenticationServices
import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var quick = QuickUnlock.isOn
    @State private var autofill: Bool?
    @State private var help = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Синхронизация") {
                    if let repo = model.state.repo {
                        LabeledContent("GitHub", value: repo)
                        if let s = model.state.status { Text(s).foregroundStyle(.secondary) }
                        Button { Task { await model.sync(loud: true) } } label: {
                            HStack { Text("Синхронизировать сейчас"); if model.syncing { Spacer(); ProgressView() } }
                        }
                        .disabled(model.syncing)
                    } else {
                        Text("Не настроена").foregroundStyle(.secondary)
                    }
                }
                Section {
                    if autofill == true {
                        Label("Включено", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                    } else if autofill == nil {
                        ProgressView()
                    } else {
                        Button("Включить автозаполнение") { Task { await enableAutofill() } }
                    }
                } header: {
                    Text("Автозаполнение")
                } footer: {
                    Text("Sandiq сам подставит пароли, коды 2FA и passkey в Safari и приложениях. Чтобы iPhone предлагал только Sandiq, выключите «Пароли» в Настройки › Основные › Автозаполнение и пароли.")
                }
                Section {
                    if #available(iOS 26.0, *) {
                        Text("1. Откройте приложение «Пароли».\n2. Нажмите «…» и выберите экспорт данных в другое приложение.\n3. Выберите Sandiq.")
                    } else {
                        Text("Нужна iOS 26 или новее. На этой версии перенесите пароли на Mac: Sandiq › Настройки › Импорт.")
                    }
                } header: {
                    Text("Перенос из Apple Passwords")
                } footer: {
                    Text("Перенесутся пароли, коды 2FA, заметки и passkey. В Apple Passwords они тоже останутся.")
                }
                Section("Безопасность") {
                    if QuickUnlock.available {
                        Toggle("Открывать по \(QuickUnlock.name)", isOn: Binding(get: { quick }, set: setQuick))
                    }
                    Button("Заблокировать сейчас") { Task { await model.lock() } }
                }
                Section { NavigationLink("Корзина") { TrashView() } }
            }
            .navigationTitle("Настройки")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Готово") { dismiss() } } }
            .task { await checkAutofill() }
            .alert("Включите Sandiq в настройках", isPresented: $help) {
                Button("Открыть настройки") { Task { try? await ASSettingsHelper.openCredentialProviderAppSettings() } }
                Button("Отмена", role: .cancel) {}
            } message: {
                Text("Настройки › Основные › Автозаполнение и пароли › Sandiq")
            }
        }
    }

    private func checkAutofill() async {
        autofill = await withCheckedContinuation { done in
            ASCredentialIdentityStore.shared.getState { done.resume(returning: $0.isEnabled) }
        }
    }

    private func enableAutofill() async {
        if #available(iOS 18.0, *) {
            let on = await withCheckedContinuation { done in
                ASSettingsHelper.requestToTurnOnCredentialProviderExtension { done.resume(returning: $0) }
            }
            if !on { help = true }
        } else {
            help = true
        }
        await checkAutofill()
        await Suggestions.update()
    }

    private func setQuick(_ on: Bool) {
        guard on else {
            QuickUnlock.remove()
            quick = false
            return
        }
        Task {
            do { try await model.enableQuickUnlock() } catch { model.error = error.localizedDescription }
            quick = QuickUnlock.isOn
        }
    }
}

private struct TrashView: View {
    @EnvironmentObject private var model: Model
    @State private var entries: [Entry]?

    var body: some View {
        List(entries ?? []) { e in
            HStack {
                EntryRow(entry: e)
                Button("Вернуть") {
                    Task {
                        await model.change { try await Core.run("restore", ["id": e.id]) }
                        await load()
                    }
                }
                .buttonStyle(.bordered)
            }
        }
        .overlay { if entries?.isEmpty == true { ContentUnavailableView("Корзина пуста", systemImage: "trash") } }
        .navigationTitle("Корзина")
        .task { await load() }
    }

    private func load() async {
        entries = (try? await Core.call("entries", ["trash": true])) ?? []
    }
}
