$ErrorActionPreference='Stop'
Set-Location -LiteralPath $PSScriptRoot
. "$PSScriptRoot/settings.ps1"
if ($settings.dataDir) { $env:POCKET_HOME=Join-Path (Join-Path $HOME '.melody-pocket') $settings.dataDir }
$env:POCKET_URL=$settings.origin+'/pocket/'
$env:POCKET_BOT_TOKEN=$settings.bot|ConvertFrom-SecureString -AsPlainText
$env:POCKET_PAIR=$settings.pair|ConvertFrom-SecureString -AsPlainText
try {
    node host.mjs
    if ($LASTEXITCODE -ne 0) { throw 'Remote bot stopped.' }
} finally {
    Remove-Item Env:POCKET_URL,Env:POCKET_PAIR,Env:POCKET_BOT_TOKEN -ErrorAction SilentlyContinue
}
