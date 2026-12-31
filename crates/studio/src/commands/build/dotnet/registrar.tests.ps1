#requires -Version 7.2
# Check the actual ARM64 call in the local CoreCLR launcher's setup callback.
param(
    [Parameter(Mandatory)][string]$Ipa,
    [string]$Objdump = $(if ($IsWindows) { "$PSScriptRoot/../../../../../../dist/windows/toolchain/swift/LocalApp/Programs/Swift/Toolchains/6.4.4+NoAsserts/usr/bin/llvm-objdump.exe" } else { "llvm-objdump" })
)
$ErrorActionPreference = 'Stop'
$file = [IO.Path]::GetTempFileName()
try {
    $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Ipa).Path)
    try {
        $entries = @($zip.Entries | Where-Object FullName -Match '^Payload/[^/]+\.app/[^/]+$')
        $plist = $entries | Where-Object Name -eq 'Info.plist'
        $reader = [IO.StreamReader]::new($plist.Open())
        try { [xml]$info = $reader.ReadToEnd() } finally { $reader.Dispose() }
        $name = $info.SelectSingleNode("/plist/dict/key[.='CFBundleExecutable']/following-sibling::string[1]").InnerText
        $binary = $entries | Where-Object Name -CEQ $name
        [IO.Compression.ZipFileExtensions]::ExtractToFile($binary, $file, $true)
        $bindings = $entries | Where-Object Name -CEQ 'Microsoft.iOS.dll'
        $stream = [IO.MemoryStream]::new()
        try {
            $inputStream = $bindings.Open()
            try { $inputStream.CopyTo($stream) } finally { $inputStream.Dispose() }
            $stream.Position = 0
            $pe = [System.Reflection.PortableExecutable.PEReader]::new($stream)
            try {
                $metadata = [System.Reflection.Metadata.PEReaderExtensions]::GetMetadataReader($pe)
                $imports = foreach ($handle in $metadata.MethodDefinitions) {
                    $method = $metadata.GetMethodDefinition($handle)
                    if (!($method.Attributes -band [Reflection.MethodAttributes]::PinvokeImpl)) { continue }
                    $import = $method.GetImport()
                    if ($metadata.GetString($metadata.GetModuleReference($import.Module).Name) -ceq '__Internal') {
                        $metadata.GetString($import.Name)
                    }
                }
            } finally { $pe.Dispose() }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    $setup = & $Objdump --disassemble-symbols=__ZL5setupv $file
    if ($LASTEXITCODE -or !($setup -match '\bbl\s+0x[0-9a-f]+\s+<_xamarin_initialize_dynamic_registrar>')) {
        throw 'The iOS setup callback must initialize the dynamic registrar before UIKit starts.'
    }
    $exports = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    & $Objdump --macho --exports-trie $file | ForEach-Object {
        if ($_ -match '^0x[0-9a-f]+\s+_(\S+)$') { [void]$exports.Add($Matches[1]) }
    }
    if ($LASTEXITCODE -or !$imports) { throw 'Cannot compare Microsoft.iOS imports and native exports.' }
    $missing = @($imports | Sort-Object -Unique -CaseSensitive | Where-Object { !$exports.Contains($_) })
    if ($missing.Count) { throw "Missing Microsoft.iOS bindings in the main executable: $($missing -join ', ')" }
} finally {
    Remove-Item -LiteralPath $file
}
