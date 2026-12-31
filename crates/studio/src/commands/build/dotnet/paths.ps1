# MSBuild and binding archives can use either path separator on both hosts.
function Resolve-BundlePath([string]$Root, [string]$Name) {
    $name = $Name.Replace('\', '/')
    if (!$name -or $name -match '^(?:/|[A-Za-z]:)') { throw "Invalid bundle path $Name" }
    $dest = [IO.Path]::GetFullPath($name, $Root)
    $relative = [IO.Path]::GetRelativePath($Root, $dest)
    if ($relative -eq '.' -or $relative -match '^\.\.([\\/]|$)' -or [IO.Path]::IsPathRooted($relative)) {
        throw "Invalid bundle path $Name"
    }
    return $dest
}

# MSBuild reports Link relative to the project, even for an absolute prefix.
function Get-ResourcePrefixes([string]$ResourcePrefix, [string]$ProjectDirectory) {
    foreach ($prefix in ($ResourcePrefix -split ';')) {
        if (!$prefix) { continue }
        $full = [IO.Path]::GetFullPath($prefix.Replace('\', '/'), $ProjectDirectory)
        $relative = [IO.Path]::GetRelativePath($ProjectDirectory, $full).Replace('\', '/').TrimEnd('/')
        if ($relative -ne '.') { $relative }
    }
}

# LogicalName takes precedence over the SDK's resource directory prefixes.
function Get-BundleResourceName($Item, [string[]]$ResourcePrefixes) {
    if ($Item.LogicalName) { return $Item.LogicalName.Replace('\', '/') }
    $name = if ($Item.Link) { $Item.Link } else { $Item.Identity }
    $name = $name.Replace('\', '/') -replace '^(?:\./)+', ''
    $comparison = if ($IsWindows) { [StringComparison]::OrdinalIgnoreCase } else { [StringComparison]::Ordinal }
    foreach ($prefix in $ResourcePrefixes) {
        if ($name.StartsWith("$prefix/", $comparison)) {
            return $name.Substring($prefix.Length + 1)
        }
    }
    return $name
}

# A source can be both Content and a default BundleResource. Copy it once.
function Copy-BundleResources([string]$App, $Items, [string[]]$ResourcePrefixes) {
    $comparer = if ($IsWindows) { [StringComparer]::OrdinalIgnoreCase } else { [StringComparer]::Ordinal }
    $copied = [Collections.Generic.Dictionary[string,string]]::new($comparer)
    foreach ($item in $Items) {
        $relative = Get-BundleResourceName $item $ResourcePrefixes
        $dest = Resolve-BundlePath $App $relative
        $source = $item.FullPath
        if ($copied.ContainsKey($dest) -and $comparer.Equals($copied[$dest], $source)) { continue }
        if (Test-Path -LiteralPath $dest) { throw "Duplicate bundle resource $relative" }
        New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
        Copy-Item -LiteralPath $source -Destination $dest
        $copied.Add($dest, $source)
    }
}

# The stock iOS template declares its icon set in the source plist.
function Get-AppIconName([string]$AppIcon, [System.Xml.XmlElement]$Info) {
    if ($AppIcon) { return $AppIcon }
    $legacy = $Info.SelectSingleNode("key[.='XSAppIconAssets']/following-sibling::*[1][self::string]")
    if ($legacy) { return [IO.Path]::GetFileNameWithoutExtension($legacy.InnerText.Replace('\', '/')) }
}
