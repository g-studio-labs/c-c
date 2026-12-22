import SwiftUI

/// Un texto de la tarea, con sus enlaces y sus imágenes.
struct TaskProse: View {
    let source: String
    let files: [SheetFile]
    let isLive: Bool
    let doors: TaskDoors

    var body: some View {
        Prose(source, follow: { doors.follow($0, in: files) }) { url, alt in
            CitedPicture(url: url, alt: alt, files: files, isLive: isLive, doors: doors)
        }
        .font(.subheadline)
    }
}

/// Una imagen escrita dentro de un texto: la nuestra se baja con la sesión, y
/// la de fuera es un enlace.
private struct CitedPicture: View {
    let url: String
    let alt: String
    let files: [SheetFile]
    let isLive: Bool
    let doors: TaskDoors

    private enum Found: Equatable { case asking, ours(String), notOurs }

    @State private var found = Found.asking
    @Environment(\.texts) private var texts

    var body: some View {
        content.task(id: isLive) {
            // De una que no es la abierta, el core no sabe qué ficheros tiene.
            guard isLive, found == .asking else { return }
            found = doors.linkedFile(url).map(Found.ours) ?? .notOurs
        }
    }

    @ViewBuilder private var content: some View {
        switch found {
        case .ours(let id):
            TaskPicture(id: id, name: files.first { $0.id == id }?.name ?? alt, label: alt, isLive: isLive, doors: doors)
        case .notOurs where url.hasPrefix("http://") || url.hasPrefix("https://"):
            FileCard(name: alt.isEmpty ? url : alt, detail: url) { doors.follow(url, in: files) }
        case .notOurs:
            Text(alt.isEmpty ? texts["common:last.imageGone"] : texts["common:last.imageGoneNamed"].replacing("{{name}}", with: alt))
                .font(.footnote)
                .foregroundStyle(Palette.mutedForeground)
        case .asking: Color.clear.frame(height: 44)
        }
    }
}
