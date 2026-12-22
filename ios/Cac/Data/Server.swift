import Foundation

extension MobileConfig {
    /// Sólo una compilación de desarrollo habla con otro servidor, y sin https.
    static var ofThisBuild: MobileConfig {
        #if DEBUG
            MobileConfig(baseUrl: ProcessInfo.processInfo.environment["CAC_URL"] ?? "http://127.0.0.1:8787", allowPlainHttp: true)
        #else
            MobileConfig(baseUrl: "https://cac.guz-studio.dev", allowPlainHttp: false)
        #endif
    }
}
