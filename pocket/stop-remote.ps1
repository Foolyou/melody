$ErrorActionPreference='Stop'
. "$PSScriptRoot/settings.ps1"
$dir=Join-Path $HOME ('.melody-pocket/'+([uri]$settings.origin).Authority.Replace(':','-'))
if ($settings.dataDir) { $dir=Join-Path (Join-Path $HOME '.melody-pocket') $settings.dataDir }
if (Test-Path -LiteralPath $dir) {
    [IO.File]::WriteAllText((Join-Path $dir 'remote.stop'), 'stop')
}
