import Foundation
import PlatformCheck

@main
struct FixtureApp {
    static func main() {
        func greeting(in language: String) -> String? {
            guard let path = Bundle.module.path(forResource: language, ofType: "lproj"),
                  let localized = Bundle(path: path) else { return nil }
            return localized.localizedString(forKey: "greeting", value: nil, table: nil)
        }
        guard fixture_platform_is_macos() != 0,
              generatedValue == 42,
              greeting(in: "en") == "Direct package ready",
              greeting(in: "it") == "Pacchetto diretto pronto" else {
            fatalError("Missing SwiftPM localized resource bundle")
        }
        print("XAPP_FIXTURE DirectPackageApp OK")
    }
}
