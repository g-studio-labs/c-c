import Foundation
import Security

/// Lo que el core recuerda entre arranques, los tokens de la sesión incluidos.
///
/// `ThisDeviceOnly`: una sesión restaurada en otro teléfono traería un refresh
/// token ya gastado, y el servidor lo toma por robado y saca a la persona de
/// todas partes.
final class KeychainStorage: SecureStorage {
    private let service: String
    private let accessGroup: String?

    init(service: String = "dev.guzstudio.cac.core", accessGroup: String? = nil) {
        self.service = service
        self.accessGroup = accessGroup
    }

    func get(key: String) throws -> String? {
        var query = item(key)
        query[kSecReturnData] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        try check(status)
        return (found as? Data).flatMap { String(data: $0, encoding: .utf8) }
    }

    func set(key: String, value: String) throws {
        let sealed: [CFString: Any] = [
            kSecValueData: Data(value.utf8),
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let status = SecItemUpdate(item(key) as CFDictionary, sealed as CFDictionary)
        guard status == errSecItemNotFound else { return try check(status) }
        try check(SecItemAdd(item(key).merging(sealed) { $1 } as CFDictionary, nil))
    }

    func remove(key: String) throws {
        let status = SecItemDelete(item(key) as CFDictionary)
        if status != errSecItemNotFound { try check(status) }
    }

    private func item(_ key: String) -> [CFString: Any] {
        var query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: key]
        query[kSecAttrAccessGroup] = accessGroup
        return query
    }

    /// Sólo sale el número: el texto del error puede acabar en una pantalla.
    private func check(_ status: OSStatus) throws {
        guard status == errSecSuccess else { throw HostError.Failed(reason: "OSStatus \(status)") }
    }
}
