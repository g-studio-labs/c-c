import SwiftUI

extension Color {
    /// `0xRRGGBBAA`, como los escribe `scripts/palette.py`.
    init(light: UInt32, dark: UInt32) {
        self.init(uiColor: UIColor { traits in UIColor(rgba: traits.userInterfaceStyle == .dark ? dark : light) })
    }
}

extension UIColor {
    fileprivate convenience init(rgba: UInt32) {
        func channel(_ shift: UInt32) -> CGFloat { CGFloat((rgba >> shift) & 0xFF) / 255 }
        self.init(red: channel(24), green: channel(16), blue: channel(8), alpha: channel(0))
    }
}
