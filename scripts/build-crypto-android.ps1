[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('x86_64-linux-android','aarch64-linux-android')] [string] $Target,
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$build = Join-Path $PSScriptRoot 'build-crypto-android.sh'
$destination = Join-Path $root "target/android-crypto/$Target"
$receipt = Join-Path $destination 'source.sha256'
$tag = $Target.Replace('-', '_').ToUpperInvariant()
$old = $env:WSLENV
Push-Location -LiteralPath $root
try {
    $cargoArgs = @('metadata','--locked','--format-version','1','--filter-platform',$Target)
    if ($Offline) { $cargoArgs += '--offline' }
    $metadata = cargo @cargoArgs | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE) { throw 'Cannot resolve locked dependencies' }
    $package = @($metadata.packages | Where-Object name -eq 'openssl-src')
    if ($package.Count -ne 1) { throw 'Expected a single OpenSSL version' }
    $version = $package[0].version
    if (!([IO.File]::ReadAllText((Join-Path $root 'packaging/android/runner.lock')).Contains("name = `"openssl-src`"`nversion = `"$version`""))) {
        throw 'The runner and workspace need the same OpenSSL source'
    }
    $stamp = (Get-FileHash -LiteralPath $build).Hash + (Get-FileHash -LiteralPath $PSCommandPath).Hash + $version
    if (!(Test-Path -LiteralPath $receipt) -or [IO.File]::ReadAllText($receipt) -ne $stamp) {
        $env:MELODY_CRYPTO_SOURCE = Join-Path (Split-Path -Parent $package[0].manifest_path) 'openssl'
        $env:MELODY_CRYPTO_OUTPUT = $destination
        $env:MELODY_CRYPTO_TARGET = $Target
        if ($IsWindows) {
            $env:WSLENV = "MELODY_CRYPTO_SOURCE/p:MELODY_CRYPTO_OUTPUT/p:MELODY_CRYPTO_TARGET:MELODY_NDK_LINUX:" + $old
            [IO.File]::ReadAllText($build) | wsl.exe --exec bash -c 'tr -d "\r" | bash -s'
        } else {
            bash $build
        }
        if ($LASTEXITCODE) { throw 'Build requires Linux or WSL, Perl, Make and the Linux NDK 27.1.12297006' }
        [IO.File]::WriteAllText($receipt, $stamp)
    }
    foreach ($library in @('lib/libssl.a','lib/libcrypto.a','include/openssl/ssl.h')) {
        if (!(Test-Path -LiteralPath (Join-Path $destination $library))) { throw 'Missing Android crypto build output' }
    }
    [Environment]::SetEnvironmentVariable("${tag}_OPENSSL_DIR",$destination)
    [Environment]::SetEnvironmentVariable("${tag}_OPENSSL_NO_VENDOR",'1')
    [Environment]::SetEnvironmentVariable("${tag}_OPENSSL_STATIC",'1')
} finally {
    $env:WSLENV = $old
    Remove-Item Env:MELODY_CRYPTO_SOURCE,Env:MELODY_CRYPTO_OUTPUT,Env:MELODY_CRYPTO_TARGET -ErrorAction SilentlyContinue
    Pop-Location
}
