import Foundation
import Testing

@testable import Cac

final class SharedFilesTests {
    private let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private let files: SharedFiles

    init() {
        files = SharedFiles(folder: root.appending(path: "shared"))
    }

    deinit { try? FileManager.default.removeItem(at: root) }

    /// Atrapa: los ficheros de Ana en el teléfono cuando ya entró Bob.
    @Test
    func theyGoAwayWithThePerson() async throws {
        await files.belong(to: 1)
        let file = try await files.keep(Data("plan".utf8), id: "a1", name: "plan.pdf", visit: 1)
        #expect(try Data(contentsOf: file) == Data("plan".utf8))
        await files.belong(to: 2)
        #expect(everything.isEmpty)
    }

    /// Atrapa: uno que Ana pidió y termina de bajar con Bob dentro.
    @Test
    func aDownloadThatEndsAfterThePersonLeftIsNotKept() async {
        await files.belong(to: 2)
        await #expect(throws: SharedFiles.NotTheirs.self) {
            try await self.files.keep(Data("plan".utf8), id: "a1", name: "plan.pdf", visit: 1)
        }
        #expect(everything.isEmpty)
    }

    /// Atrapa: un nombre, que lo pone quien sube el fichero, que escribe fuera
    /// de la carpeta o que no se puede escribir.
    @Test(arguments: ["../../../escaped.pdf", "/escaped.pdf", "..", ".", "/", ""])
    func aNameDoesNotLeaveTheFolder(name: String) async throws {
        await files.belong(to: 1)
        let file = try await files.keep(Data("plan".utf8), id: "a1", name: name, visit: 1)
        #expect(file.standardizedFileURL.path().hasPrefix(root.appending(path: "shared/a1/").standardizedFileURL.path()))
        #expect(everything.count == 1)
    }

    private var everything: [String] {
        let found = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey])
        return (found?.compactMap { $0 as? URL } ?? []).filter { !$0.hasDirectoryPath }.map(\.lastPathComponent)
    }
}
