import Foundation
import Testing

@testable import Cac

struct PickedFileTests {
    /// Atrapa: un vídeo de varios gigas entero en memoria para que el core
    /// conteste que no cabe. Con un byte de más ya lo contesta.
    @Test(arguments: [(4, 4), (10, 10), (64, 11)])
    func onlyOneByteOverTheLimitIsRead(size: Int, read: Int) throws {
        let url = URL.temporaryDirectory.appending(path: "\(UUID().uuidString).mov")
        try Data(repeating: 7, count: size).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let file = try PickedFile(at: url, limit: 10)
        #expect(file.data.count == read)
        #expect(file.name == url.lastPathComponent)
    }
}
