<#
.SYNOPSIS
    Stage the Windows package in a new directory after a release build.
#>
param(
    [string]$TargetDir = 'D:\spare\anim_engine_target',
    [string]$OutDir = 'D:\spare\anim_engine_package',
    [string]$FFmpegDir = 'D:\ffmp\ffmpeg-9.0.2-essentials_build\bin'
)
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$out = [IO.Path]::GetFullPath($OutDir)
if (Test-Path -LiteralPath $out) {
    throw "Output already exists: $out. Choose a new output directory."
}
$files = [ordered]@{
    'anim_headless.exe' = Join-Path $TargetDir 'release\anim_headless.exe'
    'anim_app.exe' = Join-Path $TargetDir 'release\anim_app.exe'
    'ffmpeg.exe' = Join-Path $FFmpegDir 'ffmpeg.exe'
    'ffprobe.exe' = Join-Path $FFmpegDir 'ffprobe.exe'
    'FFMPEG-LICENSE.txt' = Join-Path (Split-Path $FFmpegDir -Parent) 'LICENSE'
    'README.txt' = Join-Path $PSScriptRoot 'README.txt'
    'LICENSE.txt' = Join-Path $PSScriptRoot 'LICENSE.txt'
}
foreach ($source in $files.Values) {
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { throw "Required package input missing: $source" }
}
New-Item -ItemType Directory -Path $out | Out-Null
$hashes = [ordered]@{}
foreach ($name in $files.Keys) {
    $destination = Join-Path $out $name
    Copy-Item -LiteralPath $files[$name] -Destination $destination
    $hashes[$name] = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
}
$gitStatus = @(git -C $repoRoot status --porcelain)
if ($LASTEXITCODE -ne 0) { throw 'Unable to read source status' }
$commit = git -C $repoRoot rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Unable to read source commit' }
$manifest = [ordered]@{
    schema_version = 1
    engine_commit = $commit
    source_dirty = ($gitStatus.Count -gt 0)
    rust_toolchain = (rustc --version)
    files = $hashes
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $out 'manifest.json') -Encoding utf8
Write-Host "Package staged at $out"
