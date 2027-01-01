import SwiftUI

struct ListView: View {
    @EnvironmentObject private var model: Model
    @State private var adding = false
    @State private var settings = false
    @State private var selected: Entry.ID?
    @State private var deleting: Entry?
    @State private var newPassword = ""

    var body: some View {
        NavigationSplitView {
            List(model.entries, selection: $selected) { e in
                EntryRow(entry: e)
                    .swipeActions {
                        Button("Удалить", systemImage: "trash") { deleting = e }.tint(.red)
                    }
            }
            .overlay {
                if model.entries.isEmpty {
                    if model.query.isEmpty {
                        ContentUnavailableView {
                            Label("Пока пусто", systemImage: "key")
                        } description: {
                            Text("Добавьте первый пароль или перенесите всё из Apple Passwords.")
                        } actions: {
                            Button("Перенести из Apple Passwords") { settings = true }
                        }
                    } else {
                        ContentUnavailableView.search(text: model.query)
                    }
                }
            }
            .navigationTitle("Пароли")
            .searchable(text: $model.query, prompt: "Поиск")
            .refreshable { await model.sync(loud: true) }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Настройки", systemImage: "gearshape") { settings = true }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Добавить", systemImage: "plus") { adding = true }
                }
            }
        } detail: {
            if let selected { NavigationStack { EntryView(id: selected) { self.selected = nil }.id(selected) } } else { Text("Выберите запись").foregroundStyle(.secondary) }
        }
        .sheet(isPresented: $adding) { EditView(id: nil, data: EntryData()) }
        .sheet(isPresented: $settings) { SettingsView() }
        .sheet(item: Binding(get: { model.transfer.map(Transfer.init) }, set: { model.transfer = $0?.id })) { TransferView(token: $0.id) }
        .onChange(of: model.transfer) { _, token in
            // one sheet at a time
            if token != nil { adding = false; settings = false }
        }
        .confirmationDialog("Удалить «\(deleting?.name ?? "")»?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { e in
            Button("В корзину", role: .destructive) {
                if selected == e.id { selected = nil }
                Task { await model.change { try await Core.run("delete", ["id": e.id]) } }
            }
        }
        .alert("Не получилось", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button("Понятно") {}
        } message: {
            Text(model.error ?? "")
        }
        .alert("Мастер-пароль сменился", isPresented: $model.askNewPassword) {
            SecureField("Новый мастер-пароль", text: $newPassword)
            Button("Отмена", role: .cancel) { newPassword = "" }
            Button("Продолжить") {
                let p = newPassword
                newPassword = ""
                Task { await model.sync(password: p) }
            }
        } message: {
            Text("Его сменили на другом устройстве. Введите новый, чтобы синхронизация продолжилась.")
        }
    }

    private struct Transfer: Identifiable { let id: UUID }
}
