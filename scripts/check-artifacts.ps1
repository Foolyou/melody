[CmdletBinding()]
param([Parameter(Mandatory)] [string[]] $Path)
$ErrorActionPreference = 'Stop'
if (!('Melody.ArtifactCheck' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.IO.Compression;
using System.Text;

namespace Melody {
    public static class ArtifactCheck {
        static bool Matches(ReadOnlySpan<byte> file, string value) {
            return file.IndexOf(Encoding.UTF8.GetBytes(value)) >= 0 ||
                   file.IndexOf(Encoding.Unicode.GetBytes(value)) >= 0;
        }
        static void Inspect(ReadOnlySpan<byte> file, string[] prefixes) {
            foreach (string prefix in prefixes) {
                if (Matches(file, prefix)) {
                    throw new InvalidDataException("Private build prefix in artifact.");
                }
            }
        }
        public static void Verify(string path, string[] prefixes) {
            if (path.EndsWith(".apk", StringComparison.OrdinalIgnoreCase) ||
                path.EndsWith(".zip", StringComparison.OrdinalIgnoreCase)) {
                using var zip = ZipFile.OpenRead(path);
                foreach (var item in zip.Entries) {
                    Inspect(Encoding.UTF8.GetBytes(item.FullName), prefixes);
                    if (item.Length > 536870912) throw new InvalidDataException("Entry too large.");
                    using var stream = item.Open();
                    using var mem = new MemoryStream();
                    stream.CopyTo(mem);
                    Inspect(mem.GetBuffer().AsSpan(0, (int)mem.Length), prefixes);
                }
            } else {
                Inspect(File.ReadAllBytes(path), prefixes);
            }
        }
    }
}
"@
}
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$prefixes = @($HOME, $root, $env:USERPROFILE, $env:LOCALAPPDATA, $env:CARGO_HOME) |
    Where-Object { $_ -and $_.Length -ge 5 } |
    ForEach-Object { $_; $_.Replace('\', '/'); $_.Replace('\', '\\'); $_.ToLowerInvariant() } |
    Select-Object -Unique
foreach ($artifact in $Path) {
    $full = (Resolve-Path -LiteralPath $artifact).Path
    [Melody.ArtifactCheck]::Verify($full, $prefixes)
    Write-Output "Build prefix check passed for $([IO.Path]::GetFileName($artifact))"
}
