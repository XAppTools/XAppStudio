import Foundation

public func greeting() -> String {
    Bundle.module.localizedString(forKey: "greeting", value: nil, table: nil)
}

public func greeting(in language: String) -> String? {
    guard let path = Bundle.module.path(forResource: language, ofType: "lproj"),
          let localized = Bundle(path: path) else { return nil }
    return localized.localizedString(forKey: "greeting", value: nil, table: nil)
}
