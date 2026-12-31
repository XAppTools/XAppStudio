#requires -Version 7.2
[CmdletBinding(DefaultParameterSetName='Develop')]
param(
    [Parameter(ParameterSetName='Latest')][switch]$Latest,
    [Parameter(ParameterSetName='Locked')][switch]$Locked
)

$ErrorActionPreference = 'Stop'
$lock = Join-Path $PSScriptRoot 'components.lock'
$parent = Split-Path -Parent $PSScriptRoot
$revisions = [ordered]@{}
foreach ($line in Get-Content -LiteralPath $lock) {
    if ($line -cnotmatch '^([0-9a-f]{40}) (x[a-z0-9]+)$' -or $revisions.Contains($Matches[2])) {
        throw "Invalid or duplicate component in $lock. Expected a full Git commit and a repository name."
    }
    $revisions[$Matches[2]] = $Matches[1]
}
if (!$revisions.Count) { throw "Empty component list in $lock" }

foreach ($name in @($revisions.Keys)) {
    $dir = Join-Path $parent $name
    $url = "https://github.com/XAppTools/$name.git"
    $ref = $revisions[$name]
    if (Test-Path -LiteralPath $dir) {
        if ($Latest) { throw "Use -Latest in a fresh checkout. $dir already exists." }
        if (!(Test-Path -LiteralPath "$dir/.git")) { throw "Expected a Git checkout at $dir" }
        $head = git -C $dir rev-parse HEAD
        if ($LASTEXITCODE) { throw "Cannot read HEAD in $dir" }
        $changes = git -C $dir status --porcelain
        if ($LASTEXITCODE) { throw "Cannot inspect $dir" }
        if ($head -ne $ref -or $changes) {
            if ($Locked) { throw "Expected clean $name at $ref. Use a fresh checkout." }
            Write-Warning "Using local $name at $head with its working tree. Locked revision is $ref."
        }
        continue
    }

    git clone --quiet --single-branch --branch main --no-checkout $url $dir
    if ($LASTEXITCODE) { throw "Cannot clone $url into $dir" }
    if ($Latest) {
        $ref = git -C $dir rev-parse refs/remotes/origin/main
        if ($LASTEXITCODE) { throw "Cannot resolve main in $dir" }
        $revisions[$name] = $ref
    }
    git -C $dir cat-file -e "$ref^{commit}" 2>$null
    if ($LASTEXITCODE) {
        git -C $dir fetch --quiet origin $ref
        if ($LASTEXITCODE) { throw "Cannot fetch published revision $ref for $name" }
    }
    git -C $dir checkout --quiet --detach $ref
    if ($LASTEXITCODE) { throw "Cannot check out $name at $ref" }
    Write-Host "$name $ref"
}

if ($Latest) {
    $lines = foreach ($name in $revisions.Keys) { "$($revisions[$name]) $name" }
    [IO.File]::WriteAllText($lock, ($lines -join "`n") + "`n")
}
