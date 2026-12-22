import SwiftUI

struct TaskFiles: View {
    let files: [SheetFile]
    let isLive: Bool
    let doors: TaskDoors

    @ScaledMetric(relativeTo: .body) private var side = 104
    @Environment(\.texts) private var texts

    var body: some View {
        let images = files.filter(\.image)
        if !images.isEmpty {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: side, maximum: side), spacing: 8)], alignment: .leading, spacing: 8) {
                ForEach(images, id: \.id) {
                    TaskPicture(id: $0.id, name: $0.name, label: $0.name, side: side, isLive: isLive, doors: doors)
                }
            }
            .padding(.vertical, 4)
        }
        ForEach(files.filter { !$0.image }, id: \.id) { file in
            FileCard(name: file.name, detail: detail(of: file), isOpening: doors.opening == file.id) {
                doors.open(file.id, named: file.name)
            }
        }
    }

    private func detail(of file: SheetFile) -> String? {
        let parts = [file.size, file.cited ? texts["work:task.citedHere"] : nil].compactMap(\.self)
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

/// Un fichero que no se enseña como imagen.
struct FileCard: View {
    let name: String
    var detail: String?
    var isOpening = false
    let open: () -> Void

    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(action: open) {
            HStack(spacing: 12) {
                Image(systemName: "doc").font(.title3).foregroundStyle(Palette.mutedForeground).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    // El final dice qué es.
                    Text(name).foregroundStyle(Palette.foreground).truncationMode(.middle)
                    if let detail { Text(detail).font(.footnote).foregroundStyle(Palette.mutedForeground) }
                }
                .multilineTextAlignment(.leading)
                .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                .frame(maxWidth: .infinity, alignment: .leading)
                if isOpening { ProgressView() }
            }
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.borderless)
    }
}

/// Una imagen de la tarea. Tocarla la enseña entera.
struct TaskPicture: View {
    let id: String
    let name: String
    let label: String
    /// Cuadrada y de ese lado; sin él, del ancho del texto.
    var side: CGFloat?
    let isLive: Bool
    let doors: TaskDoors

    @State private var image: UIImage?
    @State private var failed = false
    @Environment(\.displayScale) private var scale

    var body: some View {
        Button {
            doors.open(id, named: name)
        } label: {
            frame.background(Palette.muted).clipShape(.rect(cornerRadius: 8)).contentShape(.rect)
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(label)
        .accessibilityAddTraits(.isImage)
        .task(id: isLive) {
            guard isLive, image == nil else { return }
            image = await doors.picture(id, named: name, side: (side ?? 640) * scale)
            failed = image == nil
        }
    }

    @ViewBuilder private var frame: some View {
        if let side {
            content(.fill).frame(width: side, height: side)
        } else {
            content(.fit).frame(maxWidth: .infinity, minHeight: image == nil ? 120 : nil, maxHeight: 320)
        }
    }

    @ViewBuilder private func content(_ mode: ContentMode) -> some View {
        if let image {
            Image(uiImage: image).resizable().aspectRatio(contentMode: mode)
        } else if failed {
            Text("image.failed").font(.caption).foregroundStyle(Palette.mutedForeground).padding(8)
        } else {
            ProgressView()
        }
    }
}
