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
