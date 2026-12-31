import AppKit
import SwiftUI

@main
struct FixtureApp: App {
    var body: some Scene {
        WindowGroup {
            Text("SwiftUI fixture")
                .padding()
                .frame(minWidth: 240, minHeight: 120)
                .onAppear {
                    if ProcessInfo.processInfo.environment["XAPP_FIXTURE_PROBE"] == "1" {
                        print("XAPP_FIXTURE SwiftUI OK")
                        DispatchQueue.main.async { NSApp.terminate(nil) }
                    }
                }
        }
    }
}
