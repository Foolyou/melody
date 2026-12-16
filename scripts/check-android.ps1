[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Apk,
    [Parameter(Mandatory)] [string] $BuildTools
)
$ErrorActionPreference = 'Stop'
$aapt = Join-Path $BuildTools $(if ($IsWindows) { 'aapt.exe' } else { 'aapt' })

function Read-MelodyApk([string] $Kind, [string] $File) {
    $arguments = @('dump', $Kind, $Apk)
    if ($File) { $arguments += $File }
    $rows = & $aapt @arguments
    if ($LASTEXITCODE -or !$rows) { throw "Cannot inspect Android $Kind" }
    $rows -join [Environment]::NewLine
}

$manifest = Read-MelodyApk xmltree AndroidManifest.xml
if ($manifest -notmatch 'android:allowBackup\(\w+\)=\(type 0x12\)0x0\b' -or
    $manifest -match 'android:(debuggable|usesCleartextTraffic)\(\w+\)=\(type 0x12\)0x[fF]+') {
    throw 'APK must disable system backup, debugging and cleartext traffic'
}
if ($manifest -notmatch 'android:dataExtractionRules\(\w+\)=@(0x[\da-f]+)\b') {
    throw 'Expected explicit Android data extraction rules'
}
$id = $Matches[1]
$resources = Read-MelodyApk resources
if (!$resources.Contains("resource $id dev.melody.workstation:xml/nsh_data_extraction_rules:")) {
    throw 'Unexpected data extraction resource'
}
$rules = Read-MelodyApk xmltree res/xml/nsh_data_extraction_rules.xml
$targets = $rules -split '(?m)^  E: '
if ($targets.Count -ne 3 -or $targets[1] -notmatch '^cloud-backup ' -or $targets[2] -notmatch '^device-transfer ') {
    throw 'Check cloud backup and device transfer rules'
}
foreach ($scope in $targets[1..2]) {
    $entries = $scope -split '(?m)^    E: '
    $domains = foreach ($entry in $entries | Select-Object -Skip 1) {
        if ($entry -notmatch '^exclude ' -or $entry -notmatch 'A: path="\."' -or $entry -notmatch 'A: domain="([a-z_]+)"') {
            throw 'All extraction rules must exclude complete directories'
        }
        $Matches[1]
    }
    $expected = 'root','file','database','sharedpref','external','device_root','device_file','device_database','device_sharedpref'
    if (!$domains -or (Compare-Object $expected $domains)) { throw 'Incomplete Android backup exclusions' }
}
$permissions = Read-MelodyApk permissions
$requested = [regex]::Matches($permissions, "uses-permission[^:]*: name='android\.permission\.([A-Z_]+)'") | ForEach-Object { $_.Groups[1].Value }
if (!$requested -or (Compare-Object @('INTERNET','ACCESS_NETWORK_STATE','CAMERA') $requested)) {
    throw 'Review changed Android permissions'
}
'Verified Android permissions and backup exclusions'
