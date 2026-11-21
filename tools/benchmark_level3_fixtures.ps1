param(
    [Parameter(Mandatory)]
    [string]$Runner,

    [Parameter(Mandatory)]
    [string]$OutputDirectory
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$runnerPath = (Resolve-Path -LiteralPath $Runner).Path
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
New-Item -Path $out -ItemType Directory -Force | Out-Null
$summaryPath = Join-Path $out "fixtures.json"
if (Test-Path -LiteralPath $summaryPath) {
    throw "Choose a fresh output directory for each fixture suite"
}

$summary = [ordered]@{
    schema_version = 1
    timestamp_utc = [DateTime]::UtcNow.ToString("o")
    source_head = (git -C $repo rev-parse HEAD)
    exporter_sha256 = (Get-FileHash -LiteralPath $runnerPath).Hash.ToLowerInvariant()
    # The §44 production scenarios need separate artwork, feature, and review evidence.
    production_scenarios = @(
        foreach ($name in "walk_jump_landing", "basic_weapon_attack", "two_character_exchange", "dodge_roll_expression", "cinematic_reaction") {
            $directory = "benchmarks/scenes/level3_$name"
            $projectFile = Join-Path $repo "$directory/project.anim.json"
            $manifestFile = Join-Path $repo "$directory/manifest.json"
            [ordered]@{
                scene = $name
                directory = $directory
                status = if ((Test-Path -LiteralPath $projectFile -PathType Leaf) -and
                    (Test-Path -LiteralPath $manifestFile -PathType Leaf)) { "unverified" } else { "missing_scene" }
            }
        }
    )
    fixtures = @()
}

Push-Location -LiteralPath $repo
try {
    foreach ($scene in "test_a", "test_b", "test_c", "test_d", "test_e") {
        $fixture = Join-Path $repo "benchmarks/scenes/$scene"
        $sceneOut = Join-Path $out $scene
        New-Item -Path $sceneOut -ItemType Directory -Force | Out-Null
        $manifest = Get-Content -LiteralPath (Join-Path $fixture "manifest.json") -Raw | ConvertFrom-Json
        $project = Get-Content -LiteralPath (Join-Path $fixture "project.anim.json") -Raw | ConvertFrom-Json -AsHashtable
        $imageAssets = @($project.assets.records.Values | Where-Object { $_.kind -eq "Image" })
        $result = [ordered]@{
            scene = $scene
            image_assets = $imageAssets.Count
            determinism_matches = $false
            visual_benchmark = if ($imageAssets.Count -eq 0) { "skipped_no_drawable_assets" } else { "pending" }
            diagnostics = @()
        }
        try {
            $runs = foreach ($parameters in @(@{ cadence = 10; audio = 512 }, @{ cadence = 29; audio = 1024 })) {
                $runOut = Join-Path $sceneOut ("determinism_" + $parameters.cadence)
                $log = "$runOut.log"
                & $runnerPath determinism --scene (Join-Path $fixture "scene.frozen") --frames $manifest.duration_frames --cadence $parameters.cadence --audio-chunk $parameters.audio --out $runOut *> $log
                if ($LASTEXITCODE -ne 0) { throw "Determinism failed. See $log" }
                Get-Content -LiteralPath (Join-Path $runOut "report.json") -Raw | ConvertFrom-Json
            }
            foreach ($hash in "frame_input_hash", "simulation_hash", "event_hash", "pcm_hash") {
                if (!$runs[0].$hash -or $runs[0].$hash -ne $runs[1].$hash) {
                    throw "Determinism differs on $hash"
                }
            }
            $result.determinism_matches = $true
        } catch {
            $result.diagnostics += $_.Exception.Message
        }

        if ($imageAssets.Count -gt 0) {
            try {
                & "$PSScriptRoot/benchmark_scene.ps1" -Scene $scene -Runner $runnerPath -OutputDirectory $sceneOut
                $result.visual_benchmark = "passed"
            } catch {
                $result.visual_benchmark = "failed"
                $result.diagnostics += $_.Exception.Message
            }
        }
        $summary.fixtures += $result
        $summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $summaryPath -Encoding utf8
        Write-Output "$scene completed with visual benchmark $($result.visual_benchmark)"
    }
} finally {
    Pop-Location
}

if (@($summary.fixtures | Where-Object { !$_.determinism_matches -or $_.visual_benchmark -eq "failed" }).Count) {
    throw "Fixture checks failed. See $summaryPath"
}
Write-Output "Fixture suite complete. See $summaryPath"
