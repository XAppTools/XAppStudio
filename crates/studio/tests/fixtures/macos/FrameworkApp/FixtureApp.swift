import AppKit
import SwiftUI
import SupportKit

@main
struct FixtureApp: App {
    var body: some Scene {
        WindowGroup {
            Text(frameworkGreeting())
                .padding()
                .onAppear {
                    if ProcessInfo.processInfo.environment["XAPP_FIXTURE_PROBE"] == "1" {
                        guard frameworkGreeting() == "Framework ready" else {
                            fatalError("Embedded framework failed")
                        }
                        print("XAPP_FIXTURE FrameworkApp OK")
                        DispatchQueue.main.async { NSApp.terminate(nil) }
                    }
                }
        }
    }
}
