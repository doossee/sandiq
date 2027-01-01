import SwiftUI

struct EntryView: View {
    let id: String
    let onDelete: () -> Void

    @EnvironmentObject private var model: Model
    @State private var entry: EntryDetail?
    @State private var shown = false
    @State private var editing = false
    @State private var deleting = false
    @State private var copied: String?

    var body: some View {
        List {
            if let entry {
                Section {
                    HStack(spacing: 14) {
                        Monogram(entry: entry.summary, size: 52)
                        VStack(alignment: .leading) {
                            Text(entry.summary.name).font(.title3.bold())
                            if let site = entry.summary.site { Text(site).foregroundStyle(.secondary) }
                        }
                    }
                }
                Section {
                    if !entry.data.username.isEmpty { row("Логин", entry.data.username) }
                    if !entry.data.password.isEmpty {
                        HStack {
                            row("Пароль", entry.data.password, hidden: !shown)
                            Button(shown ? "Скрыть пароль" : "Показать пароль", systemImage: shown ? "eye.slash" : "eye") { shown.toggle() }
                                .labelStyle(.iconOnly)
                                .buttonStyle(.borderless)
                        }
                    }
                    if !entry.data.otp.isEmpty { CodeRow(id: id) { copy("Код 2FA", $0) } }
                    if let p = entry.passkey {
                        LabeledContent("Passkey", value: p.username.isEmpty ? p.relying_party : p.username)
                    }
                } footer: {
                    Text(copied.map { "\($0): скопировано на минуту" } ?? "Нажмите на строку, чтобы скопировать.")
                }
                if !entry.data.urls.isEmpty {
                    Section("Сайты") {
                        ForEach(entry.data.urls, id: \.self) { u in
                            if let url = URL(string: u.contains("://") ? u : "https://\(u)"), url.scheme?.hasPrefix("http") == true {
                                Link(u, destination: url).lineLimit(1)
                            } else {
                                Text(u).lineLimit(1)
                            }
                        }
                    }
                }
                if !entry.data.fields.isEmpty {
                    Section("Поля") {
                        ForEach(entry.data.fields, id: \.name) { f in row(f.name, f.value, hidden: f.protected && !shown) }
                    }
                }
                if !entry.data.notes.isEmpty {
                    Section("Заметки") { Text(entry.data.notes).textSelection(.enabled) }
                }
                Section { Button("Удалить", role: .destructive) { deleting = true } }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { Button("Изменить") { editing = true }.disabled(entry == nil) }
        .sheet(isPresented: $editing) {
            if let entry { EditView(id: id, data: entry.data) }
        }
        .confirmationDialog("Удалить запись?", isPresented: $deleting, titleVisibility: .visible) {
            Button("В корзину", role: .destructive) {
                Task { if await model.change({ try await Core.run("delete", ["id": id]) }) { onDelete() } }
            }
        }
        // a save or a sync refreshes the list: read the record again then
        .task(id: model.entries) { entry = (try? await Core.call("entry", ["id": id])) ?? entry }
    }

    private func row(_ name: String, _ value: String, hidden: Bool = false) -> some View {
        Button { copy(name, value) } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.caption).foregroundStyle(.secondary)
                Text(hidden ? "••••••••••" : value).font(name == "Пароль" ? .body.monospaced() : .body).foregroundStyle(.primary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .tint(.primary)
        .accessibilityLabel(hidden ? "\(name), скрыто" : "\(name), \(value)")
        .accessibilityHint("Скопировать")
    }

    private func copy(_ name: String, _ value: String) {
        Clipboard.copy(value)
        copied = name
    }
}

private struct CodeRow: View {
    let id: String
    let onCopy: (String) -> Void
    @State private var code: Code?

    var body: some View {
        Button { if let code { onCopy(code.code) } } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Код 2FA").font(.caption).foregroundStyle(.secondary)
                    Text(code?.code ?? " ").font(.title2.monospacedDigit()).foregroundStyle(.primary)
                }
                Spacer()
                if let code {
                    Text("\(Int(code.remaining)) с").font(.footnote.monospacedDigit())
                        .foregroundStyle(code.remaining <= 5 ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .tint(.primary)
        .task {
            while !Task.isCancelled {
                code = try? await Core.call("code", ["id": id])
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}

struct EditView: View {
    let id: String?
    @State var data: EntryData

    @EnvironmentObject private var model: Model
    @Environment(\.dismiss) private var dismiss
    @State private var urls = ""
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Название", text: $data.title)
                    TextField("Логин или почта", text: $data.username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.emailAddress)
                }
                Section("Пароль") {
                    TextField("Пароль", text: $data.password)
                        .font(.body.monospaced()).textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Придумать надёжный", systemImage: "wand.and.stars") {
                        Task { if let p: String = try? await Core.call("generate") { data.password = p } }
                    }
                }
                Section {
                    TextField("example.com", text: $urls, axis: .vertical)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                } header: {
                    Text("Сайты")
                } footer: {
                    Text("По одному в строке. По ним работает автозаполнение.")
                }
                Section {
                    TextField("Ключ или otpauth://", text: $data.otp).textInputAutocapitalization(.never).autocorrectionDisabled()
                } header: {
                    Text("Код 2FA")
                }
                Section("Заметки") { TextField("Заметки", text: $data.notes, axis: .vertical).lineLimit(3...) }
            }
            .navigationTitle(id == nil ? "Новая запись" : "Изменить")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Отмена") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Сохранить") { Task { await save() } }.disabled(busy) }
            }
            .onAppear { urls = data.urls.joined(separator: "\n") }
            .alert("Не получилось", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
                Button("Понятно") {}
            } message: {
                Text(model.error ?? "")
            }
        }
        .interactiveDismissDisabled()
    }

    private func save() async {
        busy = true
        defer { busy = false }
        data.urls = urls.split(whereSeparator: \.isWhitespace).map(String.init)
        struct Save: Encodable { let id: String?, data: EntryData }
        let ok = await model.change {
            let _: Nothing = try await Core.call("save", json: JSONEncoder().encode(Save(id: id, data: data)))
        }
        if ok { dismiss() }
    }
}
