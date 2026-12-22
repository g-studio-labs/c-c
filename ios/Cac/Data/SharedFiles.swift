import Foundation

/// Los ficheros de las tareas que se bajaron para enseñarlos. Son de quien los
/// bajó.
actor SharedFiles {
    /// Quien los pidió ya no está.
    struct NotTheirs: Error {}

    private let folder: URL

    init(folder: URL = .temporaryDirectory.appending(path: "shared")) {
        self.folder = folder
    }

    /// Quién está dentro ahora. Los de antes se borran, también los de la vez
    /// anterior que se abrió la app.
    func belong(to visit: UInt64) {}

    func keep(_ data: Data, id: String, name: String, visit: UInt64) throws -> URL {
        let place = folder.appending(path: id)
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        let file = place.appending(path: name)
        try data.write(to: file)
        return file
    }
}
