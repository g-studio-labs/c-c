import UIKit

/// El rato que iOS deja terminar lo que estaba en camino al irse la app.
///
/// Sin él, iOS la congela a los pocos segundos. Si pilla una renovación a
/// medias, el servidor ya gastó el refresh token y aquí no se guardó el nuevo:
/// al volver se usa el gastado, el servidor lo toma por robado y saca a la
/// persona de todas partes. El core no dice si hay una en marcha, así que se
/// pide el rato entero, que da para los dos intentos que hace.
@MainActor
final class BackgroundTime {
    private var held = UIBackgroundTaskIdentifier.invalid

    var isHeld: Bool { held != .invalid }

    func hold() {
        release()
        held = UIApplication.shared.beginBackgroundTask { [weak self] in self?.release() }
    }

    func release() {
        guard held != .invalid else { return }
        UIApplication.shared.endBackgroundTask(held)
        held = .invalid
    }
}
