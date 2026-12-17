[CmdletBinding()]
param(
    [ValidateSet('Check','Build','Lint','Compile','Test')] [string] $Mode = 'Check',
    [ValidatePattern('^[a-z0-9_-]+$')] [string] $Package,
    [switch] $Offline,
    [switch] $Parallel
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if ($Parallel -and ($Mode -ne 'Test' -or $Package)) { throw 'Parallel mode runs the complete test workspace' }

function Get-MelodyTestRunner {
    $version = '0.9.154'
    $directory = Join-Path $root "target/tools/nextest-$version"
    $exe = Join-Path $directory 'cargo-nextest.exe'
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) {
        if ($Offline) { throw 'Run the parallel test mode once online to prepare the test runner' }
        [void][IO.Directory]::CreateDirectory($directory)
        $zip = Join-Path $directory 'runner.zip'
        $url = "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$version/cargo-nextest-$version-x86_64-pc-windows-msvc.zip"
        Invoke-WebRequest -Uri $url -OutFile $zip -TimeoutSec 180
        if ((Get-FileHash -LiteralPath $zip).Hash -ne '5e12f72b603894c6e0a2b2b8c4421e1a3009633ff6ef49be8c85be61f43a9e83') {
            throw 'Unexpected nextest archive'
        }
        $archive = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            $entry = $archive.GetEntry('cargo-nextest.exe')
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $exe)
        } finally {
            $archive.Dispose()
        }
    }
    if ((Get-FileHash -LiteralPath $exe).Hash -ne '3302e2f3de5726677b6b3def268e56c9f584cebd4efe136999b227a22470f205') {
        throw 'Unexpected test runner'
    }
    $exe
}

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
        'Test' {
            if ($Parallel) {
                $runner = Get-MelodyTestRunner
                & $runner nextest run @options --test-threads 4 --retries 0 --no-tests fail --no-fail-fast
                if ($LASTEXITCODE) { throw 'Parallel tests failed' }
                cargo test @options --doc
            } else {
                cargo test @options
            }
        }
    }
    if ($LASTEXITCODE) { throw "Windows $Mode failed" }
} finally {
    Pop-Location
}
