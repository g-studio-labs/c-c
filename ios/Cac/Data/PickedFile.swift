import Foundation

/// Lo que alguien eligió para adjuntar.
struct PickedFile: Equatable {
    let name: String
    let data: Data

    init(name: String, data: Data) {
        self.name = name
        self.data = data
    }

    /// Con un byte por encima del límite el core ya contesta que no cabe.
    init(at url: URL, limit: UInt64) throws {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        name = url.lastPathComponent
        data = try file.read(upToCount: Int(limit) + 1) ?? Data()
    }
}
