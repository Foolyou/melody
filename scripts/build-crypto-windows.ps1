[CmdletBinding()]
param([switch] $Offline)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $cargoArgs = @('metadata', '--locked', '--format-version', '1', '--filter-platform', 'x86_64-pc-windows-msvc')
    if ($Offline) { $cargoArgs += '--offline' }
    $metadata = cargo @cargoArgs | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE) { throw 'Locked dependencies unavailable' }
    $package = @($metadata.packages | Where-Object name -eq 'openssl-src')
    if ($package.Count -ne 1) { throw 'Expected a single OpenSSL version' }
    $inputDir = Join-Path (Split-Path -Parent $package[0].manifest_path) 'openssl'
    $dir = Join-Path $root ('target/native/' + [Guid]::NewGuid().ToString('N'))
    $dest = Join-Path $root 'target/windows-crypto'
    $marker = Join-Path $dest 'source.sha256'
    $key = (Get-FileHash -LiteralPath $PSCommandPath).Hash + $package[0].version
    if (!(Test-Path -LiteralPath $marker) -or [IO.File]::ReadAllText($marker) -ne $key) {
        if (!(Get-Command nmake.exe -ErrorAction SilentlyContinue)) {
            $finder = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
            $vs = & $finder -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
            if (!$vs) { throw 'Visual C++ build tools unavailable' }
            Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
            Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=amd64 -host_arch=amd64'
        }
        [IO.Directory]::CreateDirectory($dir) | Out-Null
        Copy-Item -LiteralPath $inputDir -Destination (Join-Path $dir 'src') -Recurse
        Push-Location -LiteralPath (Join-Path $dir 'src')
        try {
            $prefix = Join-Path $env:CommonProgramFiles 'Melody'
            perl Configure VC-WIN64A no-asm no-shared no-tests no-apps no-module no-stdio no-autoload-config no-dso no-engine no-comp no-zlib no-filenames --libdir=lib "--prefix=$prefix" "--openssldir=$prefix\SSL"
            if ($LASTEXITCODE) { throw 'OpenSSL configuration failed' }
            nmake /nologo /s build_libs
            if ($LASTEXITCODE) { throw 'OpenSSL compilation failed' }
            [IO.Directory]::CreateDirectory((Join-Path $dest 'lib')) | Out-Null
            [IO.Directory]::CreateDirectory((Join-Path $dest 'include')) | Out-Null
            Copy-Item -LiteralPath 'libcrypto.lib', 'libssl.lib' -Destination (Join-Path $dest 'lib') -Force
            Copy-Item -LiteralPath 'include/openssl' -Destination (Join-Path $dest 'include') -Recurse -Force
            [IO.File]::WriteAllText($marker, $key)
        } finally {
            Pop-Location
        }
    }
    $env:X86_64_PC_WINDOWS_MSVC_OPENSSL_NO_VENDOR = '1'
    $env:X86_64_PC_WINDOWS_MSVC_OPENSSL_DIR = $dest
    $env:X86_64_PC_WINDOWS_MSVC_OPENSSL_STATIC = '1'
} finally {
    Pop-Location
}
