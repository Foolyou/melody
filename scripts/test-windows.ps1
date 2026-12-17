[CmdletBinding()]
param(
    [ValidateSet('Check','Lint','Compile','Test')] [string] $Mode = 'Check',
    [ValidatePattern('^[a-z0-9_-]+$')] [string] $Package,
    [switch] $Offline
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    & (Join-Path $PSScriptRoot 'build-crypto-windows.ps1') -Offline:$Offline
    $options = @('--locked')
    if ($Package) { $options += @('-p', $Package) } else { $options += '--workspace' }
    if ($Offline) { $options += '--offline' }
    switch ($Mode) {
        'Check' { cargo check @options --all-targets }
        'Lint' { cargo clippy @options --all-targets -- -D warnings -A linker-messages }
        'Compile' { cargo test @options --no-run }
        'Test' { cargo test @options }
    }
    if ($LASTEXITCODE) { throw "Windows $Mode failed" }
} finally {
    Pop-Location
}
