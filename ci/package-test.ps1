$ErrorActionPreference = 'Stop'
$expected = @{}
foreach ($binary in 'melody.exe','melody-app.exe') {
    $expected[$binary] = (Get-FileHash -LiteralPath (Join-Path 'target/release' $binary) -Algorithm SHA256).Hash
}
Add-Type -AssemblyName System.Drawing
$icon = [Drawing.Icon]::ExtractAssociatedIcon((Resolve-Path 'target/release/melody-app.exe').Path)
$expectedIcon = [Drawing.Icon]::new((Resolve-Path 'packaging/windows/Melody.ico').Path, $icon.Width, $icon.Height)
$actualBitmap = $icon.ToBitmap()
$expectedBitmap = $expectedIcon.ToBitmap()
try {
    for ($x = 0; $x -lt $icon.Width; $x++) {
        for ($y = 0; $y -lt $icon.Height; $y++) {
            if ($actualBitmap.GetPixel($x, $y).ToArgb() -ne $expectedBitmap.GetPixel($x, $y).ToArgb()) {
                throw 'Windows application icon does not match the shared artwork'
            }
        }
    }
} finally {
    $actualBitmap.Dispose()
    $expectedBitmap.Dispose()
    $icon.Dispose()
    $expectedIcon.Dispose()
}
$tool = Join-Path $env:RUNNER_TEMP 'inno.exe'
Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' -OutFile $tool
if ((Get-FileHash $tool).Hash -ne '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0') { throw 'Invalid installer tool' }
$dir = Join-Path $env:RUNNER_TEMP 'compiler'
$job = Start-Process $tool -WindowStyle Hidden -PassThru -Wait -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CURRENTUSER','/PORTABLE=1',('/DIR="' + $dir + '"'))
if ($job.ExitCode) { throw 'Compiler setup failed' }
./scripts/package-windows.ps1 -Compiler (Join-Path $dir 'ISCC.exe') -BuildDirectory target
$archives = @(Get-Item 'artifacts/Melody-CLI-*-windows-x64.zip')
if ($archives.Count -ne 1) { throw 'Expected one CLI archive' }
$zip = [IO.Compression.ZipFile]::OpenRead($archives[0].FullName)
try {
    if ($zip.Entries.Count -ne 1 -or $zip.Entries[0].FullName -cne 'melody.exe') { throw 'Unexpected CLI contents' }
    $stream = $zip.Entries[0].Open()
    try {
        $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
        if ($hash -cne $expected['melody.exe']) { throw 'CLI archive does not match the compiled binary' }
    } finally {
        $stream.Dispose()
    }
} finally {
    $zip.Dispose()
}
$installer = Get-Item 'artifacts/Melody-*-windows-x64.exe'
./ci/install-test.ps1 -Installer $installer.FullName -ExpectedBinaries $expected
