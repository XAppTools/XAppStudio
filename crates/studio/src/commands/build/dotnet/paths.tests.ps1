#requires -Version 7.2
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/paths.ps1"
$root = Join-Path ([IO.Path]::GetTempPath()) 'App Test.app'
foreach ($resource in 'Images\icon.png', 'Images/icon.png', 'Other/../Images/icon.png') {
    if ((Resolve-BundlePath $root $resource) -cne (Join-Path $root 'Images/icon.png')) {
        throw "Incorrect resource path for $resource"
    }
}
$invalid = @('.', '..', '../out', '..\out', 'Images/../../out', '/tmp/out', 'C:\out', '../App Test.app2/out')
if ($IsLinux) { $invalid += '../app test.app/out' }
foreach ($resource in $invalid) {
    try {
        Resolve-BundlePath $root $resource
        throw "Unexpected acceptance of $resource"
    } catch {
        if ($_.Exception.Message -notlike 'Invalid bundle path *') { throw }
    }
}
