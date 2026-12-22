import SwiftUI

struct LensBar: View {
    let lens: WorkLens
    let showsFinished: Bool
    let show: (WorkLens) -> Void
    let showFinished: (Bool) -> Void

    @Environment(\.texts) private var texts

    private static let lenses: [(lens: WorkLens, name: String)] = [
        (.assigned, "assigned"), (.created, "created"), (.watching, "watching"), (.clients, "clients"), (.all, "all"),
    ]

    var body: some View {
        ScrollViewReader { place in
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    ForEach(Self.lenses, id: \.lens) { option, name in
                        chip(texts["work:myWork.lens.\(name)"], isOn: option == lens) { show(option) }.id(option)
                    }
                    Divider().frame(height: 24)
                    chip(texts["work:myWork.showFinished"], isOn: showsFinished) { showFinished(!showsFinished) }
                }
                .padding(.horizontal, 20)
            }
            .scrollIndicators(.hidden)
            .accessibilityIdentifier("lenses")
            // El core recuerda la elegida entre arranques, y puede estar pasado el borde.
            .onChange(of: lens, initial: true) { place.scrollTo(lens) }
        }
    }

    private func chip(_ title: String, isOn: Bool, action: @escaping () -> Void) -> some View {
        Button(title, action: action).buttonStyle(ChipStyle(isOn: isOn)).accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

private struct ChipStyle: ButtonStyle {
    let isOn: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.medium))
            .foregroundStyle(isOn ? Palette.primaryForeground : Palette.foreground)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(isOn ? Palette.primary : Palette.card, in: .capsule)
            .opacity(configuration.isPressed ? 0.6 : 1)
            .frame(minHeight: 44)
            .contentShape(.rect)
    }
}
