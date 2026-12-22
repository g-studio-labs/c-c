import Foundation

/// Los ficheros de las tareas que se bajaron para enseñarlos. Son de quien los
/// bajó.
actor SharedFiles {
    /// Quien los pidió ya no está.
    struct NotTheirs: Error {}

    private let folder: URL
    private var visit: UInt64?

    init(folder: URL = .temporaryDirectory.appending(path: "shared")) {
        self.folder = folder
    }

    /// Quién está dentro ahora. Los de antes se borran, también los de la vez
    /// anterior que se abrió la app.
    func belong(to visit: UInt64) {
        self.visit = visit
        try? FileManager.default.removeItem(at: folder)
    }

    func find(id: String, name: String, visit: UInt64) -> URL? {
        let file = place(of: id, name)
        return visit == self.visit && FileManager.default.fileExists(atPath: file.path) ? file : nil
    }

    func keep(_ data: Data, id: String, name: String, visit: UInt64) throws -> URL {
        // La descarga puede acabar cuando ya entró otra persona.
        guard visit == self.visit else { throw NotTheirs() }
        let file = place(of: id, name)
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: file, options: .atomic)
        return file
    }

    /// El nombre lo puso quien subió el fichero: sólo cuenta su última parte.
    private func place(of id: String, _ name: String) -> URL {
        let last = (name as NSString).lastPathComponent
        return folder.appending(path: id).appending(path: ["", ".", "..", "/"].contains(last) ? "file" : last)
    }
}
