import Foundation
import PackagePlugin

@main
struct GenerateValue: BuildToolPlugin {
    func createBuildCommands(context: PluginContext, target: Target) throws -> [Command] {
        let output = context.pluginWorkDirectoryURL.appendingPathComponent("GeneratedValue.swift")
        return [.buildCommand(displayName: "Generate fixture value",
                              executable: try context.tool(named: "ValueGenerator").url,
                              arguments: [output.path],
                              outputFiles: [output])]
    }
}
