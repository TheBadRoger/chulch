#Requires -Version 5.1
<#
.PARAMETER MicrosoftClientId
    Embed your distribution's approved public application ID at build time.
    Release automation may supply CHULCH_MICROSOFT_CLIENT_ID instead.
    Without either input, the launcher supports offline accounts only.
.EXAMPLE
    .\build.ps1 -Test -Package -MicrosoftClientId $approvedAppId
    Build and test a Windows package for the publisher that owns this ID.
#>
[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$Package,
    [ValidatePattern('^[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$')]
    [string]$MicrosoftClientId
)

$ErrorActionPreference = 'Stop'

function New-ReleasePackage($executable, $metadata, $rustDocs) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    Add-Type -AssemblyName System.IO.Compression
    $dist = Join-Path $PSScriptRoot 'dist'
    [IO.Directory]::CreateDirectory($dist) | Out-Null
    $zipName = 'chulch-windows-x64.zip'
    $temp = Join-Path $dist ([guid]::NewGuid().ToString() + '.zip')
    try {
        $zip = [IO.Compression.ZipFile]::Open($temp, [IO.Compression.ZipArchiveMode]::Create)
        try {
            function Add-File($file, $name) {
                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file, $name.Replace('\', '/')) | Out-Null
            }
            Add-File $executable 'chulch.exe'
            foreach ($name in @('LICENSE', 'README.md', 'install.ps1')) { Add-File (Join-Path $PSScriptRoot $name) $name }
            foreach ($doc in Get-ChildItem -LiteralPath "$PSScriptRoot/docs" -File -Filter '*.md') {
                Add-File $doc.FullName "docs/$($doc.Name)"
            }
            Add-File "$rustDocs/COPYRIGHT-library.html" 'third-party/rust/COPYRIGHT-library.html'
            foreach ($file in Get-ChildItem -LiteralPath "$rustDocs/licenses" -File) {
                Add-File $file.FullName "third-party/rust/licenses/$($file.Name)"
            }
            $notices = foreach ($crate in $metadata.packages) {
                if (!$crate.source) { continue }
                $root = [IO.Path]::GetDirectoryName($crate.manifest_path)
                $license = if ($crate.license) { $crate.license } else { $crate.license_file }
                "$($crate.name) $($crate.version)   $license"
                foreach ($file in Get-ChildItem -LiteralPath $root -File -Recurse) {
                    $relative = $file.FullName.Substring($root.Length + 1).Replace('\', '/')
                    if ($file.Name -match '^(LICEN[CS]E|COPYING|NOTICE|COPYRIGHT)' -or $relative -eq $crate.license_file -or $file.FullName -eq $crate.license_file) {
                        Add-File $file.FullName "third-party/$($crate.name)-$($crate.version)/$relative"
                    }
                }
            }
            $writer = [IO.StreamWriter]::new($zip.CreateEntry('third-party/index.txt').Open())
            try { foreach ($line in $notices | Sort-Object) { $writer.WriteLine($line) } } finally { $writer.Dispose() }
        } finally { $zip.Dispose() }
        $digest = (Get-FileHash -LiteralPath $temp).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText("$temp.sha256", "$digest`n", [Text.Encoding]::ASCII)
        Move-Item -LiteralPath $temp -Destination "$dist/$zipName" -Force
        Move-Item -LiteralPath "$temp.sha256" -Destination "$dist/$zipName.sha256" -Force
        Write-Output "$dist/$zipName"
    } finally {
        [IO.File]::Delete($temp)
        [IO.File]::Delete("$temp.sha256")
    }
}

Push-Location -LiteralPath $PSScriptRoot
$previousEncoding = [Console]::OutputEncoding
$previousClientId = $env:CHULCH_MICROSOFT_CLIENT_ID
try {
    if ($PSBoundParameters.ContainsKey('MicrosoftClientId')) {
        $env:CHULCH_MICROSOFT_CLIENT_ID = $MicrosoftClientId
    }
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $flags = @('--release', '--locked')
    if ($Package) {
        $version = & rustc -vV
        if ($LASTEXITCODE -ne 0) { throw 'rustc version check failed' }
        $target = ($version -match '^host: ') -replace '^host: ', ''
        if (@($target).Count -ne 1 -or $target -notlike 'x86_64-pc-windows-*') { throw 'Packaging requires a Windows x64 toolchain' }
        $flags += @('--target', [string]$target)
    }
    & cargo build @flags
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
    if ($Test) {
        & cargo test @flags
        if ($LASTEXITCODE -ne 0) { throw 'Cargo tests failed' }
    }
    if ($Package) {
        $json = & cargo metadata --locked --format-version 1 --filter-platform $target
        if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed' }
        $metadata = ($json -join "`n") | ConvertFrom-Json
        $executable = Join-Path $metadata.target_directory "$target/release/chulch.exe"
        & $executable --version
        if ($LASTEXITCODE -ne 0) { throw 'Executable version check failed' }
        $sysroot = & rustc --print sysroot
        if ($LASTEXITCODE -ne 0) { throw 'Cannot locate Rust toolchain notices' }
        New-ReleasePackage $executable $metadata (Join-Path $sysroot 'share/doc/rust')
    }
} finally {
    if ($PSBoundParameters.ContainsKey('MicrosoftClientId')) {
        $env:CHULCH_MICROSOFT_CLIENT_ID = $previousClientId
    }
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}
