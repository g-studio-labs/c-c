import SwiftUI

/// El markdown de cac como lo enseña la web, a partir de los bloques del core:
/// el único lector de descripciones, comentarios, mensajes y páginas.
///
/// `follow` recibe cada dirección como está escrita. Una imagen de cac se baja
/// con la sesión, así que la pinta quien la tenga.
struct Prose<Picture: View>: View {
    private let blocks: [MarkdownBlock]
    private let follow: (String) -> Void
    private let picture: (_ url: String, _ alt: String) -> Picture

    init(_ source: String, follow: @escaping (String) -> Void, @ViewBuilder picture: @escaping (_ url: String, _ alt: String) -> Picture) {
        blocks = markdown(text: source)
        self.follow = follow
        self.picture = picture
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                ProseBlock(block: block, picture: picture)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .environment(
            \.openURL,
            OpenURLAction { url in
                guard let href = ProseLink.href(in: url) else { return .discarded }
                follow(href)
                return .handled
            })
    }
}
