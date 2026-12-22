import Foundation

/// Lo que alguien eligió para adjuntar.
struct PickedFile: Equatable {
    let name: String
    let data: Data

    init(at url: URL, limit: UInt64) throws {
        name = url.lastPathComponent
        data = try Data(contentsOf: url)
    }
}
