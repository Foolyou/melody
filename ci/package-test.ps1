$ErrorActionPreference = 'Stop'
$tool = Join-Path $env:RUNNER_TEMP 'inno.exe'
Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' -OutFile $tool
if ((Get-FileHash $tool).Hash -ne '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0') { throw 'Invalid installer tool' }
$dir = Join-Path $env:RUNNER_TEMP 'compiler'
$job = Start-Process $tool -WindowStyle Hidden -PassThru -Wait -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CURRENTUSER','/PORTABLE=1',('/DIR="' + $dir + '"'))
if ($job.ExitCode) { throw 'Compiler setup failed' }
./scripts/package-windows.ps1 -Compiler (Join-Path $dir 'ISCC.exe') -BuildDirectory target
$installer = Get-Item 'artifacts/Melody-*-windows-x64.exe'
./ci/install-test.ps1 -Installer $installer.FullName
