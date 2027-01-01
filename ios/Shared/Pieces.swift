import SwiftUI

/// A letter on a colour picked from the site, the same as on the computer
/// (app/src/lib/avatar.ts). No site icons are fetched: that would tell the
/// network which sites the vault holds.
struct Monogram: View {
    let entry: Entry
    var size: CGFloat = 36

    private static let palette: [(UInt32, UInt32)] = [
        (0x4f9cf9, 0x1d6fe0), (0x7b7bf0, 0x4b4bc8), (0xb57be8, 0x8a46c9), (0xf272a6, 0xd6336c), (0xf47b6f, 0xd93a2f),
        (0xf9a64d, 0xe0761a), (0xe3b341, 0xc08a12), (0x5cc977, 0x2f9e4f), (0x4ec3c9, 0x16929b), (0xa1a1a8, 0x6e6e76),
    ]

    private static func color(_ rgb: UInt32) -> Color {
        let part = { (shift: UInt32) in Double((rgb >> shift) & 255) / 255 }
        return Color(red: part(16), green: part(8), blue: part(0))
    }

    private var colors: [Color] {
        let key = (entry.site ?? (entry.title.isEmpty ? "?" : entry.title)).lowercased()
        var h: UInt32 = 2_166_136_261
        for unit in key.utf16 { h = (h ^ UInt32(unit)) &* 16_777_619 }
        let index = Int(h % UInt32(Self.palette.count))
        let (a, b) = Self.palette[index]
        return [Self.color(a), Self.color(b)]
    }

    var body: some View {
        let letter = entry.name.first(where: { $0.isLetter || $0.isNumber }).map { String($0).uppercased() } ?? "?"
        Text(letter)
            .font(.system(size: size * 0.5, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(LinearGradient(colors: colors, startPoint: .top, endPoint: .bottom))
            .clipShape(RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
            .accessibilityHidden(true)
    }
}

struct EntryRow: View {
    let entry: Entry

    var body: some View {
        HStack(spacing: 12) {
            Monogram(entry: entry)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name).lineLimit(1)
                if !entry.username.isEmpty {
                    Text(entry.username).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
            if entry.has_passkey {
                Image(systemName: "person.badge.key").foregroundStyle(.secondary).accessibilityLabel("Есть passkey")
            }
        }
    }
}

/// Face ID or the master password.
struct UnlockView: View {
    var title = "Sandiq"
    let onOpen: () async -> Void

    @State private var password = ""
    @State private var error: String?
    @State private var busy = false
    @State private var shown = false
    @State private var asked = false
    @State private var quick = QuickUnlock.isOn
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 20) {
            Spacer()
            Image(systemName: "lock.fill").font(.system(size: 44)).foregroundStyle(.tint).accessibilityHidden(true)
            Text(title).font(.title2.bold()).multilineTextAlignment(.center)
            HStack {
                Group {
                    // a long phrase is easier to type when it can be seen, and iOS
                    // offers no Russian keyboard for a hidden one
                    if shown {
                        TextField("Мастер-пароль", text: $password)
                    } else {
                        SecureField("Мастер-пароль", text: $password)
                    }
                }
                .textContentType(.password)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .focused($focused)
                .onSubmit(open)
                .accessibilityIdentifier("master")
                Button(shown ? "Скрыть пароль" : "Показать пароль", systemImage: shown ? "eye.slash" : "eye") {
                    shown.toggle()
                    // the other field has to be on the screen to take the focus
                    Task {
                        try? await Task.sleep(for: .milliseconds(50))
                        focused = true
                    }
                }
                .labelStyle(.iconOnly)
                .foregroundStyle(.secondary)
                if busy {
                    ProgressView()
                } else {
                    Button(action: open) { Image(systemName: "arrow.right.circle.fill").font(.title2) }
                        .disabled(password.isEmpty)
                        .accessibilityLabel("Открыть")
                }
            }
            .padding(12)
            .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 14))
            if let error {
                Text(error).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
            }
            if quick {
                Button { Task { await useFace() } } label: { Label(QuickUnlock.name, systemImage: "faceid") }.disabled(busy)
            }
            Spacer()
            Spacer()
        }
        .padding(.horizontal, 32)
        .frame(maxWidth: 460)
        .task {
            if quick, !asked {
                asked = true
                await useFace()
            } else {
                focused = true
            }
        }
    }

    private func open() {
        guard !password.isEmpty, !busy else { return }
        Task { await unlock(["password": password]) }
    }

    private func useFace() async {
        guard let key = await QuickUnlock.key() else {
            quick = QuickUnlock.isOn
            focused = true
            return
        }
        await unlock(["key": key], stored: true)
    }

    private func unlock(_ how: [String: Any], stored: Bool = false) async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            try await Core.run("unlock", how)
            password = ""
            await onOpen()
        } catch let e as CoreError where stored && e.kind == "password" {
            // the master password was changed on another device
            QuickUnlock.remove()
            quick = false
            error = "Мастер-пароль сменился. Введите новый."
            focused = true
        } catch let e {
            error = e.localizedDescription
        }
    }
}
