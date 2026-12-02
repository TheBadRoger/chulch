#Requires -Version 5.1
<#
.PARAMETER PromptForToken
    Prompt for the App ID service token with hidden input for this build.
    Otherwise read CHULCH_APPID_TOKEN from the environment or the project's .env file.
    Without a token, build with offline accounts only.
.PARAMETER RequireAppId
    Create a Windows release package and check the executable supports authenticated accounts.
.EXAMPLE
    .\build.ps1 -Test -Package -RequireAppId
#>
[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$Package,
    [switch]$RequireAppId,
    [switch]$PromptForToken
)

$ErrorActionPreference = 'Stop'

function Get-BuildToken {
    if ($PromptForToken) {
        $secret = Read-Host 'App ID service token' -AsSecureString
        try {
            if (!$secret.Length) { throw 'A token is required when using -PromptForToken.' }
            return [Net.NetworkCredential]::new('', $secret).Password
        } finally { $secret.Dispose() }
    }
    if ($env:CHULCH_APPID_TOKEN) { return $env:CHULCH_APPID_TOKEN }
    $file = Join-Path $PSScriptRoot '.env'
    if (![IO.File]::Exists($file)) { return }
    $token = $null
    foreach ($line in [IO.File]::ReadAllLines($file)) {
        if ($line -cmatch '^\s*CHULCH_APPID_TOKEN\s*=\s*(.*?)\s*$') {
            if ($null -ne $token) { throw 'Duplicate CHULCH_APPID_TOKEN in .env.' }
            $token = $Matches[1]
            if ($token -match '^("([^"]*)"|''([^'']*)'')$') { $token = $token.Substring(1, $token.Length - 2) }
            if (!$token) { throw 'CHULCH_APPID_TOKEN in .env is empty.' }
        }
    }
    return $token
}

function Get-BuildAppId([string]$Token) {
    if (!$Token) { return }
    if ($Token -notmatch '^[\x21-\x7e]+\z') { throw 'Invalid App ID service token format.' }
    Add-Type -AssemblyName System.Net.Http
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $handler.UseProxy = $false
    $client = [Net.Http.HttpClient]::new($handler)
    try {
        $client.Timeout = [TimeSpan]::FromSeconds(20)
        $client.MaxResponseContentBufferSize = 4096
        $client.DefaultRequestHeaders.Authorization = [Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer', $Token)
        try {
            $response = $client.GetAsync('https://api.chunana.cn/chulch/appid').GetAwaiter().GetResult()
        } catch { throw 'Cannot retrieve the App ID over HTTPS. Check connectivity and the service certificate.' }
        try {
            if ([int]$response.StatusCode -ne 200) { throw "App ID service returned HTTP $([int]$response.StatusCode)." }
            $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult().Trim()
            $id = [guid]::Empty
            if (![guid]::TryParseExact($body, 'D', [ref]$id) -or $id -eq [guid]::Empty) {
                throw 'App ID service returned an invalid application UUID.'
            }
            return $id.ToString('D')
        } finally { $response.Dispose() }
    } finally { $client.Dispose() }
}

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
$previousClientId = $env:CHULCH_RESOLVED_APP_ID
$previousToken = $env:CHULCH_APPID_TOKEN
try {
    $env:CHULCH_RESOLVED_APP_ID = Get-BuildAppId (Get-BuildToken)
    $env:CHULCH_APPID_TOKEN = $null
    if ($RequireAppId) {
        if (!$env:CHULCH_RESOLVED_APP_ID) { throw 'An official package requires an App ID service token.' }
        $Package = $true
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
        if ($RequireAppId) {
            & $executable account _check-support
            if ($LASTEXITCODE -ne 0) { throw 'The release executable does not support authenticated accounts.' }
        }
        $sysroot = & rustc --print sysroot
        if ($LASTEXITCODE -ne 0) { throw 'Cannot locate Rust toolchain notices' }
        New-ReleasePackage $executable $metadata (Join-Path $sysroot 'share/doc/rust')
    }
} finally {
    $env:CHULCH_RESOLVED_APP_ID = $previousClientId
    $env:CHULCH_APPID_TOKEN = $previousToken
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}
