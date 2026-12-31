import Foundation
import Testing
import XAppKit
import XAppBuild

private func workspace() throws -> URL {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("XApp test è " + UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
}

@Test func planWithoutExecutingSwift() async throws {
    let dir = try workspace()
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("xtool.yml")
    try Data("version: 1\nbundleID: org.example.demo\nproduct: Demo\n".utf8).write(to: file)
    try Data("#error(\"must not execute\")".utf8).write(to: dir.appendingPathComponent("Package.swift"))
    async let inferred = XAppProject(file).plan()
    async let explicit = XAppProject(file, configuration: "Debug", minimumIOS: "17.0").plan()
    let (a, b) = try await (inferred, explicit)
    #expect(a.kind == "xtool-plan")
    #expect(a.needsSwiftPM && a.needsSwift && a.needsSdk)
    #expect(!a.manifestEvaluated)
    #expect(a.project.app.bundleID == "org.example.demo")
    #expect(a.project.app.minimum == nil)
    #expect(b.project.configuration == "Debug")
    #expect(b.project.app.minimum == "17.0")
    #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("artifacts").path))
}

@Test func inputFailuresStayInTheCaller() async throws {
    let dir = try workspace()
    defer { try? FileManager.default.removeItem(at: dir) }
    let status = try await DeveloperTools.manage(.status)
    #expect(try JSONSerialization.jsonObject(with: status) is [String: Any])
    let account = AppStoreConnect(key: dir.appendingPathComponent("missing.p8"), keyID: "TEST", issuer: UUID())
    await #expect(throws: XAppError.self) { try await account.delete(profileID: "TEST", confirmation: "wrong") }
    let missing = dir.appendingPathComponent("missing.csproj")
    do {
        _ = try await XAppProject(missing).build()
        Issue.record("Missing project succeeded")
    } catch let error as XAppError {
        #expect(error.operation == "project")
        #expect(error.message.contains("missing.csproj"))
    }
    await #expect(throws: XAppError.self) { try await IPA(missing).inspect() }
    await #expect(throws: XAppError.self) { try await USBDevice(udid: "").launch(bundleID: "org.example.demo") }
    await #expect(throws: XAppError.self) { try await DeveloperAccount(email: "").teams() }
    let remote = try #require(URL(string: "https://example.invalid/app.ipa"))
    await #expect(throws: CocoaError.self) { try await IPA(remote).inspect() }
}

@Test func buildInspectAndSignWithoutAnAccount() async throws {
    let dir = try workspace()
    defer { try? FileManager.default.removeItem(at: dir) }
    let project = dir.appendingPathComponent("Demo.xcodeproj")
    try FileManager.default.createDirectory(at: project, withIntermediateDirectories: false)
    let pbx = """
    // !$*UTF8*$!
    { archiveVersion = 1; objectVersion = 77; rootObject = ROOT; objects = {
        ROOT = { isa = PBXProject; targets = (APP,); mainGroup = G; buildConfigurationList = PC; };
        G = { isa = PBXGroup; children = (M,); sourceTree = "<group>"; };
        M = { isa = PBXFileReference; path = main.c; sourceTree = "<group>"; };
        APP = { isa = PBXNativeTarget; name = Demo; productType = "com.apple.product-type.application";
                productReference = P; buildConfigurationList = AC; buildPhases = (SRC,); };
        P = { isa = PBXFileReference; path = Demo.app; sourceTree = BUILT_PRODUCTS_DIR; };
        BUILD = { isa = PBXBuildFile; fileRef = M; };
        SRC = { isa = PBXSourcesBuildPhase; files = (BUILD,); };
        PC = { isa = XCConfigurationList; buildConfigurations = (PROJECT,); };
        AC = { isa = XCConfigurationList; buildConfigurations = (APPSET,); };
        PROJECT = { isa = XCBuildConfiguration; name = Release; buildSettings = {
            IPHONEOS_DEPLOYMENT_TARGET = 16.0; SDKROOT = iphoneos; PRODUCT_NAME = Demo;
        }; };
        APPSET = { isa = XCBuildConfiguration; name = Release; buildSettings = {
            PRODUCT_BUNDLE_IDENTIFIER = org.example.demo; GENERATE_INFOPLIST_FILE = YES;
        }; };
    }; }
    """
    try Data(pbx.utf8).write(to: project.appendingPathComponent("project.pbxproj"))
    try Data("int main(void) { return 0; }".utf8).write(to: dir.appendingPathComponent("main.c"))
    let output = dir.appendingPathComponent("Demo.ipa")
    let product = try await XAppProject(project).build(output: output)
    let ipa = try #require(product.ipa)
    let app = try await XAppProject(project).build(output: dir.appendingPathComponent("Demo.app"))
    #expect(app.kind == "app")
    #expect(FileManager.default.fileExists(atPath: app.url.appendingPathComponent("Info.plist").path))
    let original = try Data(contentsOf: output)
    let info = try await ipa.inspect()
    #expect(info.bundleIDs == ["org.example.demo"])
    let signed = try await ipa.sign(to: dir.appendingPathComponent("Copy.ipa"), with: .adHoc)
    let copy = try await signed.inspect()
    #expect(copy.bundleID == info.bundleID)
    #expect(try Data(contentsOf: output) == original)
    await #expect(throws: XAppError.self) { try await signed.inspect(verifyProfiles: true) }
    await #expect(throws: XAppError.self) { try await ipa.sign(to: output, with: .adHoc) }

    let desktop = pbx.replacingOccurrences(of: "IPHONEOS_DEPLOYMENT_TARGET = 16.0; SDKROOT = iphoneos", with: "MACOSX_DEPLOYMENT_TARGET = 13.0; SDKROOT = macosx")
    try Data(desktop.utf8).write(to: project.appendingPathComponent("project.pbxproj"))
    let sdk = dir.appendingPathComponent("MacOSX.sdk")
    let libraries = sdk.appendingPathComponent("usr/lib")
    try FileManager.default.createDirectory(at: libraries, withIntermediateDirectories: true)
    try Data(#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#.utf8).write(to: sdk.appendingPathComponent("SDKSettings.json"))
    try Data("""
    --- !tapi-tbd
    tbd-version: 4
    targets: [ arm64-macos, x86_64-macos ]
    install-name: '/usr/lib/libSystem.B.dylib'
    exports:
      - targets: [ arm64-macos, x86_64-macos ]
        symbols: [ dyld_stub_binder ]
    ...
    """.utf8).write(to: libraries.appendingPathComponent("libSystem.tbd"))
    var mac = XAppProject(project, sdk: sdk, triple: "universal-apple-macosx13.0")
    mac.minimumMacOS = "13.0"
    mac.macSigning = .adHoc
    mac.macHardenedRuntime = true
    let macPlan = try await mac.plan()
    #expect(macPlan.platform == "macosx")
    #expect(macPlan.architectures == ["arm64", "x86_64"])
    #expect(macPlan.project.app.minimum == "13.0")
    let macProduct = try await mac.build(output: dir.appendingPathComponent("Desktop.app"))
    #expect(macProduct.architectures == ["arm64", "x86_64"])
    #expect(macProduct.signed == true)
    let macApp = try #require(macProduct.macOSApplication)
    _ = try await macApp.verifySignature()
}
