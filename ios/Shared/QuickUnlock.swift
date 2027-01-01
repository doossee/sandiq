import Foundation
import LocalAuthentication
import Security

/// The vault key behind Face ID or Touch ID. It never leaves this iPhone and
/// iOS drops it when the enrolled face or fingers change: then the master
/// password is needed again. Shared with the AutoFill extension.
enum QuickUnlock {
    private static var query: [String: Any] {
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "Sandiq",
            kSecAttrAccount as String: "quick-unlock",
        ]
        if let group = Bundle.main.object(forInfoDictionaryKey: "SandiqKeychainGroup") as? String {
            q[kSecAttrAccessGroup as String] = group
        }
        return q
    }

    static var available: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    }

    static var name: String {
        let c = LAContext()
        _ = c.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        switch c.biometryType {
        case .touchID: return "Touch ID"
        case .opticID: return "Optic ID"
        default: return "Face ID"
        }
    }

    /// Whether a key is stored; asks for nothing.
    static var isOn: Bool {
        let c = LAContext()
        c.interactionNotAllowed = true
        var q = query
        q[kSecUseAuthenticationContext as String] = c
        let status = SecItemCopyMatching(q as CFDictionary, nil)
        return status == errSecSuccess || status == errSecInteractionNotAllowed
    }

    static func save(_ key: String) throws {
        var error: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .biometryCurrentSet, &error)
        else { throw CoreError(text: "Связка ключей недоступна", kind: "other") }
        remove()
        var q = query
        q[kSecAttrAccessControl as String] = access
        q[kSecValueData as String] = Data(key.utf8)
        let status = SecItemAdd(q as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw CoreError(text: "\(name) не включён: \(SecCopyErrorMessageString(status, nil) as String? ?? "\(status)")", kind: "other")
        }
    }

    static func remove() {
        SecItemDelete(query as CFDictionary)
    }

    /// Asks for the face or finger. Nil: cancelled, or the key is gone.
    static func key() async -> String? {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                let c = LAContext()
                c.localizedReason = "Открыть базу паролей"
                c.localizedFallbackTitle = ""
                var q = query
                q[kSecUseAuthenticationContext as String] = c
                q[kSecReturnData as String] = true
                var out: CFTypeRef?
                let status = SecItemCopyMatching(q as CFDictionary, &out)
                done.resume(returning: status == errSecSuccess ? (out as? Data).map { String(decoding: $0, as: UTF8.self) } : nil)
            }
        }
    }
}
