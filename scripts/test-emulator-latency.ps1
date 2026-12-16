[CmdletBinding()]
param([switch]$Offline, [switch]$PrivateLan)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$serial = $env:ANDROID_SERIAL
$avd = $env:MELODY_QA_AVD
if (!$IsWindows -or $serial -cnotmatch '^emulator-[0-9]+$' -or !$avd -or !$env:MELODY_QA_GATEWAY) {
    throw 'Windows, an explicit emulator, AVD name and private gateway are required'
}
function Assert-MelodyEmulator {
    $name = adb -s $serial shell getprop ro.boot.qemu.avd_name
    if ($LASTEXITCODE -or !$name -or $name.Trim() -cne $avd) { throw 'Select the dedicated test emulator' }
}
Assert-MelodyEmulator
if ($PrivateLan -and $env:MELODY_QA_ENDPOINT) {
    throw 'Test the private host adapter and external Server separately'
}
$previousAdapter = $env:MELODY_QA_LAN
Push-Location -LiteralPath $root
try {
    $env:MELODY_QA_LAN = if ($PrivateLan) { '1' } else { '0' }
    & ./scripts/package-android.ps1 -Offline:$Offline -ReceiptProbe
    & ./scripts/build-crypto-windows.ps1 -Offline:$Offline
    $probe = Join-Path $root 'target/nsh-build/x86_64-linux-android/release/examples/latency_peer'
    $remote = '/data/local/tmp/melody-receipts'
    Assert-MelodyEmulator
    adb -s $serial shell test ! -e $remote
    if ($LASTEXITCODE) { throw 'Probe path in use' }
    try {
        adb -s $serial push $probe $remote *> $null
        if ($LASTEXITCODE) { throw 'Cannot stage test' }
        $hash = (Get-FileHash -LiteralPath $probe).Hash.ToLowerInvariant()
        $copy = adb -s $serial shell sha256sum $remote
        if ($LASTEXITCODE -or !$copy.StartsWith("$hash ")) { throw 'Unexpected probe' }
        adb -s $serial shell chmod 700 $remote
        if ($LASTEXITCODE) { throw 'Cannot run probe' }
        cargo test --release --target-dir target/windows --locked -p melody-engine --test latency -- --ignored --nocapture
        if ($LASTEXITCODE) { throw 'Receipt test failed' }
    } finally {
        Assert-MelodyEmulator
        adb -s $serial shell rm -f $remote
        if ($LASTEXITCODE) { throw 'Cannot remove probe' }
    }
} finally {
    $env:MELODY_QA_LAN = $previousAdapter
    Pop-Location
}
