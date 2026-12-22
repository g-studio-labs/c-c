import CoreTransferable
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

extension PickedFile {
    /// De otra app: hay que pedir permiso para leerlo y devolverlo.
    @concurrent
    nonisolated static func read(_ url: URL) async throws -> PickedFile {
        let isScoped = url.startAccessingSecurityScopedResource()
        defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
        return try PickedFile(at: url, limit: maxAttachmentBytes())
    }
}

/// De la fototeca llega como fichero y no como datos: así se lee sólo lo que cabe.
extension PickedFile: Transferable {
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .image) { try PickedFile(at: $0.file, limit: maxAttachmentBytes()) }
        FileRepresentation(importedContentType: .movie) { try PickedFile(at: $0.file, limit: maxAttachmentBytes()) }
    }
}
