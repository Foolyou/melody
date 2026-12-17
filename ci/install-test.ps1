[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Installer,
    [hashtable] $ExpectedBinaries
)
$ErrorActionPreference = 'Stop'
$setup = (Resolve-Path -LiteralPath $Installer).Path
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Melody.Workstation_is1'
if (Test-Path -LiteralPath $key) { throw 'A workstation is already installed' }
$testRoot = [IO.Directory]::CreateTempSubdirectory('Melody-Install-').FullName
$bin = Join-Path $testRoot 'bin'
$cli = Join-Path $bin 'melody.exe'
$uninstall = Join-Path $bin 'unins000.exe'
$initial = $env:MELODY_HOME
$env:MELODY_HOME = Join-Path $testRoot 'sample state'
$password = [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
$options = @('/NOICONS', "/DIR=$bin", '/LANG=zh')

function Invoke-SetupTest([string] $File, [string[]] $Options = @()) {
    $config = [Diagnostics.ProcessStartInfo]::new($File)
    $config.UseShellExecute = $false
    $config.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    foreach ($arg in (@('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') + $Options)) {
        $config.ArgumentList.Add($arg)
    }
    $job = [Diagnostics.Process]::Start($config)
    if (!$job.WaitForExit(60000)) { throw 'Installer timeout' }
    $job.ExitCode
}
function Invoke-DemoCli([string[]] $Arguments) {
    $text = $password | & $cli --json --instance example @Arguments
    if ($LASTEXITCODE) { throw "Demo CLI failed at line $($MyInvocation.ScriptLineNumber) with exit code $LASTEXITCODE" }
    if ($text) { $text | ConvertFrom-Json }
}
function Stop-DemoInstance {
    foreach ($role in 'manager','server') {
        $null = Invoke-DemoCli @($role,'stop')
    }
    Start-Sleep -Milliseconds 500
}

try {
    if ((Invoke-SetupTest $setup $options) -ne 0) { throw 'Installation failed' }
    if ($ExpectedBinaries) {
        foreach ($binary in 'melody.exe','melody-app.exe') {
            $hash = (Get-FileHash -LiteralPath (Join-Path $bin $binary) -Algorithm SHA256).Hash
            if ($hash -cne $ExpectedBinaries[$binary]) { throw 'Installed program differs from release build' }
        }
        Write-Output 'Verified release binaries in the installer'
    }
    if ((Get-ItemProperty -LiteralPath $key).InstallLocation.TrimEnd('\') -ne $bin) { throw 'Incorrect destination' }
    $state = Invoke-DemoCli @('init','--demo')
    if (!$state.server -or !$state.manager) { throw 'Services did not start' }
    if ((Invoke-DemoCli @('manager','status')).autostart) { throw 'Unexpected startup registration' }
    $state = Invoke-DemoCli @('manager','autostart','on')
    if (!$state.autostart) { throw 'Startup registration failed' }
    if ((Invoke-SetupTest $setup $options) -eq 0 -or (Invoke-SetupTest $uninstall) -eq 0) {
        throw 'Running services must block upgrade and removal'
    }
    if (!(Invoke-DemoCli @('manager','status')).running) { throw 'Service interrupted' }
    Stop-DemoInstance
    if ((Invoke-SetupTest $setup $options) -ne 0) { throw 'Upgrade failed' }
    $state = Invoke-DemoCli @('manager','status')
    if (!$state.autostart -or $state.running) { throw 'Upgrade changed user preferences' }
    foreach ($role in 'server','manager') {
        if (!(Invoke-DemoCli @($role,'start')).managed) { throw 'Restart failed' }
    }
    $before = (Invoke-DemoCli @('sessions')).sessions.id | Sort-Object
    Stop-DemoInstance
    if ((Invoke-SetupTest $uninstall) -ne 0) { throw 'Uninstall failed' }
    Start-Sleep -Seconds 1
    if ((Test-Path $key) -or (Test-Path $cli)) { throw 'Incomplete removal' }
    if ((Invoke-SetupTest $setup $options) -ne 0) { throw 'Reinstallation failed' }
    if ((Invoke-DemoCli @('manager','status')).autostart) { throw 'Unexpected login registration' }
    foreach ($role in 'server','manager') { $null = Invoke-DemoCli @($role,'start') }
    $after = (Invoke-DemoCli @('sessions')).sessions.id | Sort-Object
    if (!$before -or (Compare-Object $before $after)) { throw 'Sessions changed after reinstallation' }
    Write-Output 'Verified installation, blocked replacement, upgrade and encrypted data after reinstall'
} finally {
    try {
        if (Test-Path -LiteralPath $cli) {
            Stop-DemoInstance
            $null = Invoke-DemoCli @('unregister-installation')
            if ((Invoke-SetupTest $uninstall) -ne 0) { throw 'Cleanup failed' }
        }
    } finally {
        $env:MELODY_HOME = $initial
    }
}
