import SwiftUI

struct LockedScreen: View {
    let retry: () -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        FormColumn {
            Text(texts["common:misc.sessionUnreadable"]).foregroundStyle(Palette.foreground).multilineTextAlignment(.center)
            ProminentButton(Text(texts["nav:updater.retry"]), action: retry)
        }
    }
}
