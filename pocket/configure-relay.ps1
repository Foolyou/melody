param([Parameter(Mandatory)][string]$Origin)
$ErrorActionPreference='Stop'
if (!$IsWindows -or $Origin -cnotmatch '^https://[a-z0-9.-]+(:[0-9]{1,5})?$' -or ([uri]$Origin).GetLeftPart('Authority') -cne $Origin) { throw 'Expected a canonical HTTPS origin on Windows.' }
$folder=Join-Path $HOME '.melody-pocket'
[void][IO.Directory]::CreateDirectory($folder)
$path=Join-Path $folder 'relay.xml'
function New-RelaySecret {
    $s=[Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)).TrimEnd('=').Replace('+','-').Replace('/','_')
    ConvertTo-SecureString $s -AsPlainText -Force
}
if (!(Test-Path -LiteralPath $path)) {
    $settings=@{origin=$Origin;bot=New-RelaySecret;pair=New-RelaySecret;dataDir='relay'}
    $settings|Export-Clixml -LiteralPath $path -NoClobber
}
. "$PSScriptRoot/settings.ps1"
if ($settings.origin -cne $Origin) { throw 'Different relay already configured' }
$bytes=[Text.Encoding]::UTF8.GetBytes(($settings.bot|ConvertFrom-SecureString -AsPlainText))
[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
