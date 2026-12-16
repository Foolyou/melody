[CmdletBinding()]
param(
    [ValidateSet('x86_64','arm64-v8a')] [string] $Abi = 'x86_64',
    [switch] $Offline,
    [switch] $ReceiptProbe
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$target = if ($Abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
$tag = $target.Replace('-', '_')
$targetKey = $tag.ToUpperInvariant()
$hostTag = if ($IsWindows) { 'windows-x86_64' } else { 'linux-x86_64' }
$env:ANDROID_NDK_HOME = Join-Path $env:ANDROID_HOME 'ndk/27.1.12297006'
$bin = Join-Path $env:ANDROID_NDK_HOME "toolchains/llvm/prebuilt/$hostTag/bin"
if (!(Test-Path -LiteralPath $bin)) { throw 'Install Android NDK 27.1.12297006' }
$ext = if ($IsWindows) { '.cmd' } else { '' }
$cc = Join-Path $bin ($target + '26-clang' + $ext)
$cxx = Join-Path $bin ($target + '26-clang++' + $ext)
[Environment]::SetEnvironmentVariable("CC_$tag", $cc)
[Environment]::SetEnvironmentVariable("CXX_$tag", $cxx)
foreach ($tool in @('ar','ranlib')) {
    $name = "llvm-$tool" + $(if ($IsWindows) { '.exe' } else { '' })
    $path = Join-Path $bin $name
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Android NDK utility missing ($name)" }
    [Environment]::SetEnvironmentVariable("$($tool.ToUpperInvariant())_$tag", $path)
}
[Environment]::SetEnvironmentVariable("CARGO_TARGET_$($targetKey)_LINKER", $cc)
[Environment]::SetEnvironmentVariable("CARGO_TARGET_$($targetKey)_RUSTFLAGS", "--remap-path-prefix=$HOME=/build --remap-path-prefix=$($HOME.Replace('\','/'))=/build")
$env:CARGO_TARGET_DIR = Join-Path $root 'target/nsh-build'
$env:CARGO_PROFILE_RUNNER_OPT_LEVEL = '1'
$env:CARGO_PROFILE_RUNNER_CODEGEN_UNITS = '16'
$env:CARGO_PROFILE_RUNNER_LTO = 'off'
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
& (Join-Path $PSScriptRoot 'build-crypto-android.ps1') -Target $target -Offline:$Offline
if ($ReceiptProbe) {
    Push-Location -LiteralPath $root
    try {
        cargo build --release --target $target --locked -p melody-engine --example latency_peer
        if ($LASTEXITCODE) { throw 'Receipt probe build failed' }
        $probe = Join-Path $env:CARGO_TARGET_DIR "$target/release/examples/latency_peer"
        & (Join-Path $PSScriptRoot 'check-artifacts.ps1') -Path $probe
    } finally {
        Pop-Location
    }
    return
}
$runner = Join-Path $root 'packaging/android/runner.lock'
$dir = Join-Path $root 'apps/melody'
$workspace = Join-Path $dir '.nsh/rust-describe'
[IO.Directory]::CreateDirectory($workspace) | Out-Null
$lock = Join-Path $workspace 'Cargo.lock'
Copy-Item -LiteralPath $runner -Destination $lock -Force
Push-Location -LiteralPath $dir
try {
    nsh package --target android --abi $Abi
    if ($LASTEXITCODE) { throw 'NSH build failed' }
    if ((Get-FileHash $runner).Hash -ne (Get-FileHash $lock).Hash) { throw 'Review the generated runner lockfile' }
    $apk = Join-Path $dir '.nsh/out/Melody.apk'
    $apksigner = Get-ChildItem (Join-Path $env:ANDROID_HOME 'build-tools') -Directory |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName ('apksigner' + $(if ($IsWindows) { '.bat' } else { '' })) } |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (!$apksigner) { throw 'Android build tools unavailable' }
    & $apksigner verify --verbose $apk
    if ($LASTEXITCODE) { throw 'APK verification failed' }
    & (Join-Path $PSScriptRoot 'check-android.ps1') -Apk $apk -BuildTools (Split-Path -Parent $apksigner)
    & (Join-Path $PSScriptRoot 'check-artifacts.ps1') -Path $apk
    $out = [IO.Directory]::CreateDirectory((Join-Path $root 'artifacts')).FullName
    $dest = Join-Path $out "Melody-android-$Abi-test.apk"
    Copy-Item -LiteralPath $apk -Destination $dest -Force
    '{0}  {1}' -f (Get-FileHash $dest).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($dest)
} finally {
    Pop-Location
}
