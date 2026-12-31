import Foundation

try "let generatedValue = 42\n".write(to: URL(fileURLWithPath: CommandLine.arguments[1]),
                                          atomically: true, encoding: .utf8)
