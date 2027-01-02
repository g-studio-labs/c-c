import SwiftUI

/// La marca con el nombre al lado, como se entra en la web y en el escritorio.
struct Brand: View {
    var body: some View {
        // Es un dibujo: más grande no se lee mejor y no cabe.
        Lockup().dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

private struct Lockup: View {
    @ScaledMetric(relativeTo: .title2) private var unit = 1

    var body: some View {
        HStack(spacing: 12) {
            BrandMark().frame(width: 42 * unit, height: 38 * unit)
            VStack(alignment: .leading, spacing: 5) {
                Text(verbatim: "COMMAND").font(.system(size: 21 * unit, weight: .heavy)).foregroundStyle(Palette.foreground)
                HStack(spacing: 0) {
                    Text(verbatim: "AND").opacity(0.55)
                    Text(verbatim: " CONTROL")
                }
                .font(.system(size: 10 * unit, weight: .medium))
                .tracking(2.8 * unit)
                .foregroundStyle(Palette.mutedForeground)
            }
        }
        .accessibilityElement()
        .accessibilityLabel(Text(verbatim: "Command and Control"))
        .accessibilityAddTraits(.isHeader)
    }
}

/// El dibujo de `app/public/brand/cac-mark.svg`, en sus coordenadas.
private struct BrandMark: View {
    /// El único color de la marca que no sigue al tema.
    private static let telemetry = Color(light: 0xDC29_21FF, dark: 0xDC29_21FF)

    private static let racks = Path { path in
        for (x, top) in [(202.0, 420.0), (427, 320), (652, 220)] {
            path.addRoundedRect(in: CGRect(x: x, y: top, width: 170, height: 780 - top), cornerSize: CGSize(width: 24, height: 24))
            for y in [top + 44, top + 100, 652, 708] {
                path.addRoundedRect(in: CGRect(x: x + 32, y: y, width: 106, height: 28), cornerSize: CGSize(width: 14, height: 14))
            }
        }
    }

    private static let line = Path { path in
        path.addRect(CGRect(x: 230, y: 575, width: 564, height: 30))
        for x in [247.0, 472, 697] { path.addRect(CGRect(x: x, y: 550, width: 80, height: 80)) }
    }

    var body: some View {
        Canvas { context, size in
            context.scaleBy(x: size.height / 560, y: size.height / 560)
            context.translateBy(x: -202, y: -220)
            // Par e impar: las rejillas son huecos y dejan ver el fondo.
            context.fill(Self.racks, with: .color(Palette.foreground), style: FillStyle(eoFill: true))
            context.fill(Self.line, with: .color(Self.telemetry))
        }
    }
}
