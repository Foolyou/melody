$ErrorActionPreference='Stop'
foreach ($file in Get-ChildItem -LiteralPath "$PSScriptRoot/../pocket" -Filter '*.ps1') {
    $errors=$null
    [void][System.Management.Automation.Language.Parser]::ParseFile($file.FullName,[ref]$null,[ref]$errors)
    if ($errors) { throw "Invalid script: $($file.Name)" }
}
$homePath=Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
try {
    $runner={
        param($sandbox,$scripts)
        Set-Variable -Name HOME -Value $sandbox -Scope Local -Force
        $digest=& "$scripts/configure-relay.ps1" -Origin 'https://chat.example.org'
        . "$scripts/settings.ps1"
        $secret=$settings.bot | ConvertFrom-SecureString -AsPlainText
        $expected=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($secret))).ToLowerInvariant()
        if ($digest -cne $expected -or ($settings.pair|ConvertFrom-SecureString -AsPlainText).Length -ne 43) { throw 'Configuration mismatch' }
    }
    & $runner $homePath "$PSScriptRoot/../pocket"
} finally {
    if (Test-Path -LiteralPath $homePath) { Remove-Item -LiteralPath $homePath -Recurse -Force }
}
