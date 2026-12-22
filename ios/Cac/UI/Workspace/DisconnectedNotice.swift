import SwiftUI

struct DisconnectedNotice: View {
    let reconnect: () -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                label
                Spacer()
                button
            }
            VStack(alignment: .leading, spacing: 0) {
                label
                button
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.destructive.opacity(0.12), ignoresSafeAreaEdges: .horizontal)
        .background(Palette.background)
        .onAppear { AccessibilityNotification.Announcement(texts["common:last.connectionProblems"]).post() }
    }

    private var label: some View {
        Label(texts["common:last.connectionProblems"], systemImage: "wifi.slash").font(.subheadline).foregroundStyle(Palette.destructive)
    }

    private var button: some View {
        Button(texts["common:last.reconnect"], action: reconnect).font(.subheadline.weight(.semibold)).frame(minHeight: 44)
    }
}
