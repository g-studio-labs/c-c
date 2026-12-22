import Foundation
import Security

final class KeychainStorage: SecureStorage {
    private let service: String
    private let accessGroup: String?

    init(service: String = "dev.guzstudio.cac.core", accessGroup: String? = nil) {
        self.service = service
        self.accessGroup = accessGroup
    }

    func get(key: String) throws -> String? { nil }
    func set(key: String, value: String) throws {}
    func remove(key: String) throws {}
}
