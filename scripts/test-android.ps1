[CmdletBinding()]
param(
    [Parameter(Mandatory)] [ValidateSet('x86_64','arm64-v8a')] [string] $Abi,
    [string] $Apk = (Join-Path $PSScriptRoot "../artifacts/Melody-android-$Abi-test.apk"),
    [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $ExpectedSha256
)
$ErrorActionPreference = 'Stop'
$Apk = (Resolve-Path -LiteralPath $Apk).Path
if ($PSBoundParameters.ContainsKey('ExpectedSha256')) {
    if ((Get-FileHash -LiteralPath $Apk -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'APK differs from the recorded build'
    }
    'Verified APK against the recorded build digest'
}
$zip = [IO.Compression.ZipFile]::OpenRead($Apk)
try {
    $platforms = @($zip.Entries | ForEach-Object {
        if ($_.FullName -match '^lib/([^/]+)/[^/]+\.so$') { $Matches[1] }
    } | Sort-Object -Unique)
    if ($platforms.Count -ne 1 -or $platforms[0] -cne $Abi) { throw 'Unexpected APK architecture' }
} finally {
    $zip.Dispose()
}
$apksigner = Get-ChildItem (Join-Path $env:ANDROID_HOME 'build-tools') -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName ('apksigner' + $(if ($IsWindows) { '.bat' } else { '' })) } |
    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$apksigner) { throw 'Android build tools unavailable' }
& $apksigner verify --verbose $Apk
if ($LASTEXITCODE) { throw 'APK verification failed' }
& (Join-Path $PSScriptRoot 'check-android.ps1') -Apk $Apk -BuildTools (Split-Path -Parent $apksigner)
& (Join-Path $PSScriptRoot 'check-artifacts.ps1') -Path $Apk
