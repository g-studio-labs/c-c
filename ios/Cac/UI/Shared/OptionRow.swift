import SwiftUI

/// Una opción de una lista donde sólo hay una elegida.
struct OptionRow: View {
    let name: String
    var hint: String?
    let isChosen: Bool
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).foregroundStyle(Palette.foreground)
                    if let hint { Text(hint).font(.footnote).foregroundStyle(Palette.mutedForeground) }
                }
                Spacer()
                if isChosen {
                    Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Palette.primary).accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .accessibilityAddTraits(isChosen ? .isSelected : [])
        .listRowBackground(Palette.card)
    }
}
