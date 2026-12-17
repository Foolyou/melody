[CmdletBinding()]
param(
    [ValidateSet('Check','Build','Lint','Compile','Test')] [string] $Mode = 'Check',
    [ValidatePattern('^[a-z0-9_-]+$')] [string] $Package,
    [switch] $Offline
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $options = @('--locked')
    if ($Package) { $options += @('-p', $Package) } else { $options += '--workspace' }
    if ($Offline) { $options += '--offline' }
    $native = $true
    if ($Package) {
        $tree = cargo tree @options --prefix none --format '{p}'
        if ($LASTEXITCODE) { throw 'Cannot resolve selected test dependencies' }
        $native = [bool]($tree -match '^openssl-sys ')
    }
    if ($native) { & (Join-Path $PSScriptRoot 'build-crypto-windows.ps1') -Offline:$Offline }
    switch ($Mode) {
        'Check' { cargo check @options --all-targets }
        'Build' { cargo build @options }
        'Lint' { cargo clippy @options --all-targets -- -D warnings -A linker-messages }
        'Compile' { cargo test @options --no-run }
        'Test' { cargo test @options }
    }
    if ($LASTEXITCODE) { throw "Windows $Mode failed" }
} finally {
    Pop-Location
}
