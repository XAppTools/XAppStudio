# Use the native assets selected by NuGet for the device target.
function Get-NativePackageReferences($Assets, [string]$TargetFramework) {
    $target = "$TargetFramework/ios-arm64"
    if (!$Assets.targets.Contains($target)) { throw "Restore the project for $target." }
    foreach ($entry in $Assets.targets[$target].GetEnumerator()) {
        if ($entry.Value.type -ne 'package' -or !$entry.Value.native) { continue }
        $library = $Assets.libraries[$entry.Key]
        if (!$library.path) { throw "Missing package path for $($entry.Key). Restore the project." }
        foreach ($file in $entry.Value.native.Keys) {
            if ($file -match '^(.+\.framework)/Info\.plist$') {
                $relative = $Matches[1]
            } elseif ($file -match '\.framework/' -or $file -notmatch '\.(a|dylib)$') {
                continue
            } else {
                $relative = $file
            }
            $path = $null
            foreach ($packageRoot in $Assets.packageFolders.Keys) {
                $package = Resolve-BundlePath $packageRoot $library.path
                $candidate = Resolve-BundlePath $package $relative
                if (Test-Path -LiteralPath $candidate) { $path = $candidate; break }
            }
            if (!$path) { throw "Missing native asset $relative in $($entry.Key). Restore the package." }
            @{path=$path; force=$false}
        }
    }
}

# MSBuild items and binding manifests expose the same framework metadata.
function Get-NativeFrameworkArguments($Reference) {
    foreach ($framework in ($Reference.Frameworks -split '\s+')) {
        if ($framework) { '-framework'; $framework }
    }
    foreach ($framework in ($Reference.WeakFrameworks -split '\s+')) {
        if ($framework) { '-weak_framework'; $framework }
    }
    if ($Reference.LinkerFlags) { throw "Unrecognized native reference linker flags: $($Reference.LinkerFlags)" }
}
