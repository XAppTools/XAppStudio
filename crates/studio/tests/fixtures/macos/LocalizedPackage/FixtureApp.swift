import AppKit
import SwiftUI
import FixtureGreeting

@main
struct FixtureApp: App {
    var body: some Scene {
        WindowGroup {
            Text(greeting())
                .padding()
                .onAppear {
                    if ProcessInfo.processInfo.environment["XAPP_FIXTURE_PROBE"] == "1" {
                        guard greeting(in: "en") == "Package ready",
                              greeting(in: "it") == "Pacchetto pronto",
                              Bundle(path: Bundle.main.path(forResource: "en", ofType: "lproj") ?? "")?
                                  .localizedString(forKey: "greeting", value: nil, table: nil) == "Hello",
                              Bundle(path: Bundle.main.path(forResource: "it", ofType: "lproj") ?? "")?
                                  .localizedString(forKey: "greeting", value: nil, table: nil) == "Ciao" else {
                            fatalError("Missing SwiftPM code or localized strings")
                        }
                        print("XAPP_FIXTURE LocalizedPackage OK")
                        DispatchQueue.main.async { NSApp.terminate(nil) }
                    }
                }
        }
    }
}
