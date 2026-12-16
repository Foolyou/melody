[CmdletBinding()]
param(
    [Parameter(Mandatory)] [ValidateSet('quic','wss')] [string] $Protocol,
    [switch] $UsbAndroid,
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (!$IsWindows -or !$env:MELODY_QA_ENDPOINT -or !(Test-Path -LiteralPath $env:MELODY_QA_ENDPOINT -PathType Leaf)) {
    throw 'Use Windows and a private endpoint file for the isolated Server'
}
if ($env:MELODY_QA_AVD -or $env:MELODY_QA_LAN -or $env:MELODY_QA_USB) {
    throw 'Keep emulator, LAN and external Server tests separate'
}
$serial = $env:ANDROID_SERIAL
function Assert-MelodyHandset {
    if ($serial -cnotmatch '^[a-zA-Z0-9_-]{4,100}$' -or $serial -match '^emulator-') {
        throw 'Explicitly select the authorized USB handset'
    }
    $actual = adb -d get-serialno 2>$null
    if ($LASTEXITCODE -or !$actual -or $actual.Trim() -cne $serial) {
        throw 'A single matching USB handset is required'
    }
    foreach ($name in @('ro.kernel.qemu', 'ro.boot.qemu', 'ro.product.cpu.abi')) {
        $value = (adb -s $serial shell getprop $name 2>$null) -join ''
        $expected = if ($name -eq 'ro.product.cpu.abi') { '^arm64-v8a$' } else { '^0?$' }
        if ($LASTEXITCODE -or $value -cnotmatch $expected) { throw 'Expected an ARM64 handset' }
    }
}
function Assert-MelodyProbe {
    Assert-MelodyHandset
    $copy = adb -s $serial shell sha256sum $remote 2>$null
    if ($LASTEXITCODE -or !$copy -or !$copy.StartsWith("$hash ")) { throw 'Unexpected probe' }
}
function Invoke-MelodyServerTest {
    cargo test --release --target-dir target/windows --locked -p melody-engine --test latency -- --ignored --nocapture
    if ($LASTEXITCODE) { throw 'External Server receipt test failed' }
}
if ($UsbAndroid) { Assert-MelodyHandset }
$previousProtocol = $env:MELODY_QA_PROTOCOL
$previousOffline = $env:CARGO_NET_OFFLINE
$previousTarget = $env:CARGO_TARGET_DIR
$previousEndpoint = $env:MELODY_QA_ENDPOINT
$endpoint = (Get-Item -LiteralPath $previousEndpoint).FullName
Push-Location -LiteralPath $root
try {
    $env:MELODY_QA_ENDPOINT = $endpoint
    $env:MELODY_QA_PROTOCOL = $Protocol.ToLowerInvariant()
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    & ./scripts/build-crypto-windows.ps1 -Offline:$Offline
    if (!$UsbAndroid) {
        Invoke-MelodyServerTest
        return
    }
    & ./scripts/package-android.ps1 -Offline:$Offline -Abi arm64-v8a -ReceiptProbe
    $probe = Join-Path $root 'target/nsh-build/aarch64-linux-android/release/examples/latency_peer'
    $hash = (Get-FileHash -LiteralPath $probe).Hash.ToLowerInvariant()
    $remote = "/data/local/tmp/melody-receipts-$hash"
    Assert-MelodyHandset
    adb -s $serial shell "test ! -e $remote && test ! -L $remote" 2>$null
    if ($LASTEXITCODE) { throw 'Probe path in use' }
    adb -s $serial push $probe $remote *> $null
    if ($LASTEXITCODE) { throw 'Cannot stage test' }
    try {
        Assert-MelodyProbe
        adb -s $serial shell chmod 700 $remote 2>$null
        if ($LASTEXITCODE) { throw 'Cannot run probe' }
        $env:MELODY_QA_USB = $hash
        Invoke-MelodyServerTest
    } finally {
        $env:MELODY_QA_USB = $null
        Assert-MelodyProbe
        adb -s $serial shell rm -f $remote 2>$null
        if ($LASTEXITCODE) { throw 'Cannot remove probe' }
        adb -s $serial shell test ! -e $remote 2>$null
        if ($LASTEXITCODE) { throw 'Probe still present' }
    }
} finally {
    $env:MELODY_QA_PROTOCOL = $previousProtocol
    $env:CARGO_NET_OFFLINE = $previousOffline
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:MELODY_QA_ENDPOINT = $previousEndpoint
    Pop-Location
}
