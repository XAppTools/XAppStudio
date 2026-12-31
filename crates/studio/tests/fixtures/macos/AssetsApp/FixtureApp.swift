import AppKit
import SwiftUI

@main
struct FixtureApp: App {
    var body: some Scene {
        WindowGroup {
            VStack {
                Image("Badge")
                Text("Asset fixture").foregroundStyle(Color("FixtureAccent"))
            }
            .padding()
            .onAppear {
                if ProcessInfo.processInfo.environment["XAPP_FIXTURE_PROBE"] == "1" {
                    guard let image = NSImage(named: "Badge"),
                          image.size == NSSize(width: 24, height: 24),
                          let light = accentRed(in: .aqua),
                          let dark = accentRed(in: .darkAqua),
                          dark - light > 0.3,
                          let icon = Bundle.main.object(forInfoDictionaryKey: "CFBundleIconFile") as? String,
                          !icon.isEmpty else {
                        fatalError("Missing compiled image, color, or desktop icon")
                    }
                    print("XAPP_FIXTURE AssetsApp OK")
                    DispatchQueue.main.async { NSApp.terminate(nil) }
                }
            }
        }
    }

    private func accentRed(in name: NSAppearance.Name) -> CGFloat? {
        guard let appearance = NSAppearance(named: name) else { return nil }
        var red: CGFloat?
        appearance.performAsCurrentDrawingAppearance {
            red = NSColor(named: "FixtureAccent")?.usingColorSpace(.sRGB)?.redComponent
        }
        return red
    }
}
