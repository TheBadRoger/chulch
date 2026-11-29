#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory, Position = 0)][string]$OutDir)

$ErrorActionPreference = 'Stop'
$OutDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
$cache = Join-Path $OutDir 'maven'
[IO.Directory]::CreateDirectory($cache) | Out-Null
$repo = if ($env:CHULCH_MAVEN_REPO) { $env:CHULCH_MAVEN_REPO } else { Join-Path $HOME '.m2/repository' }
$javac = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin/javac' } else { 'javac' }
$source = Join-Path $PSScriptRoot 'src/chulch'
$forge = 'https://maven.minecraftforge.net'
$neo = 'https://maven.neoforged.net/releases'
Add-Type -AssemblyName System.IO.Compression

function Get-Dependency($origin, $relative, $sha256) {
    $dest = Join-Path $cache ([IO.Path]::GetFileName($relative))
    foreach ($path in @((Join-Path $repo $relative), $dest)) {
        if ((Test-Path -LiteralPath $path -PathType Leaf) -and (Get-FileHash -LiteralPath $path).Hash -eq $sha256) {
            return $path
        }
    }
    $download = Join-Path $stage ([guid]::NewGuid().ToString())
    foreach ($server in @('https://bmclapi2.bangbang93.com/maven', $origin)) {
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$server/$relative" -OutFile $download -TimeoutSec 30
            if ((Get-FileHash -LiteralPath $download).Hash -ne $sha256) { throw 'SHA-256 mismatch' }
            Move-Item -LiteralPath $download -Destination $dest -Force
            return $dest
        } catch {
            Write-Warning ("{0}/{1}: {2}" -f $server, $relative, $_.Exception.Message)
        }
    }
    throw "Failed to obtain verified dependency $relative"
}

function New-Bridge($name, $flags, $sources, $manifest, $service, $provider) {
    $classes = Join-Path $stage $name
    [IO.Directory]::CreateDirectory($classes) | Out-Null
    & $javac -encoding UTF-8 -g:none -proc:none @flags -d $classes @sources
    if ($LASTEXITCODE -ne 0) { throw "javac failed for $name" }

    $entries = @{'META-INF/MANIFEST.MF' = [Text.Encoding]::UTF8.GetBytes("Manifest-Version: 1.0`r`n$manifest`r`n`r`n")}
    if ($service) { $entries["META-INF/services/$service"] = [Text.Encoding]::UTF8.GetBytes("$provider`n") }
    foreach ($file in Get-ChildItem -LiteralPath $classes -File -Recurse -Filter '*.class') {
        $entries[$file.FullName.Substring($classes.Length + 1).Replace('\', '/')] = [IO.File]::ReadAllBytes($file.FullName)
    }
    $jar = Join-Path $stage "$name.jar"
    $stream = [IO.File]::Create($jar)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
        try {
            $names = [string[]]$entries.Keys
            [Array]::Sort($names, [StringComparer]::Ordinal)
            foreach ($path in $names) {
                $entry = $zip.CreateEntry($path, [IO.Compression.CompressionLevel]::NoCompression)
                $entry.LastWriteTime = [DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
                $writer = $entry.Open()
                try { $writer.Write($entries[$path], 0, $entries[$path].Length) } finally { $writer.Dispose() }
            }
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
    Move-Item -LiteralPath $jar -Destination (Join-Path $OutDir "$name.jar") -Force
}

$stage = Join-Path $OutDir ("bridge-build-" + [guid]::NewGuid())
[IO.Directory]::CreateDirectory($stage) | Out-Null
try {
    $forgeCP = @(
        Get-Dependency $forge 'net/minecraftforge/fmlloader/1.20.1-47.4.0/fmlloader-1.20.1-47.4.0.jar' 'd17c218af5c62fa4928019614aa8a5075279f8545efe21325baf46b80f4a5ac9'
        Get-Dependency $forge 'net/minecraftforge/forgespi/7.0.1/forgespi-7.0.1.jar' '2298eaba25d066afd9b329de7f75e7bf78ef47f3045e6ecb0e40428d875e4b84'
    ) -join [IO.Path]::PathSeparator
    $neoCP = @(
        Get-Dependency $neo 'net/neoforged/fancymodloader/loader/4.0.43/loader-4.0.43.jar' 'ba406038d0ce8242391bb23b9974648748d217b67332c0db620fcabf50edbc37'
        Get-Dependency $neo 'cpw/mods/securejarhandler/3.0.8/securejarhandler-3.0.8.jar' '945c63d6deafc821616b0380c23867d9b8c2852438f8a6df72732ab933fc587d'
    ) -join [IO.Path]::PathSeparator
    $manifest = "Automatic-Module-Name: chulch.discovery`r`nFMLModType: LIBRARY"
    $shared = Join-Path $source 'discovery/SharedJars.java'
    New-Bridge 'forge' @('--release', '17', '-cp', $forgeCP) @($shared, "$source/discovery/ForgeLocator.java") $manifest 'net.minecraftforge.forgespi.locating.IModLocator' 'chulch.discovery.ForgeLocator'
    New-Bridge 'neoforge' @('--release', '21', '-cp', $neoCP) @($shared, "$source/discovery/NeoForgeLocator.java") $manifest 'net.neoforged.neoforgespi.locating.IModFileCandidateLocator' 'chulch.discovery.NeoForgeLocator'
    $packs = @(Get-ChildItem -LiteralPath "$source/packs" -Filter '*.java' -File | Sort-Object Name | ForEach-Object FullName)
    New-Bridge 'chulch-packs' @('-source', '17', '-target', '17', '--add-exports', 'java.base/jdk.internal.org.objectweb.asm=ALL-UNNAMED') $packs "Premain-Class: chulch.packs.PackAgent`r`nBoot-Class-Path: chulch-packs.jar"
} finally {
    if ((Resolve-Path -LiteralPath $stage).Path -eq $stage -and [IO.Path]::GetDirectoryName($stage) -eq $OutDir) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
