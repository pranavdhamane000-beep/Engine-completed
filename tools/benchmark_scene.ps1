param(
    [Parameter(Mandatory)]
    [ValidateSet("test_b", "test_c", "test_e")]
    [string]$Scene,

    [Parameter(Mandatory)]
    [string]$Runner,

    [Parameter(Mandatory)]
    [string]$OutputDirectory,

    [string]$Ffprobe = "ffprobe",

    [string]$Ffmpeg = "ffmpeg",

    [string]$ExpectedAdapter = "NVIDIA GeForce RTX 3050 A"
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$runnerPath = (Resolve-Path -LiteralPath $Runner).Path
$probePath = (Get-Command $Ffprobe -CommandType Application).Source
$decoderPath = (Get-Command $Ffmpeg -CommandType Application).Source
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
New-Item -Path $out -ItemType Directory -Force | Out-Null

$fixture = Join-Path $repo "benchmarks/scenes/$Scene"
$project = Join-Path $fixture "project.anim.json"
$manifest = Get-Content -Raw -LiteralPath (Join-Path $fixture "manifest.json") | ConvertFrom-Json
$expectedFrames = [int]$manifest.duration_frames
$audioMode = if ($Scene -eq "test_e") { "pcm" } else { "none" }
function Get-SampleOffset([int]$Frame) {
    [long][Math]::Floor($Frame * 48000L * $manifest.fps_den / $manifest.fps_num)
}
$sampleFrames = if ($audioMode -eq "pcm") { Get-SampleOffset $expectedFrames } else { 0L }
$reportPath = Join-Path $out "report.json"
if (Test-Path -LiteralPath $reportPath) {
    throw "Choose a fresh output directory for each benchmark run"
}

$baseline = [ordered]@{
    schema_version = 1
    timestamp_utc = [DateTime]::UtcNow.ToString("o")
    scene = $manifest.scene_id
    source_head = (git -C $repo rev-parse HEAD)
    exporter_sha256 = (Get-FileHash -LiteralPath $runnerPath).Hash.ToLowerInvariant()
    project_file_sha256 = (Get-FileHash -LiteralPath $project).Hash.ToLowerInvariant()
    physical_ram_bytes = [long](Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
    width = 1920
    height = 1080
    expected_video_frames = $expectedFrames
    expected_pcm_sample_frames = $sampleFrames
    audio_mode = $audioMode
    runs = @()
    repeat_matches = $false
    range = $null
    within_sampled_gpu_budget = $false
}

function Invoke-SceneExport([string]$Movie, [string]$Log, [int]$Start, [int]$End) {
    $exportArgs = @(
        "export", "--project", $project, "--output", $Movie, "--frames", "$Start..$End",
        "--width", "1920", "--height", "1080", "--codec", "prores-mov",
        "--alpha", "keep", "--audio", $audioMode, "--gpu-telemetry"
    )
    if ($Scene -eq "test_b") { $exportArgs += "--strict" }
    & $runnerPath @exportArgs *> $Log
    if ($LASTEXITCODE -ne 0) { throw "$Scene export failed. See $Log" }
    $run = Get-Content -LiteralPath $Log -Tail 1 | ConvertFrom-Json
    if ($run.adapter -notlike "*$ExpectedAdapter*") {
        throw "Expected adapter '$ExpectedAdapter', got '$($run.adapter)'"
    }
    return $run
}

function Get-DecodedHash([string]$Movie, [string[]]$StreamArgs) {
    $hash = & $decoderPath -v error -i $Movie @StreamArgs -f hash -hash sha256 -
    if ($LASTEXITCODE -ne 0 -or $hash -notmatch '^SHA256=[0-9a-f]{64}$') {
        throw "Decoded hash failed for $Movie"
    }
    return $hash.Substring(7)
}

Push-Location -LiteralPath $repo
try {
    foreach ($index in 1, 2) {
        $movie = Join-Path $out ("{0}_{1}.mov" -f $Scene, $index)
        $log = Join-Path $out "export_$index.log"
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $run = Invoke-SceneExport $movie $log 0 $expectedFrames
        $timer.Stop()
        if ($run.video_frames -ne $expectedFrames -or $run.audio_samples -ne $sampleFrames) {
            throw "Unexpected export frame or sample count in run $index"
        }
        if ($run.peak_rss_bytes -le 0 -or $run.gpu_memory.samples -ne ($expectedFrames + 2) -or
            $run.gpu_memory.sampled_min_budget_bytes -le 0 -or
            $run.gpu_memory.sampled_peak_usage_bytes -le 0) {
            throw "Incomplete memory measurements in run $index"
        }
        $probeArgs = @(
            "-v", "error", "-count_frames", "-show_entries",
            "stream=codec_type,codec_name,nb_read_frames,width,height,r_frame_rate,sample_rate,channels,time_base,duration_ts",
            "-of", "json", $movie
        )
        $probe = & $probePath @probeArgs | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0) { throw "ffprobe failed for run $index" }
        $video = @($probe.streams | Where-Object codec_type -eq "video")
        $audio = @($probe.streams | Where-Object codec_type -eq "audio")
        $audioOk = if ($audioMode -eq "pcm") {
            $audio.Count -eq 1 -and $audio[0].codec_name -eq "pcm_s16le" -and
                $audio[0].channels -eq 2 -and $audio[0].sample_rate -eq "48000" -and
                $audio[0].time_base -eq "1/48000" -and $audio[0].duration_ts -eq $sampleFrames
        } else {
            $audio.Count -eq 0
        }
        if ($video.Count -ne 1 -or !$audioOk -or
            $video[0].width -ne 1920 -or $video[0].height -ne 1080 -or
            $video[0].r_frame_rate -ne "$($manifest.fps_num)/$($manifest.fps_den)" -or
            $video[0].nb_read_frames -ne $expectedFrames) {
            throw "Unexpected movie streams in run $index"
        }
        $rendering = Get-Content -LiteralPath $log | Select-String "Stage: RenderingFrames"
        $finalizing = Get-Content -LiteralPath $log | Select-String "Stage: FinalizingEncoder"
        $renderSeconds = $null
        # ConsoleProgressSink uses Rust elapsed-time formatting.
        $units = @{ s = 1; ms = 0.001; 'µs' = 0.000001; ns = 0.000000001 }
        if ($rendering.Line -match '^\[([0-9.]+)(s|ms|µs|ns)\]') {
            $start = [double]$Matches[1] * $units[$Matches[2]]
            if ($finalizing.Line -match '^\[([0-9.]+)(s|ms|µs|ns)\]') {
                $renderSeconds = [double]$Matches[1] * $units[$Matches[2]] - $start
            }
        }
        $baseline.runs += [ordered]@{
            movie = Split-Path -Leaf $movie
            movie_sha256 = (Get-FileHash -LiteralPath $movie).Hash.ToLowerInvariant()
            wall_seconds = $timer.Elapsed.TotalSeconds
            render_and_feed_encoder_seconds = $renderSeconds
            export = $run
        }
        $baseline | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $reportPath -Encoding utf8
    }
    $start, $end = switch ($Scene) {
        "test_b" { 36, 45 }
        "test_c" { 26, 40 }
        "test_e" { 106, 118 }
    }
    # Cover the close-up, the swing trail, or the middle of a dialogue cue.
    $clip = Join-Path $out ($Scene + "_range.mov")
    $rangeReport = Invoke-SceneExport $clip (Join-Path $out "range.log") $start $end
    $full = Join-Path $out $baseline.runs[0].movie
    $videoArgs = @("-map", "0:v:0", "-c:v", "rawvideo", "-pix_fmt", "rgba")
    $fullVideo = Get-DecodedHash $full ($videoArgs + @("-vf", ("trim=start_frame={0}:end_frame={1}" -f $start, $end)))
    $rangeVideo = Get-DecodedHash $clip $videoArgs
    $rangePcm = $null
    $fullPcm = $null
    $rangeSamples = 0
    if ($audioMode -eq "pcm") {
        $firstSample = Get-SampleOffset $start
        $lastSample = Get-SampleOffset $end
        $rangeSamples = $lastSample - $firstSample
        $pcmArgs = @("-map", "0:a:0", "-c:a", "pcm_s16le")
        $fullPcm = Get-DecodedHash $full ($pcmArgs + @("-af", ("atrim=start_sample={0}:end_sample={1}" -f $firstSample, $lastSample)))
        $rangePcm = Get-DecodedHash $clip $pcmArgs
    }
    $baseline.range = [ordered]@{
        start_frame = $start
        end_frame_exclusive = $end
        sampled_max_over_budget_bytes = $rangeReport.gpu_memory.sampled_max_over_budget_bytes
        video_sha256_from_full = $fullVideo
        video_sha256_from_range = $rangeVideo
        pcm_sha256_from_full = $fullPcm
        pcm_sha256_from_range = $rangePcm
        matches = ($rangeReport.video_frames -eq ($end - $start) -and
            $rangeReport.audio_samples -eq $rangeSamples -and $fullVideo -eq $rangeVideo -and
            $fullPcm -eq $rangePcm)
    }
} finally {
    Pop-Location
}

$first, $second = $baseline.runs
# The settings hash includes the destination path. Both runs above use the
# same render and encoder arguments with separate output filenames.
$baseline.repeat_matches = ($first.movie_sha256 -eq $second.movie_sha256 -and
    $first.export.output_hash -eq $second.export.output_hash -and
    $first.export.project_hash -eq $second.export.project_hash -and
    $first.export.asset_manifest_hash -eq $second.export.asset_manifest_hash -and
    $first.export.ffmpeg_version -eq $second.export.ffmpeg_version -and
    $first.export.gpu_memory.adapter_luid -eq $second.export.gpu_memory.adapter_luid)
$baseline.within_sampled_gpu_budget = (
    $first.export.gpu_memory.sampled_max_over_budget_bytes -eq 0 -and
    $second.export.gpu_memory.sampled_max_over_budget_bytes -eq 0 -and
    $baseline.range.sampled_max_over_budget_bytes -eq 0
)
$baseline | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $reportPath -Encoding utf8
if (!$baseline.repeat_matches) {
    throw "Repeated exports differ. See $reportPath"
}
if (!$baseline.range.matches) {
    throw "Range export differs from the decoded full render. See $reportPath"
}
if (!$baseline.within_sampled_gpu_budget) {
    throw "Export exceeded the sampled DXGI local memory budget. See $reportPath"
}
Write-Output "$Scene benchmark complete. Report saved to $reportPath"
