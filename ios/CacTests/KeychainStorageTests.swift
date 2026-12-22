import Foundation
import Security
import Testing

@testable import Cac

/// Contra el llavero de verdad del simulador, cada prueba en un servicio suyo.
final class KeychainStorageTests {
    private let service = "test-\(UUID().uuidString)"
    private var storage: KeychainStorage { KeychainStorage(service: service) }

    deinit {
        SecItemDelete([kSecClass: kSecClassGenericPassword, kSecAttrService: service] as CFDictionary)
    }

    /// Atrapa: una sesión que no sobrevive a cerrar la app, y una clave que devuelve lo de otra.
    @Test
    func aValueComesBackUnderItsOwnKey() throws {
        #expect(try storage.get(key: "session") == nil)
        try storage.set(key: "session", value: "refresh-ñ")
        try storage.set(key: "lens", value: "created")
        #expect(try storage.get(key: "session") == "refresh-ñ")
        #expect(try storage.get(key: "lens") == "created")
    }

    /// Atrapa: que la renovación no sustituya al token gastado, que el servidor toma por robado.
    @Test
    func theLastValueReplacesTheOneBefore() throws {
        try storage.set(key: "session", value: "spent")
        try storage.set(key: "session", value: "fresh")
        #expect(try storage.get(key: "session") == "fresh")
    }

    /// Atrapa: salir y dejar el token en el teléfono, y un salir que falla porque ya no había nada.
    @Test
    func removingLeavesNothing() throws {
        try storage.set(key: "session", value: "value")
        try #require(try storage.get(key: "session") != nil)
        try storage.remove(key: "session")
        #expect(try storage.get(key: "session") == nil)
        #expect(throws: Never.self) { try storage.remove(key: "session") }
    }

    /// Atrapa: una sesión que viaja en la copia de seguridad a otro teléfono, con el token ya gastado.
    @Test
    func aValueNeverLeavesThisDevice() throws {
        try storage.set(key: "session", value: "value")
        let query = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecReturnAttributes: true] as CFDictionary
        var found: CFTypeRef?
        try #require(SecItemCopyMatching(query, &found) == errSecSuccess)
        let attributes = try #require(found as? [CFString: Any])
        #expect(attributes[kSecAttrAccessible] as? String == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
    }

    /// Atrapa: un fallo del llavero tomado por «no hay nada», y un error que cita lo que se guardaba.
    @Test
    func aFailureSaysItsStatusAndNeverTheValue() {
        let notOurs = KeychainStorage(service: service, accessGroup: "not.ours")
        let refused = HostError.Failed(reason: "OSStatus \(errSecMissingEntitlement)")
        #expect(throws: refused) { try notOurs.get(key: "session") }
        #expect(throws: refused) { try notOurs.set(key: "session", value: "refresh-secret") }
        #expect(throws: refused) { try notOurs.remove(key: "session") }
    }
}
