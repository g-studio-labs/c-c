import Observation
import SwiftUI

/// Lo que un texto o una fila de la tarea le puede pedir a su pantalla.
@MainActor
@Observable
final class TaskDoors {
    enum Problem { case link, file }

    let openTask: (String) -> Void
    /// El fichero que se está viendo.
    var preview: URL?
    var problem: Problem?
    /// El que se está bajando para verlo.
    private(set) var opening: String?

    @ObservationIgnored private let store: CoreStore
    @ObservationIgnored private let visit: UInt64
    @ObservationIgnored private let pictures = NSCache<NSString, UIImage>()

    init(store: CoreStore, visit: UInt64, openTask: @escaping (String) -> Void) {
        self.store = store
        self.visit = visit
        self.openTask = openTask
    }

    func follow(_ href: String, in files: [SheetFile]) {
        if let id = store.linkedTaskFile(href) {
            open(id, named: files.first { $0.id == id }?.name ?? (href as NSString).lastPathComponent)
            return
        }
        switch store.linkTarget(href) {
        case .task(let id): openTask(id)
        case .browser(let url): browse(url)
        // Una pantalla que esta app no tiene todavía: la tiene la web.
        default: browse(store.webAddress(href))
        }
    }

    func open(_ id: String, named name: String) {
        guard opening == nil else { return }
        opening = id
        _Concurrency.Task {
            do {
                preview = try await store.taskFile(id, named: name, visit: visit)
            } catch {
                problem = .file
            }
            opening = nil
        }
    }

    func linkedFile(_ url: String) -> String? { store.linkedTaskFile(url) }

    /// Una imagen de la tarea, no más grande de lo que se va a ver.
    func picture(_ id: String, named name: String, side: CGFloat) async -> UIImage? {
        let key = "\(id) \(side)" as NSString
        if let known = pictures.object(forKey: key) { return known }
        guard let file = try? await store.taskFile(id, named: name, visit: visit), let image = await Self.decode(file, side: side) else {
            return nil
        }
        pictures.setObject(image, forKey: key)
        return image
    }

    /// Una foto de teléfono entera no cabe en memoria muchas veces.
    @concurrent
    private nonisolated static func decode(_ file: URL, side: CGFloat) async -> UIImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
            let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        return UIImage(cgImage: image)
    }

    /// Sólo direcciones de la web o de correo: un texto no abre otra cosa en el teléfono.
    private func browse(_ address: String?) {
        guard let url = address.flatMap(URL.init(string:)), ["http", "https", "mailto"].contains(url.scheme?.lowercased()) else {
            problem = .link
            return
        }
        UIApplication.shared.open(url) { [weak self] opened in
            if !opened { self?.problem = .link }
        }
    }
}
