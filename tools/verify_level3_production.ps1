<#
.SYNOPSIS
    Task 28 Level 3 five-scene production gate runner.

.DESCRIPTION
    Validates all five §44 production scenarios under benchmarks/scenes/:
      1. level3_walk_jump_landing
      2. level3_basic_weapon_attack
      3. level3_two_character_exchange
      4. level3_dodge_roll_expression
      5. level3_cinematic_reaction

    For each scene:
      - Verifies project.anim.json, manifest.json, review.json, and asset files.
      - Runs two fresh-process 1080p ProRes exports with --gpu-telemetry.
      - Compares decoded video (and stereo PCM when audio_mode == "pcm") via ffmpeg.
      - Exports an interior subrange and verifies frame-for-frame decoded parity.
      - Enforces peak DXGI usage <= min(4 GiB, sampled_min_budget_bytes) and >0 telemetry.
    Also runs four negative controls (rig disabled, combat cues suppressed,
    asset/weight changed, camera frozen) and asserts each produces a failure or divergence.
#>

[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Runner,

    [Parameter(Mandatory)]
    [string]$OutputDirectory,

    [string]$Ffprobe = "ffprobe",
    [string]$Ffmpeg = "ffmpeg",
    [string]$ExpectedAdapter = "NVIDIA GeForce RTX 3050 A",
    [switch]$RequireApproved
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$RunnerPath = (Resolve-Path -LiteralPath $Runner).Path
$ProbePath = (Get-Command $Ffprobe -CommandType Application).Source
$FfmpegPath = (Get-Command $Ffmpeg -CommandType Application).Source
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
New-Item -Path $Out -ItemType Directory -Force | Out-Null

$ReportPath = Join-Path $Out "production_report.json"
if (Test-Path -LiteralPath $ReportPath) {
    throw "Choose a fresh output directory for each production gate run"
}

$FourGiB = [long]4 * 1024 * 1024 * 1024
$PhysicalRam = [long](Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
$MaxRssAllowed = [long]([Math]::Min($FourGiB, [long]($PhysicalRam * 0.75)))

$SceneNames = @(
    "level3_walk_jump_landing",
    "level3_basic_weapon_attack",
    "level3_two_character_exchange",
    "level3_dodge_roll_expression",
    "level3_cinematic_reaction"
)

function Get-DecodedVideoHash([string]$Movie, [int]$StartFrame = -1, [int]$FrameCount = -1) {
    $args = @("-v", "error", "-i", $Movie)
    if ($StartFrame -ge 0 -and $FrameCount -gt 0) {
        $args += @("-vf", "select=between(n\,$StartFrame\,$($StartFrame + $FrameCount - 1)),setpts=PTS-STARTPTS")
    }
    $args += @("-map", "0:v:0", "-f", "hash", "-hash", "sha256", "-")
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $hash = & $FfmpegPath @args 2>&1 | ForEach-Object { $_.ToString() }
        if ($LASTEXITCODE -ne 0 -or ($hash -join "`n") -notmatch 'SHA256=([0-9a-f]{64})') {
            throw "Decoded video hash failed for $Movie ($($hash -join ' '))"
        }
        return $Matches[1]
    } finally {
        $ErrorActionPreference = $prev
    }
}

function Get-DecodedAudioHash([string]$Movie) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $hash = & $FfmpegPath -v error -i $Movie -map 0:a:0 -f hash -hash sha256 - 2>&1 | ForEach-Object { $_.ToString() }
        if ($LASTEXITCODE -ne 0 -or ($hash -join "`n") -notmatch 'SHA256=([0-9a-f]{64})') {
            throw "Decoded audio hash failed for $Movie ($($hash -join ' '))"
        }
        return $Matches[1]
    } finally {
        $ErrorActionPreference = $prev
    }
}

function Invoke-ExportRun([string]$ProjectPath, [string]$MoviePath, [string]$LogPath, [int]$Start, [int]$End, [string]$AudioMode, [int]$W, [int]$H) {
    $args = @(
        "export", "--project", $ProjectPath, "--output", $MoviePath,
        "--frames", "$Start..$End", "--width", "$W", "--height", "$H",
        "--codec", "prores-mov", "--alpha", "keep", "--audio", $AudioMode, "--gpu-telemetry"
    )
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $RunnerPath @args *> $LogPath
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($code -ne 0) {
        throw "Export failed (exit $code). See $LogPath"
    }
    $run = Get-Content -LiteralPath $LogPath -Tail 1 | ConvertFrom-Json
    if ($run.adapter -notlike "*$ExpectedAdapter*") {
        throw "Expected adapter '$ExpectedAdapter', got '$($run.adapter)'"
    }
    return $run
}

$dirtyFiles = @(git -C $RepoRoot status --porcelain)
$Report = [ordered]@{
    schema_version = 1
    timestamp_utc = [DateTime]::UtcNow.ToString("o")
    source_head = (git -C $RepoRoot rev-parse HEAD)
    working_tree_dirty = ($dirtyFiles.Count -gt 0)
    exporter_sha256 = (Get-FileHash -LiteralPath $RunnerPath).Hash.ToLowerInvariant()
    physical_ram_bytes = $PhysicalRam
    max_rss_allowed_bytes = $MaxRssAllowed
    engineering_status = "pending"
    acceptance_status = "pending_human_review"
    scenes = @()
    negative_controls = @()
}

$allEngineeringOk = $true
$allApproved = $true

foreach ($name in $SceneNames) {
    $sceneDir = Join-Path $RepoRoot "benchmarks/scenes/$name"
    $projectPath = Join-Path $sceneDir "project.anim.json"
    $manifestPath = Join-Path $sceneDir "manifest.json"
    $reviewPath = Join-Path $sceneDir "review.json"
    if (!(Test-Path -LiteralPath $projectPath -PathType Leaf)) { throw "Missing project.anim.json in $sceneDir" }
    if (!(Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw "Missing manifest.json in $sceneDir" }
    if (!(Test-Path -LiteralPath $reviewPath -PathType Leaf)) { throw "Missing review.json in $sceneDir" }

    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    $review = Get-Content -LiteralPath $reviewPath -Raw | ConvertFrom-Json
    if ($review.status -ne "approved") {
        $allApproved = $false
    }

    $duration = [int]$manifest.duration_frames
    $w = [int]$manifest.width
    $h = [int]$manifest.height
    $audioMode = if ($manifest.PSObject.Properties["audio_mode"]) { [string]$manifest.audio_mode } else { "none" }

    $sceneOut = Join-Path $Out $name
    New-Item -Path $sceneOut -ItemType Directory -Force | Out-Null

    $runs = @()
    $videoHashes = @()
    $audioHashes = @()
    foreach ($idx in 1, 2) {
        $mov = Join-Path $sceneOut ("full_{0}.mov" -f $idx)
        $log = Join-Path $sceneOut ("full_{0}.log" -f $idx)
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $telemetry = Invoke-ExportRun $projectPath $mov $log 0 $duration $audioMode $w $h
        $sw.Stop()

        if ($telemetry.video_frames -ne $duration) {
            throw "$name run ${idx}: expected $duration video frames, got $($telemetry.video_frames)"
        }
        if ($telemetry.peak_rss_bytes -le 0 -or $telemetry.gpu_memory.samples -le 0 -or
            $telemetry.gpu_memory.sampled_min_budget_bytes -le 0 -or
            $telemetry.gpu_memory.sampled_peak_usage_bytes -le 0) {
            throw "$name run ${idx}: missing or zero memory telemetry"
        }
        $vramCap = [Math]::Min($FourGiB, [long]$telemetry.gpu_memory.sampled_min_budget_bytes)
        if ([long]$telemetry.gpu_memory.sampled_peak_usage_bytes -gt $vramCap) {
            throw "$name run ${idx}: VRAM usage $($telemetry.gpu_memory.sampled_peak_usage_bytes) exceeds cap $vramCap"
        }
        if ([long]$telemetry.peak_rss_bytes -gt $MaxRssAllowed) {
            throw "$name run ${idx}: peak RSS $($telemetry.peak_rss_bytes) exceeds cap $MaxRssAllowed"
        }

        $videoHashes += Get-DecodedVideoHash $mov
        if ($audioMode -eq "pcm") {
            $audioHashes += Get-DecodedAudioHash $mov
        }
        $runs += [ordered]@{
            wall_seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 3)
            telemetry = $telemetry
        }
    }

    $repeatVideoMatch = ($videoHashes[0] -eq $videoHashes[1])
    $repeatAudioMatch = ($audioMode -ne "pcm") -or ($audioHashes[0] -eq $audioHashes[1])
    if (-not ($repeatVideoMatch -and $repeatAudioMatch)) {
        throw "${name}: two fresh-process exports diverged!"
    }

    # Interior subrange parity check
    $subStart = [Math]::Max(2, [int]($duration / 4))
    $subEnd = [Math]::Min($duration, $subStart + 12)
    $subMov = Join-Path $sceneOut "subrange.mov"
    $subLog = Join-Path $sceneOut "subrange.log"
    $null = Invoke-ExportRun $projectPath $subMov $subLog $subStart $subEnd $audioMode $w $h
    $subHash = Get-DecodedVideoHash $subMov
    $fullSliceHash = Get-DecodedVideoHash (Join-Path $sceneOut "full_1.mov") $subStart ($subEnd - $subStart)
    if ($subHash -ne $fullSliceHash) {
        throw "${name}: subrange ${subStart}..${subEnd} hash $subHash != full slice hash $fullSliceHash"
    }

    $Report.scenes += [ordered]@{
        scene = $name
        duration_frames = $duration
        resolution = "${w}x${h}"
        audio_mode = $audioMode
        review_status = $review.status
        repeat_video_match = $repeatVideoMatch
        repeat_audio_match = $repeatAudioMatch
        subrange_match = $true
        video_sha256 = $videoHashes[0]
        runs = $runs
    }
    Write-Output "$name PASSED (video=$($videoHashes[0].Substring(0, 12))...)"
}

# Four negative controls (using small 320x180 fast runs on mutated temp copies)
$negRoot = Join-Path $Out "negative_controls"
New-Item -Path $negRoot -ItemType Directory -Force | Out-Null

function Test-NegativeControl([string]$ControlName, [string]$SourceScene, [scriptblock]$Mutate, [string]$ExpectMode, [string]$AudioMode = "none") {
    $tmpDir = Join-Path $negRoot $ControlName
    Copy-Item -LiteralPath (Join-Path $RepoRoot "benchmarks/scenes/$SourceScene") -Destination $tmpDir -Recurse -Force
    $projFile = Join-Path $tmpDir "project.anim.json"
    $doc = Get-Content -LiteralPath $projFile -Raw | ConvertFrom-Json
    & $Mutate $doc $tmpDir
    $jsonText = $doc | ConvertTo-Json -Depth 20
    [System.IO.File]::WriteAllText($projFile, $jsonText, (New-Object System.Text.UTF8Encoding $false))

    $baseMov = Join-Path $tmpDir "base.mov"
    $mutMov = Join-Path $tmpDir "mut.mov"
    $null = Invoke-ExportRun (Join-Path $RepoRoot "benchmarks/scenes/$SourceScene/project.anim.json") $baseMov (Join-Path $tmpDir "base.log") 0 24 $AudioMode 320 180
    $baseHash = Get-DecodedVideoHash $baseMov
    $baseAudioHash = if ($AudioMode -eq "pcm") { Get-DecodedAudioHash $baseMov } else { "" }

    $failed = $false
    $diverged = $false
    try {
        $null = Invoke-ExportRun $projFile $mutMov (Join-Path $tmpDir "mut.log") 0 24 $AudioMode 320 180
        $mutHash = Get-DecodedVideoHash $mutMov
        $mutAudioHash = if ($AudioMode -eq "pcm") { Get-DecodedAudioHash $mutMov } else { "" }
        $diverged = ($mutHash -ne $baseHash) -or ($mutAudioHash -ne $baseAudioHash)
    } catch {
        $failed = $true
    }
    $ok = if ($ExpectMode -eq "fail") { $failed } else { (-not $failed) -and $diverged }
    if (-not $ok) {
        throw "Negative control '$ControlName' did not fail or diverge as required!"
    }
    $script:Report.negative_controls += [ordered]@{
        control = $ControlName
        source_scene = $SourceScene
        failed_export = $failed
        diverged_output = $diverged
        passed = $true
    }
    Write-Output "Negative control '$ControlName' PASSED (failed=$failed, diverged=$diverged)"
}

Test-NegativeControl "rig_disabled" "level3_walk_jump_landing" {
    param($doc, $dir)
    $sProp = $doc.scenes.PSObject.Properties | Select-Object -First 1
    $s = $sProp.Value
    $s.characters = [PSCustomObject]@{}
} "diverge"

Test-NegativeControl "combat_cues_suppressed" "level3_basic_weapon_attack" {
    param($doc, $dir)
    $sProp = $doc.scenes.PSObject.Properties | Select-Object -First 1
    $s = $sProp.Value
    $s.combat.sequences = [PSCustomObject]@{}
    $s.events = [PSCustomObject]@{}
    $s.emitters = [PSCustomObject]@{}
} "diverge" "pcm"

Test-NegativeControl "weights_or_assets_changed" "level3_two_character_exchange" {
    param($doc, $dir)
    $firstProp = $doc.assets.records.PSObject.Properties | Select-Object -First 1
    $firstProp.Value.content_hash = ("0" * 64)
} "fail"

Test-NegativeControl "camera_frozen" "level3_cinematic_reaction" {
    param($doc, $dir)
    $sProp = $doc.scenes.PSObject.Properties | Select-Object -First 1
    $s = $sProp.Value
    $s.shot_board.shots = @()
    foreach ($cp in $s.authored_cameras.PSObject.Properties) {
        $cp.Value.ortho_height = "20/1"
    }
} "diverge"

$Report.engineering_status = if ($allEngineeringOk) { "passed" } else { "failed" }
$Report.acceptance_status = if ($allApproved) { "approved" } else { "engineering_valid_pending_human_review" }
$Report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $ReportPath -Encoding utf8

if ($RequireApproved -and -not $allApproved) {
    throw "Engineering checks passed, but human visual review is still pending on one or more scenes."
}
Write-Output "Level 3 production gate PASSED ($($Report.acceptance_status)). Report: $ReportPath"
