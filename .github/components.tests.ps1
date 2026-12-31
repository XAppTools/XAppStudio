#requires -Version 7.2
# Use a disposable Git remote and permit file transport only.
$ErrorActionPreference = 'Stop'
$root = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ("xapp-components-" + [guid]::NewGuid()))).FullName
$remote = Join-Path $root 'remote'
$oldConfig = $env:GIT_CONFIG_GLOBAL
$oldProtocol = $env:GIT_ALLOW_PROTOCOL
try {
    $env:GIT_CONFIG_GLOBAL = Join-Path $root 'gitconfig'
    $env:GIT_ALLOW_PROTOCOL = 'file'
    git init -q -b main $remote
    if ($LASTEXITCODE) { throw 'Cannot create test remote' }
    $uri = [Uri]::new($remote).AbsoluteUri
    git config --file $env:GIT_CONFIG_GLOBAL "url.$uri.insteadOf" https://github.com/XAppTools/xsample.git
    if ($LASTEXITCODE) { throw 'Cannot configure the test remote' }
    foreach ($value in 'first','second') {
        Set-Content -LiteralPath "$remote/example" -Value $value
        git -C $remote add example
        git -C $remote -c user.name=Test -c user.email=test@example.invalid commit -qm $value
        if ($LASTEXITCODE) { throw 'Cannot create fixture commit' }
    }
    $first = git -C $remote rev-parse 'HEAD~1'
    $second = git -C $remote rev-parse HEAD
    git -C $remote switch -q -c validation
    Set-Content -LiteralPath "$remote/example" -Value 'validation'
    git -C $remote add example
    git -C $remote -c user.name=Test -c user.email=test@example.invalid commit -qm validation
    if ($LASTEXITCODE) { throw 'Cannot create validation commit' }
    $validation = git -C $remote rev-parse HEAD
    git -C $remote switch -q main
    foreach ($mode in 'locked','latest','validation') {
        $app = Join-Path $root "$mode/XAppStudio"
        $component = Join-Path $root "$mode/xsample"
        [void][IO.Directory]::CreateDirectory($app)
        Copy-Item -LiteralPath "$PSScriptRoot/../components.ps1" -Destination $app
        $pinned = if ($mode -eq 'validation') { $validation } else { $first }
        Set-Content -LiteralPath "$app/components.lock" -Value "$pinned xsample"
        if ($mode -eq 'latest') {
            & "$app/components.ps1" -Latest
            $expected = $second
        } else {
            & "$app/components.ps1" -Locked
            $expected = $pinned
        }
        & "$app/components.ps1" -Locked
        if ((git -C $component rev-parse HEAD) -ne $expected -or
            (Get-Content "$app/components.lock") -ne "$expected xsample") { throw "Incorrect $mode revision" }
        Set-Content "$component/example" 'local edit'
        & "$app/components.ps1"
        $rejected = $false
        try { & "$app/components.ps1" -Locked } catch { $rejected = $_.Exception.Message -like 'Expected clean xsample*' }
        if (!$rejected -or (Get-Content "$component/example") -ne 'local edit') { throw 'Local edit was lost or accepted in locked mode' }
    }
} finally {
    $env:GIT_CONFIG_GLOBAL = $oldConfig
    $env:GIT_ALLOW_PROTOCOL = $oldProtocol
    if ((Split-Path $root -Parent) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        (Split-Path $root -Leaf) -like 'xapp-components-*') {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
