[CmdletBinding()]
param(
    [string] $Compiler = 'ISCC.exe',
    [string] $BuildDirectory = 'target/windows',
    [switch] $Offline,
    [switch] $CompileOnly
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
$flags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    if (!$CompileOnly) {
        $compilerPath = (Get-Command -Name $Compiler -CommandType Application -ErrorAction Stop).Source
    }
    & (Join-Path $PSScriptRoot 'build-crypto-windows.ps1') -Offline:$Offline
    $sources = @($root, $env:USERPROFILE, $root.Replace('\', '/'), $env:USERPROFILE.Replace('\', '/'))
    $env:CARGO_ENCODED_RUSTFLAGS = ($sources | Select-Object -Unique | ForEach-Object { "--remap-path-prefix=$_=/build" }) -join [char]31
    $options = @('build', '--release', '--locked', '--target-dir', $BuildDirectory, '-p', 'melody', '-p', 'melody-app')
    if ($Offline) { $options += '--offline' }
    cargo @options
    if ($LASTEXITCODE) { throw 'Windows build failed' }
    if ($CompileOnly) { return }
    $version = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "(\d+\.\d+\.\d+)"$').Matches.Groups[1].Value
    if (!$version) { throw 'Missing package version' }
    $source = (Resolve-Path -LiteralPath (Join-Path $BuildDirectory 'release')).Path
    $out = [IO.Directory]::CreateDirectory((Join-Path $root 'artifacts')).FullName
    $cli = Join-Path $source 'melody.exe'
    $app = Join-Path $source 'melody-app.exe'
    & (Join-Path $PSScriptRoot 'check-artifacts.ps1') -Path @($cli, $app)
    & $compilerPath '/Qp' "/DSourceDir=$source" "/DVersion=$version" "/O$out" 'packaging/windows/Melody.iss'
    if ($LASTEXITCODE) { throw 'Installer compilation failed' }
    $zip = Join-Path $out "Melody-CLI-$version-windows-x64.zip"
    Compress-Archive -LiteralPath $cli -DestinationPath $zip -Force
    $installer = Join-Path $out "Melody-$version-windows-x64.exe"
    & (Join-Path $PSScriptRoot 'check-artifacts.ps1') -Path @($installer, $zip)
    Get-FileHash -LiteralPath @($installer, $zip) -Algorithm SHA256 |
        ForEach-Object { '{0}  {1}' -f $_.Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_.Path) }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags
    Pop-Location
}
