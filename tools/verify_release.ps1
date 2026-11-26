<#
.SYNOPSIS
    Verify release readiness per spec section 20.12 and the WP11 gates.

.DESCRIPTION
    Single gate for any release candidate. Must exit 0 before publication.
    Run from anywhere; it locates its own repo root.

    WP22 TIER 3 REWRITE (ADR-0023). The previous revision of this script
    contained checks that could not fail, which is the specific defect class
    this whole pass exists to close. Measured against the tree at the time of
    the rewrite:

      * step 4 ran `clippy --all-targets -D warnings` and the accepted tier
        gate was "0 ERRORS" - the two disagree, and 48 warnings exist, so this
        script COULD NOT COMPLETE. It aborted at step 4 on the first promoted
        warning. Every "gate passed" claim in STATUS.md was made from the
        individual cargo commands, never from running this file end to end.
      * step 5 matched the literal `test-faults = [` - the feature's
        DECLARATION, present in every checkout - and then emitted an
        unconditional Write-Pass. The header promised "Fails on test-faults
        feature enabled"; nothing in the body could ever fail.
      * step 9 checked the GPU adapter AFTER both test suites had already run,
        and never recorded what the GPU suites actually executed.
      * step 11 used `-not $m.$req`, which in PowerShell is also true for a
        legitimate value of 0 (or an empty string): a correct manifest fails
        as "missing field". Latent only because no REQUIRED field is currently
        zero - the sibling fields `meshes`/`particles`/`bones` in the same
        manifests ARE zero, so the pattern is live one key away.
      * step 12 warned about absent binaries and printed "Packaging layout
        structure exists" anyway. packaging/windows/ contains only layout.ps1,
        so today that is a false statement presented as a pass.
      * -SkipDeterminism10k / -SkipLongExport ended in "ALL GATES PASSED" with
        no trace of what was not run.

    Each check below is a function taking an explicit -Root so -SelfTest can
    point it at a planted violation. -SelfTest is the negative control for
    this file: it proves every gate can fail. Run it with:

        pwsh tools/verify_release.ps1 -SelfTest

.NOTES
    spec 20.12: "Release requires locked tests, Clippy warnings denied,
    release compilation, all golden/fault suites, two independent 10,000-frame
    runs, successful long export, Tests A-E acceptance and benchmark records,
    and reproducible packaging."

    "Clippy warnings denied" is honored as a RATCHET, not a promise the tree
    cannot currently keep: tools/clippy_warning_ceiling.txt holds the maximum
    accepted warning count and the gate fails above it. Lower it as the tree is
    cleaned. Raising it requires an ADR entry naming the warnings accepted.
#>

[CmdletBinding()]
param(
    [switch]$SkipLongExport,
    [switch]$SkipDeterminism10k,
    [switch]$AllowUnstagedBinaries,
    [switch]$SelfTest,
    [switch]$DeadSurfaceReport,
    [switch]$DataReport,
    [switch]$PackagingReport,
    [string]$TargetDir = "D:\spare\anim_engine_target",
    [string]$PackageDir = "D:\spare\anim_engine_package"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path $PSScriptRoot -Parent
$testTempDir = 'D:\spare\anim_engine_temp'
New-Item -ItemType Directory -Path $testTempDir -Force | Out-Null
$env:TEMP = $testTempDir
$env:TMP = $testTempDir
$env:TMPDIR = $testTempDir
$script:Skipped = @()
$script:Failures = 0

function Invoke-Logged {
    <#
        Runs a native command, capturing merged stdout+stderr to $LogPath, and
        returns @{ Exit; Lines }.

        WHY THIS EXISTS: $ErrorActionPreference = "Stop" (set at the top of this
        script, correctly, for cmdlet errors) also promotes a NATIVE command's
        stderr into a terminating ErrorRecord. cargo writes warnings to stderr
        ON PURPOSE, so the first end-to-end run of this rewritten gate died at
        the clippy step with NativeCommandError instead of measuring the warning
        count. Native steps must run under Continue and be judged by
        $LASTEXITCODE, which is what this wrapper enforces in one place.
    #>
    param(
        [string]$FilePath,
        [string[]]$Arguments = @(),
        [string]$LogPath = $null
    )
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = @(& $FilePath @Arguments 2>&1 | ForEach-Object { $_.ToString() })
        $code = if ($null -ne $LASTEXITCODE) { $LASTEXITCODE } else { 0 }
        if ($LogPath) { $lines | Set-Content -Path $LogPath }
        return @{ Exit = $code; Lines = $lines }
    } finally {
        $ErrorActionPreference = $previous
    }
}

function Write-Status { param([string]$msg) Write-Host "[$(Get-Date -Format 'HH:mm:ss')] $msg" -ForegroundColor Cyan }
function Write-Pass   { param([string]$msg) Write-Host "  + $msg" -ForegroundColor Green }
function Write-Warn   { param([string]$msg) Write-Host "  ! $msg" -ForegroundColor Yellow }

# Failures are COLLECTED rather than thrown so one run reports every broken
# gate; the exit code is the aggregate. (The previous revision threw on the
# first failure, which is how a later step rotting unnoticed stayed invisible.)
function Write-Fail {
    param([string]$msg)
    Write-Host "  x $msg" -ForegroundColor Red
    $script:Failures++
    return $false
}

function Test-Format {
    param([string]$Root = $RepoRoot)
    Push-Location $Root
    try {
        $result = Invoke-Logged -FilePath "cargo" -Arguments @("fmt", "--all", "--", "--check")
        return ($result.Exit -eq 0)
    } finally { Pop-Location }
}

# A todo!/unimplemented! in crates/*/src aborts the CALLER's process at
# runtime; release candidates carry typed errors instead (ADR-0022).
function Test-NoFatalMacros {
    param([string]$Root = $RepoRoot)
    $srcRoot = Join-Path $Root "crates"
    $hits = @(Get-ChildItem -Path $srcRoot -Recurse -Filter *.rs |
        Where-Object { $_.FullName -like "*\src\*" } |
        Select-String -Pattern '\b(todo|unimplemented)\s*!\s*\(' |
        Where-Object { -not ($_.Line.TrimStart().StartsWith('//')) })
    if ($hits.Count -gt 0) {
        $hits | ForEach-Object { Write-Host "    $($_.Path):$($_.LineNumber): $($_.Line.Trim())" -ForegroundColor Red }
        return Write-Fail "todo!/unimplemented! found in shipped library code (use typed Err(Unsupported) - ADR-0022)"
    }
    Write-Pass "No todo!/unimplemented! in crates/*/src"
    return $true
}

# ——————————————————————————————— pure file-level checks (SelfTest-able)

function Test-CargoLock {
    param([string]$Root = $RepoRoot)
    $lock = Join-Path $Root "Cargo.lock"
    if (-not (Test-Path $lock)) { return Write-Fail "Cargo.lock missing" }
    Push-Location $Root
    try {
        $dirty = (& git status --porcelain Cargo.lock 2>$null)
        if ($dirty) { return Write-Fail "Cargo.lock has uncommitted changes: $dirty" }
    } finally { Pop-Location }
    Write-Pass "Cargo.lock present and committed"
    return $true
}

function Test-WorkspaceMembership {
    param([string]$Root = $RepoRoot)
    $cratesDir = Join-Path $Root "crates"
    if (-not (Test-Path $cratesDir)) { return Write-Fail "no crates/ directory under $Root" }
    $rootManifest = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    $members = @()
    if ($rootManifest -match '(?s)members\s*=\s*\[(.*?)\]') {
        $members = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    }
    if ($members.Count -eq 0) { return Write-Fail "[workspace] members list is empty or unparsable" }
    $orphanDirs = @()
    $unlisted = @()
    foreach ($dir in (Get-ChildItem -Path $cratesDir -Directory)) {
        $rel = "crates/$($dir.Name)"
        if (-not (Test-Path (Join-Path $dir.FullName "Cargo.toml"))) { $orphanDirs += $rel; continue }
        if ($members -notcontains $rel) { $unlisted += $rel }
    }
    if ($orphanDirs.Count -gt 0) {
        $orphanDirs | ForEach-Object { Write-Host "    $_ has no Cargo.toml (orphan directory)" -ForegroundColor Red }
        return Write-Fail "Orphan crate directories present - delete them or make them real members (ADR-0022 item 25)"
    }
    if ($unlisted.Count -gt 0) {
        $unlisted | ForEach-Object { Write-Host "    $_ is not in [workspace] members" -ForegroundColor Red }
        return Write-Fail "Memberless crates escape the fmt/clippy/test gates"
    }
    Write-Pass "Every crates/* directory is a workspace member ($($members.Count) members)"
    return $true
}

# A lib member that NOTHING depends on is compiled and tested but can never
# reach a user - the orphan-directory defect one level up (ADR-0022 item 25).
# anim_camera and anim_combat are in exactly that state; the decision for this
# tier is to make it VISIBLE, not to wire or delete them (ADR-0023).
function Test-CrateLinkage {
    param(
        [string]$Root = $RepoRoot,
        [string]$AllowListFile = "tools/unlinked_crates_allowed.txt"
    )
    $allowPath = Join-Path $Root $AllowListFile
    $allowed = @()
    if (Test-Path $allowPath) {
        # Same `name | reason` shape as the other allowlists: take field 0, or
        # every entry parses as a whole line and nothing ever matches it.
        $allowed = @(Get-Content $allowPath | Where-Object { $_ -and $_ -notmatch '^\s*#' } |
            ForEach-Object { ($_ -split '\|', 2)[0].Trim() })
    }
    $cratesDir = Join-Path $Root "crates"
    $dependedOn = @{}
    foreach ($toml in (Get-ChildItem -Path $cratesDir -Recurse -Filter Cargo.toml -Depth 2)) {
        $text = Get-Content $toml.FullName -Raw
        foreach ($m in [regex]::Matches($text, '(?m)^\s*([a-z0-9_]+)\s*=\s*\{[^}]*path\s*=\s*"\.\./([a-z0-9_]+)"')) {
            $dependedOn[$m.Groups[2].Value] = $true
        }
        # workspace.dependencies and plain `foo = { workspace = true }` forms
        # are covered by the path-dep scan; root Cargo.toml is excluded by path.
    }
    $unlinked = @()
    foreach ($dir in (Get-ChildItem -Path $cratesDir -Directory)) {
        $name = $dir.Name
        if (-not (Test-Path (Join-Path $dir.FullName "src\main.rs")) -and
            -not (Test-Path (Join-Path $dir.FullName "src\bin"))) {
            # a library: it must be depended on, or be explicitly allowlisted
            if (-not $dependedOn.ContainsKey($name) -and $allowed -notcontains $name) { $unlinked += $name }
        }
    }
    if ($unlinked.Count -gt 0) {
        $unlinked | ForEach-Object { Write-Host "    $_ is depended on by no workspace member" -ForegroundColor Red }
        return Write-Fail "Unlinked library crates ship to nobody; wire them or allowlist them with a reason in $AllowListFile"
    }
    $stale = @($allowed | Where-Object { $dependedOn.ContainsKey($_) })
    if ($stale.Count -gt 0) {
        return Write-Fail "$AllowListFile lists $stale but they now HAVE dependents - remove them from the allowlist"
    }
    Write-Pass "Every lib member is linked by another member, or allowlisted ($($allowed.Count) allowlisted)"
    return $true
}

function Test-FieldPresent {
    <#
        Correct "is this JSON key present" test. `-not $obj.$key` — the previous
        implementation — is also true when the value is 0, 0.0, "", $false or an
        empty array, i.e. it reports VALID data as missing.
    #>
    param($Object, [string]$Name)
    return ($null -ne $Object) -and ($Object.PSObject.Properties.Name -contains $Name)
}

function Test-DeterminismReports {
    <#
        Compare two spec §20.7 fresh-process reports. Returns @(bool, reason).

        Four artifact hashes are only half of what this must assert. Since task
        #12 the runner also echoes WHAT it consumed - the loaded document's own
        digest, the ticks it stepped, the cadence in ticks, the number of
        scheduled occurrences, the mixed sample-frame count and the measured
        scene triple. Comparing hashes alone could hide two runs that agreed
        while evaluating different documents; comparing the echo alone could
        hide a numeric divergence. Both are required, and the function is pure
        (no Write-Fail) so -SelfTest can feed it planted pairs.
    #>
    param($R1, $R2)
    foreach ($f in @("frames", "ticks", "frame_input_hash", "pcm_hash", "simulation_hash", "event_hash")) {
        if (-not (Test-FieldPresent -Object $R1 -Name $f)) { return , @($false, "report 1 missing field $f") }
        if (-not (Test-FieldPresent -Object $R2 -Name $f)) { return , @($false, "report 2 missing field $f") }
        if ($R1.$f -ne $R2.$f) { return , @($false, "mismatch in ${f}: $($R1.$f) vs $($R2.$f)") }
    }
    foreach ($side in @(@("1", $R1), @("2", $R2))) {
        if (-not (Test-FieldPresent -Object $side[1] -Name "engine")) {
            return , @($false, "report $($side[0]) has no engine echo - the runner is not " +
                "reporting what it consumed, which is the pre-task-#12 shape")
        }
    }
    foreach ($k in @("document_hash", "ticks", "ticks_per_frame", "cadence_ticks",
        "schedule_occurrences", "audio_sample_frames", "measured_nodes", "measured_tracks",
        "measured_events", "readback_slots")) {
        $v1 = $R1.engine.$k
        $v2 = $R2.engine.$k
        # $null and not "-not": a legitimate 0 must not read as missing
        # (the exact bug Test-FieldPresent exists to fix).
        if ($null -eq $v1) { return , @($false, "report 1 engine echo has no $k") }
        if ($null -eq $v2) { return , @($false, "report 2 engine echo has no $k") }
        if ($v1 -ne $v2) { return , @($false, "mismatch in engine.${k}: $v1 vs $v2") }
    }
    if ($R1.engine.readback_exercised) {
        return , @($false, "engine.readback_exercised is true - ADR-0023 §9 records the " +
            "readback slot count as echoed but NOT consumed; a real GPU readback needs " +
            "its own gate step and its own equivalence evidence, not this line. The " +
            "property itself is proven on the export path (ADR-0026)")
    }
    return , @($true, "identical on 6 artifacts and 10 echo fields")
}

function Test-ManifestFieldPresence {
    param(
        [string]$ManifestJson,
        [string[]]$Required = @(
            "scene_id", "title", "fps_num", "fps_den", "width", "height",
            "duration_frames", "node_count", "track_count", "event_count",
            "resource_counts", "image_tolerance", "pcm_tolerance"
        )
    )
    $m = $null
    try { $m = $ManifestJson | ConvertFrom-Json }
    catch { return , @($false, "manifest is not valid JSON: $($_.Exception.Message)") }
    if ($null -eq $m) { return , @($false, "manifest parsed to nothing") }
    $missing = @($Required | Where-Object { -not (Test-FieldPresent -Object $m -Name $_) })
    if ($missing.Count -gt 0) { return , @($false, "missing required field(s): $($missing -join ', ')") }
    # The zero-value regression guard: a legitimate 0 must NOT read as missing.
    foreach ($z in @($Required | Where-Object { $m.$_ -is [int] -and $m.$_ -eq 0 })) {
        Write-Host "    note: $z is 0 and correctly treated as PRESENT" -ForegroundColor DarkGray
    }
    if ((Test-FieldPresent -Object $m -Name "pcm_tolerance") -and ($m.pcm_tolerance -ne 0)) {
        return , @($false, "pcm_tolerance must be 0 (exact per spec 20.6), got $($m.pcm_tolerance)" )
    }
    return , @($true, "all $($Required.Count) required fields present")
}

function Test-SceneManifests {
    param([string]$Root = $RepoRoot)
    $ok = $true
    foreach ($d in @("test_a", "test_b", "test_c", "test_d", "test_e")) {
        $manifest = Join-Path $Root "benchmarks\scenes\$d\manifest.json"
        $frozen = Join-Path $Root "benchmarks\scenes\$d\scene.frozen"
        if (-not (Test-Path $manifest)) { $ok = (Write-Fail "Missing manifest: $d") -and $ok; continue }
        if (-not (Test-Path $frozen)) { $ok = (Write-Fail "Missing frozen scene: $d") -and $ok; continue }
        $res = Test-ManifestFieldPresence -ManifestJson (Get-Content $manifest -Raw)
        if (-not $res[0]) { $ok = (Write-Fail "$d manifest invalid: $($res[1])") -and $ok }
        else { Write-Pass "$d manifest valid ($($res[1]))" }
    }
    return $ok
}

function Test-TestFaultsReleaseSafe {
    <#
        Real semantics of the old step 5: `test-faults` is a TEST-ONLY feature
        and the fault suites are useless unless it is ON (see
        Test-FaultSuiteCoverage, which turns it on). What must be guaranteed is
        that the feature never enters a RELEASE BUILD, i.e. it is not in any
        member's `default` list.
    #>
    param([string]$Root = $RepoRoot)
    $offenders = @()
    foreach ($toml in (Get-ChildItem -Path (Join-Path $Root "crates") -Recurse -Filter Cargo.toml -Depth 2)) {
        $text = Get-Content $toml.FullName -Raw
        if ($text -match '(?ms)^\[features\].*?^default\s*=\s*\[([^\]]*)\]') {
            if ($Matches[1] -match 'test-faults') { $offenders += $toml.FullName }
        }
    }
    if ($offenders.Count -gt 0) {
        $offenders | ForEach-Object { Write-Host "    $_ defaults to test-faults" -ForegroundColor Red }
        return Write-Fail "test-faults is enabled by default - fault injection must never reach a release build"
    }
    Write-Pass "test-faults is not a default feature in any member"
    return $true
}

function Test-PackagingLayout {
    param(
        [string]$Root = $RepoRoot,
        [string]$PackagePath = (Join-Path $Root "packaging\windows"),
        [switch]$BinariesOptional
    )
    $pkgDir = $PackagePath
    if (-not (Test-Path $pkgDir)) { return Write-Fail "package directory does not exist: $pkgDir" }
    $ok = $true
    # Docs the repo controls outright: their absence is a real defect.
    foreach ($f in @("README.txt", "LICENSE.txt")) {
        if (-not (Test-Path (Join-Path $pkgDir $f))) { $ok = (Write-Fail "packaging/windows/$f missing") -and $ok }
    }
    # Staged third-party/build artifacts: absent until a packaging run, which
    # is legitimate - but the gate must SAY SO instead of claiming the layout
    # exists. Pass -AllowUnstagedBinaries to accept that state explicitly.
    $binaries = @("anim_headless.exe", "anim_app.exe", "ffmpeg.exe", "ffprobe.exe")
    $absent = @($binaries | Where-Object { -not (Test-Path (Join-Path $pkgDir $_)) })
    if ($absent.Count -gt 0) {
        if ($BinariesOptional) {
            Write-Warn "packaging binaries not staged: $($absent -join ', ') (accepted via -AllowUnstagedBinaries; this is NOT a packaging pass)"
            $script:Skipped += "packaging binaries not staged ($($absent -join ', '))"
        } else {
            $ok = (Write-Fail "packaging incomplete: $($absent -join ', ') absent (pass -AllowUnstagedBinaries to accept a pre-staging tree)") -and $ok
        }
    } else {
        $manifestPath = Join-Path $pkgDir 'manifest.json'
        try {
            $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
            foreach ($name in @($binaries + @('README.txt', 'LICENSE.txt', 'FFMPEG-LICENSE.txt'))) {
                $expected = $manifest.files.$name
                $path = Join-Path $pkgDir $name
                if (-not $expected -or -not (Test-Path -LiteralPath $path -PathType Leaf) -or
                    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected) {
                    throw "missing or hash mismatch: $name"
                }
            }
            Write-Pass "package files and manifest hashes verified at $pkgDir"
        } catch {
            $ok = (Write-Fail "package manifest verification failed: $_") -and $ok
        }
    }
    return $ok
}

function Test-ClippyCeiling {
    param(
        [int]$Measured,
        [string]$CeilingFile = (Join-Path $RepoRoot "tools\clippy_warning_ceiling.txt")
    )
    if (-not (Test-Path $CeilingFile)) { return Write-Fail "clippy ceiling file missing: $CeilingFile" }
    $line = @(Get-Content $CeilingFile | Where-Object { $_ -and $_ -notmatch '^\s*#' })
    if ($line.Count -eq 0) { return Write-Fail "$CeilingFile holds no numeric ceiling" }
    $ceiling = 0
    if (-not [int]::TryParse($line[0].Trim(), [ref]$ceiling)) { return Write-Fail "$CeilingFile first value is not an integer" }
    if ($Measured -gt $ceiling) {
        return Write-Fail "clippy warnings $Measured exceed the accepted ceiling $ceiling ($CeilingFile). Fix them, or raise the ceiling with an ADR entry naming what is accepted."
    }
    if ($Measured -lt $ceiling) {
        Write-Pass "clippy warnings $Measured (ceiling $ceiling - LOWER IT to ratchet the tree down)"
        return $true
    }
    Write-Pass "clippy warnings $Measured == ceiling $ceiling"
    return $true
}

function Get-PackageCertifyCommit {
    param([string]$Root)
    try {
        $git = Invoke-Logged -FilePath 'git' -Arguments @('-C', $Root, 'rev-parse', '--verify', 'HEAD')
        $ids = @($git.Lines | Where-Object { $_ -match '^[0-9a-f]{40}$' })
        if ($git.Exit -eq 0 -and $ids.Count -eq 1) { return $ids[0] }
    } catch {
        # The provenance check reports failed native command launches as well.
    }
    return '<HEAD unavailable>'
}

function Test-PackageProvenance {
    <#
        ORDERING PROOF (required change R1, restated for the in-run-staging
        design of 2026-11-20 - the ordering is not merely "after the build"):
        inside one full-gate run the steps land in this order:
          [1] release build (cargo build --workspace --locked --release)
          [2] release test suite - the LAST step that can invoke rustc/link.
              Measured 2026-11-20 (issue #43): `cargo test --release --no-run`
              alone rewrites target/release/anim_headless.exe at COMPILE time
              (new hash, +2,048 bytes), so any claim about the release binary's
              bytes is only meaningful after this point, never across runs.
          [3] determinism + long export launch that same path (they run on the
              [2]-rebuilt binary - #43 measured the two build contexts to be
              export-equivalent: identical artifact sha256 AND identical report
              line with the output path held constant)
          [4] in-run staging (Stage-PackageInRun -> packaging/windows/layout.ps1)
              copies the [2]/[3] bytes into a FRESH GUID-named directory
          [5] Test-PackagingLayout hashes the staged files against the manifest
              layout.ps1 wrote in [4]
          [6] this function, comparing the staged package against the release
              directory and the run's own HEAD fingerprint.
        No cargo build step runs between [2] and [6]. If a future edit moves any
        build step after [4], or adds an entry point that reaches this function
        without [1]-[4] having run in the SAME process, the byte comparison
        silently degrades to "matches whatever is in target/release now" -
        which is exactly the defect class #38 found. Keep the order.

        CROSS-RUN RESIDUAL (required change R3): provenance binds
        package -> build dir AT COMPARISON TIME. A package certified in run N is
        only re-certifiable in run N+1 if nothing rebuilt between them - and on
        this machine rebuilds of identical source produce DIFFERENT bytes (five
        distinct hashes from commit f9cbaf7 on 2026-11-20), so "same bytes later"
        is not a goal that can be met. Provenance therefore means "bytes
        produced by THIS run", and that is why layout.ps1 refusing an existing
        -OutDir is load-bearing, not fussiness. A -PackagingReport run against a
        directory staged earlier checks the recorded commit and dirty flag, but
        its byte pairs against the live release dir are a point-in-time claim
        about the CURRENT directory contents, not about the staging moment.
        The same qualification applies to Test-PackagingLayout's
        file-vs-manifest hashes: sound inside one run, noise across runs.
    #>
    param(
        [string]$Root = $RepoRoot,
        [string]$PackagePath = $PackageDir,
        [string]$ReleaseDir = (Join-Path $TargetDir 'release'),
        [string]$CertifyCommit = '',
        [switch]$WarnOnly
    )
    $problems = @()
    $evidence = @()
    $manifestPath = Join-Path $PackagePath 'manifest.json'
    try {
        if (-not (Test-Path -LiteralPath $manifestPath -ErrorAction Stop)) { return $true }
        $json = Get-Content -LiteralPath $manifestPath -Raw -ErrorAction Stop
        $m = ConvertFrom-Json -InputObject $json -ErrorAction Stop
        if ($m -isnot [pscustomobject] -or $json.TrimStart()[0] -ne '{') {
            throw 'expected a JSON object'
        }
        if ([string]::IsNullOrWhiteSpace($CertifyCommit)) {
            $CertifyCommit = Get-PackageCertifyCommit -Root $Root
        }
        $recorded = '<missing>'
        if (Test-FieldPresent -Object $m -Name 'engine_commit') {
            $recorded = [string]$m.engine_commit
            if ([string]::IsNullOrWhiteSpace($recorded)) { $recorded = '<empty>' }
        }
        if ($CertifyCommit -notmatch '^[0-9a-f]{40}$' -or $recorded -ne $CertifyCommit) {
            $problems += "manifest engine_commit=$recorded, certified commit=$CertifyCommit"
        }
        if (-not (Test-FieldPresent -Object $m -Name 'source_dirty')) {
            $problems += 'manifest records no source_dirty'
        } elseif ($m.source_dirty -isnot [bool]) {
            $problems += 'manifest source_dirty must be a JSON boolean'
        } elseif ($m.source_dirty) {
            $problems += 'staged from a dirty tree'
        }
        foreach ($name in @('anim_headless.exe', 'anim_app.exe')) {
            $staged = Join-Path $PackagePath $name
            $built = Join-Path $ReleaseDir $name
            try {
                foreach ($path in @($staged, $built)) {
                    if (-not (Test-Path -LiteralPath $path -PathType Leaf -ErrorAction Stop)) {
                        throw "required executable missing at $path"
                    }
                }
                $a = (Get-FileHash -LiteralPath $staged -Algorithm SHA256 -ErrorAction Stop).Hash
                $b = (Get-FileHash -LiteralPath $built -Algorithm SHA256 -ErrorAction Stop).Hash
                $pair = "$name SHA256 staged=$a release=$b"
                if ($a -ne $b) { $problems += $pair } else { $evidence += $pair }
            } catch {
                $problems += "cannot compare $name ($($_.Exception.Message))"
            }
        }
    } catch {
        $problems += "cannot verify $manifestPath ($($_.Exception.Message))"
    }
    if ($problems.Count -eq 0) {
        Write-Pass "package provenance commit=$CertifyCommit release=$ReleaseDir $($evidence -join ', ')"
        return $true
    }
    foreach ($problem in $problems) {
        $reason = "package provenance: $problem"
        if ($WarnOnly) {
            Write-Warn $reason
            $script:Skipped += $reason
        } else {
            $null = Write-Fail $reason
        }
    }
    return [bool]$WarnOnly
}

function Stage-PackageInRun {
    <#
        Step [4] of the ordering proof in Test-PackageProvenance's header: the
        release suite is measured to rewrite target/release/anim_headless.exe
        (issue #43), so staging that happens BEFORE the gate cannot certify the
        bytes the gate then runs on. Staging has to happen inside the certified
        run, after every build step, into a directory that did not exist before
        this call - layout.ps1 refuses an existing -OutDir, so each run gets a
        fresh GUID-named sibling of -PackageDir and the byte comparison is
        within-run by construction. Returns the staged directory, or $null
        after recording the failure.
    #>
    param(
        [string]$Root = $RepoRoot,
        [string]$ReleaseTarget = $TargetDir,
        [string]$BasePackageDir = $PackageDir
    )
    $out = Join-Path (Split-Path $BasePackageDir -Parent) ('anim_engine_package_run_' + [guid]::NewGuid().ToString('N'))
    $layout = Join-Path $Root 'packaging\windows\layout.ps1'
    $log = Join-Path $ReleaseTarget 'verify_staging.log'
    $r = Invoke-Logged -FilePath 'powershell.exe' -Arguments @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $layout,
        '-TargetDir', $ReleaseTarget, '-OutDir', $out
    ) -LogPath $log
    if ($r.Exit -ne 0) {
        $null = Write-Fail "in-run staging failed (exit $($r.Exit)); see $log"
        return $null
    }
    if (-not (Test-Path -LiteralPath (Join-Path $out 'manifest.json') -PathType Leaf)) {
        $null = Write-Fail "in-run staging exited 0 but wrote no manifest.json in $out"
        return $null
    }
    Write-Pass "package staged in-run from this run's release bytes at $out"
    return $out
}

function Get-BinTargetsFromMetadata {
    <#
        `cargo metadata --no-deps` has NO top-level `targets` key: the arrays
        live on each entry of `packages[]`. Reading `.targets` returns nothing,
        which made Test-BinTargetCoverage believe every allowlisted target had
        been deleted - and the -SelfTest control missed it because the control
        supplied the list BY HAND, exercising the checker's logic but not the
        plumbing that feeds it. Hence the vacuity guard in the caller.
    #>
    param([string]$MetadataJson)
    $parsed = $MetadataJson | ConvertFrom-Json
    if ($null -eq $parsed) { return @() }
    return @($parsed.packages | ForEach-Object { $_.targets } |
        Where-Object { $null -ne $_ -and ($_.kind -contains 'bin') } |
        ForEach-Object { $_.name } | Sort-Object -Unique)
}

function Test-BinTargetCoverage {
    param(
        [string[]]$BinTargets,
        [string]$AllowListFile = (Join-Path $RepoRoot "tools\bin_target_allowlist.txt")
    )
    # Every bin the workspace builds is either EXERCISED by this gate or
    # allowlisted with a reason; otherwise it is a target nobody runs.
    $invoked = @(
        "anim_headless",   # determinism + long export steps below
        "g3_probe",        # crates/anim_scene/tests/evaluation.rs
        "g4_probe",        # crates/anim_sim/tests/cross_process.rs
        "wp00_gpu",        # adapter pre-gate
        "wp00_adapter",    # Test-ProbeReports (2026-11-18; see its header for why)
        "wp00_media",      # Test-ProbeReports
        "wp00_export",     # Test-ProbeReports
        "wp00_replace"     # Test-ProbeReports
    )
    # A claim about what the gate RUNS must not live only in a comment: if the step
    # below is ever deleted, this list would still assert it happens, and the file
    # would be back to certifying evidence it throws away. So each probe named above
    # is checked against this script's own text before the list is trusted.
    $scriptText = Get-Content $PSCommandPath -Raw
    foreach ($bin in @("wp00_adapter", "wp00_media", "wp00_export", "wp00_replace")) {
        if ($scriptText -notmatch 'Test-ProbeReports -Root') {
            return Write-Fail "$invoked claims $bin is invoked, but this script contains no Test-ProbeReports step"
        }
    }
    if ($scriptText -notmatch "Invoke-Probe -Root \`$Root -Bin 'wp00_gpu'") {
        return Write-Fail "wp00_gpu is claimed as invoked but the pre-gate no longer calls Invoke-Probe for it"
    }
    if (-not (Test-Path $AllowListFile)) { return Write-Fail "bin target allowlist missing: $AllowListFile" }
    $allowed = @{}
    foreach ($l in (Get-Content $AllowListFile)) {
        if (-not $l -or $l -match '^\s*#') { continue }
        $parts = $l -split '\|', 2
        $allowed[$parts[0].Trim()] = if ($parts.Count -gt 1) { $parts[1].Trim() } else { "" }
    }
    $unknown = @($BinTargets | Where-Object { $invoked -notcontains $_ -and -not $allowed.ContainsKey($_) })
    if ($unknown.Count -gt 0) {
        $unknown | ForEach-Object { Write-Host "    $_ is built by no gate step" -ForegroundColor Red }
        return Write-Fail "Unexercised bin targets: add an invocation or list them in $AllowListFile with a reason"
    }
    $stale = @($allowed.Keys | Where-Object { $BinTargets -notcontains $_ })
    if ($stale.Count -gt 0) { return Write-Fail "$AllowListFile lists $stale which no longer exist - prune it" }
    Write-Pass "All $($BinTargets.Count) bin targets are gate-invoked or allowlisted ($($allowed.Count) allowlisted)"
    return $true
}

function Get-DeclaredFeatures {
    <#
        Every non-default feature declared by any member crate. Split out so
        -SelfTest can assert the scanner is not silently returning nothing: a
        coverage check that parses zero features passes by construction, which
        is exactly how two regex attempts here first behaved.
    #>
    param([string]$Root = $RepoRoot)
    $declared = @()
    foreach ($toml in (Get-ChildItem -Path (Join-Path $Root "crates") -Recurse -Filter Cargo.toml -Depth 2)) {
        # Parse the [features] table LINE BY LINE. A regex block capture cannot
        # work: feature VALUES contain '[' (`default = []`), so any `[^\[]*`
        # capture stops on the first feature it reads.
        $inFeatures = $false
        foreach ($rawLine in ((Get-Content $toml.FullName) -split "`r?`n")) {
            $line = $rawLine.Trim()
            if ($line -eq '[features]') { $inFeatures = $true; continue }
            if (-not $line) { continue }
            if ($inFeatures -and $line.StartsWith('[')) { $inFeatures = $false; continue }
            if ($inFeatures -and $line -match '^([A-Za-z0-9_-]+)\s*=') {
                $name = $Matches[1]
                if ($name -ne 'default') { $declared += $name }
            }
        }
    }
    return @($declared | Sort-Object -Unique)
}

function Test-FeatureCoverage {
    param(
        [string]$Root = $RepoRoot,
        [string]$AllowListFile = "tools\feature_allowlist.txt"
    )
    $allowPath = Join-Path $Root $AllowListFile
    if (-not (Test-Path $allowPath)) { return Write-Fail "feature allowlist missing: $allowPath" }
    $covered = @{}
    foreach ($l in (Get-Content $allowPath)) {
        if (-not $l -or $l -match '^\s*#') { continue }
        $parts = $l -split '\|', 2
        $covered[$parts[0].Trim()] = if ($parts.Count -gt 1) { $parts[1].Trim() } else { "" }
    }
    $declared = Get-DeclaredFeatures -Root $Root
    $uncovered = @($declared | Where-Object { -not $covered.ContainsKey($_) })
    if ($uncovered.Count -gt 0) {
        $uncovered | ForEach-Object { Write-Host "    feature '$_' has cfg-gated code no gate compiles" -ForegroundColor Red }
        return Write-Fail "Features without compile coverage: $uncovered (add them to $AllowListFile with the command that builds them)"
    }
    Write-Pass "Every non-default feature has a declared build coverage ($($declared.Count) features)"
    return $true
}

function Remove-RustProse {
    <#
        Blank the CONTENT of comments and string/char literals, keeping every
        newline, so a text scan sees only the code the compiler reads.

        WHY THIS EXISTS (measured, not theoretical): the first version of
        Test-AllowSuppressions ran Select-String over raw file bytes, so the
        ADR-0022 debt note in crates/anim_audio/src/plan.rs - prose that
        LITERALLY quotes `#[allow(dead_code)]` - registered as a phantom
        suppression site and made the register report "out of step" against
        code that contains no allowance at all. A ratchet whose count can be
        moved by writing a sentence is not a ratchet.

        Deliberate scope: Rust block comments NEST, so the comment scanner
        carries a depth counter instead of stopping at the first `*/`; raw
        strings are matched by their hash run (r#"..."# is where tests embed
        WGSL and Rust fixtures, exactly the files a naive `"`-scan would
        desynchronise on); `//` inside a string is not a comment, and an
        apostrophe starting a lifetime is not a string literal.
        Mis-parsing here can only ever blank too little or too much TEXT, and
        both self-test controls below pin which way it fails: real code always
        counts, prose never does.
    #>
    param(
        [string]$Text,
        [switch]$CommentsOnly
    )
    if ([string]::IsNullOrEmpty($Text)) { return "" }
    $c = $Text.ToCharArray()
    $n = $c.Length
    $sb = New-Object System.Text.StringBuilder $n
    $identCh = { param($k) $k -match '[A-Za-z0-9_]' }
    $i = 0
    while ($i -lt $n) {
        $ch = $c[$i]
        $nx = if ($i + 1 -lt $n) { $c[$i + 1] } else { [char]0 }
        # ---- line comment ----------------------------------------------------
        if ($ch -eq '/' -and $nx -eq '/') {
            while ($i -lt $n -and $c[$i] -ne "`n") { $i++ }
            continue
        }
        # ---- block comment, with nesting -------------------------------------
        if ($ch -eq '/' -and $nx -eq '*') {
            $i += 2
            $depth = 1
            while ($i -lt $n -and $depth -gt 0) {
                $nx2 = if ($i + 1 -lt $n) { $c[$i + 1] } else { [char]0 }
                if ($c[$i] -eq '/' -and $nx2 -eq '*') { $depth++; $i += 2 }
                elseif ($c[$i] -eq '*' -and $nx2 -eq '/') { $depth--; $i += 2 }
                else { if ($c[$i] -eq "`n") { [void]$sb.Append("`n") }; $i++ }
            }
            continue
        }
        # ---- raw string: r"..." / r#"..."# / br#"..."# -----------------------
        if ($ch -eq 'r' -or ($ch -eq 'b' -and $nx -eq 'r')) {
            $prev = if ($i -gt 0) { $c[$i - 1] } else { [char]0 }
            if (-not (& $identCh $prev)) {
                $j = if ($ch -eq 'b') { $i + 1 } else { $i }
                if ($c[$j] -eq 'r') {
                    $k = $j + 1
                    $hashes = 0
                    while ($k -lt $n -and $c[$k] -eq '#') { $hashes++; $k++ }
                    if ($k -lt $n -and $c[$k] -eq '"') {
                        $litStart = $i
                        $i = $k + 1
                        while ($i -lt $n) {
                            if ($c[$i] -eq '"') {
                                $h = 0
                                while ($h -lt $hashes -and $i + 1 + $h -lt $n -and $c[$i + 1 + $h] -eq '#') { $h++ }
                                if ($h -eq $hashes) { $i += 1 + $hashes; break }
                            }
                            $i++
                        }
                        Flush-Literal -sb $sb -Text $Text -Start $litStart -End $i -CommentsOnly:$CommentsOnly
                        continue
                    }
                }
            }
        }
        # ---- char literal vs lifetime ----------------------------------------
        if ($ch -eq "'") {
            $isChar = ($nx -eq '\') -or ($i + 2 -lt $n -and $c[$i + 2] -eq "'")
            if ($isChar) {
                $litStart = $i
                $i++
                while ($i -lt $n) {
                    if ($c[$i] -eq "'") { $i++; break }
                    if ($c[$i] -eq '\') { $i += 2; continue }
                    $i++
                }
                Flush-Literal -sb $sb -Text $Text -Start $litStart -End $i -CommentsOnly:$CommentsOnly
                continue
            }
        }
        # ---- ordinary string --------------------------------------------------
        if ($ch -eq '"') {
            $litStart = $i
            $i++
            while ($i -lt $n) {
                if ($c[$i] -eq '\') { $i += 2; continue }
                if ($c[$i] -eq '"') { $i++; break }
                $i++
            }
            Flush-Literal -sb $sb -Text $Text -Start $litStart -End $i -CommentsOnly:$CommentsOnly
            continue
        }
        [void]$sb.Append($ch)
        $i++
    }
    return $sb.ToString()
}

function Flush-Literal {
    <#
        Emits one consumed string/char literal. -CommentsOnly keeps the literal
        VERBATIM, because a path dependency lives IN a literal:
        `include_str!("../schemas/x.json")` or
        `let p = "assets/config/audio_settings.toml"` is exactly what the
        schema-absence and unreferenced-data guards must SEE, and blanking it
        would make a real code dependency invisible - the opposite failure
        direction from the suppression/weak-assertion counts, which must NOT see
        literal contents. One scanner, two modes, because the two questions
        genuinely differ; default (blank) is the counting behaviour.
    #>
    param(
        [System.Text.StringBuilder]$sb,
        [string]$Text,
        [int]$Start,
        [int]$End,
        [switch]$CommentsOnly
    )
    if ($End -le $Start) { return }
    $slice = $Text.Substring($Start, $End - $Start)
    if ($CommentsOnly) { [void]$sb.Append($slice); return }
    foreach ($ch in $slice.ToCharArray()) { if ($ch -eq "`n") { [void]$sb.Append("`n") } }
}

function Measure-AllowSuppressions {
    <#
        Per-file `#[allow(dead_code)]` / `#[allow(unused*)]` counts, measured
        from CODE ONLY (Remove-RustProse). Single source of truth for both
        Test-AllowSuppressions and the -DataReport listing: when the gate and
        the report each carry their own scan, the register can be regenerated
        from a measurement the enforcing check does not make. That is the
        definition of a ratchet that does not ratchet.
    #>
    param([string]$Root = $RepoRoot)
    $now = @{}
    foreach ($f in (Get-ChildItem -Path (Join-Path $Root "crates") -Recurse -Filter *.rs -File)) {
        $code = Remove-RustProse (Get-Content $f.FullName -Raw)
        $hits = [regex]::Matches($code, '#\[allow\((dead_code|unused)')
        if ($hits.Count -eq 0) { continue }
        $rel = $f.FullName.Substring($Root.Length) -replace '^[\\/]', '' -replace '\\', '/'
        $now[$rel] = $hits.Count
    }
    return $now
}

function Get-WorkspaceSources {
    <#
        Every Rust file that can DECLARE or CONSUME a public item, attributed to
        its crate and to a role:
          src      - shipped library code
          dev      - tests/examples/benches of the SAME crate
          external - any other crate's code, or tools/, schemas/, config/
        The split matters: an item referenced only by its own crate's tests is
        NOT the same defect as one referenced by nothing at all. ADR-0022's
        item-26 correction is the precedent - `merge::review_status` was called
        "re-exported, unused" and was in fact exercised by a same-crate test, so
        deleting it would have deleted coverage.
    #>
    param([string]$Root = $RepoRoot)
    $files = @()
    foreach ($crateDir in (Get-ChildItem -Path (Join-Path $Root "crates") -Directory)) {
        $crate = $crateDir.Name
        foreach ($f in (Get-ChildItem -Path $crateDir.FullName -Recurse -Filter *.rs -File)) {
            $rel = $f.FullName.Substring($Root.Length) -replace '^[\\/]', '' -replace '\\', '/'
            $role = if ($rel -match "^crates/$([regex]::Escape($crate))/(src|tests|examples|benches)/") {
                if ($Matches[1] -eq 'src') { 'src' } else { 'dev' }
            } else { 'src' }
            $files += [pscustomobject]@{ Path = $rel; Full = $f.FullName; Crate = $crate; Role = $role }
        }
    }
    foreach ($extra in @("tools", "tests", "schemas", "config", "benchmarks")) {
        $dir = Join-Path $Root $extra
        if (-not (Test-Path $dir)) { continue }
        foreach ($f in (Get-ChildItem -Path $dir -Recurse -Include *.rs, *.ps1, *.py, *.toml, *.json -File)) {
            $rel = $f.FullName.Substring($Root.Length) -replace '^[\\/]', '' -replace '\\', '/'
            $files += [pscustomobject]@{ Path = $rel; Full = $f.FullName; Crate = '<external>'; Role = 'external' }
        }
    }
    $gate = Join-Path $Root "tools\verify_release.ps1"
    if ((Test-Path $gate) -and -not ($files | Where-Object { $_.Path -eq 'tools/verify_release.ps1' })) {
        $files += [pscustomobject]@{
            Path = 'tools/verify_release.ps1'; Full = $gate; Crate = '<external>'; Role = 'external'
        }
    }
    return $files
}

function Measure-DeadSurface {
    <#
        Returns @{ Orphans; InternalOnly; Declared; ExternalRef }.

        Definition of ORPHAN (the class this gate ratchets): a `pub` item
        declared in some crate's src/ whose identifier occurs NOWHERE else in
        the workspace - not in another crate's sources, not in its own crate's
        tests or examples, not in the tooling. Such an item is API surface that
        looks shipped and is reachable by nobody; it is the crates/anim_anim_core
        defect one level further down (ADR-0022 item 25).

        Text-sweep caveat, recorded rather than hidden: dynamic dispatch,
        `use path::*` globs, derive-generated access and serde-driven field use
        can produce a false orphan. That is why the output is a BASELINE to
        ratchet against (new names fail, resolved names must be pruned) rather
        than an automatic deletion list.
    #>
    param([string]$Root = $RepoRoot)
    $files = Get-WorkspaceSources -Root $Root
    # identifier occurrences, attributed per crate-and-role
    $seen = @{}
    $declRegex = '(?m)^[ \t]*pub[ \t]+(?:const|static|fn|unsafe[ \t]+fn|extern[ \t]+fn|trait|struct|enum|type|mod)[ \t]+([A-Za-z_][A-Za-z0-9_]*)'
    $decls = @{}
    $ident = [regex]'[A-Za-z_][A-Za-z0-9_]*'
    foreach ($f in $files) {
        $text = Get-Content $f.Full -Raw
        if (-not $text) { continue }
        $key = "$($f.Crate)|$($f.Role)"
        $bucket = $seen[$key]
        if (-not $bucket) { $bucket = @{}; $seen[$key] = $bucket }
        foreach ($m in $ident.Matches($text)) {
            $n = $m.Value
            $bucket[$n] = 1 + [int]$bucket[$n]
        }
        # SECOND census: the SAME corpus with comments blanked and string literals
        # kept (Remove-RustProse -CommentsOnly). Comparing the two tells us which
        # items are kept alive by PROSE rather than by code - the leniency this
        # register has always disclosed in words ("a doc-comment mention can hide a
        # real one") and never measured. Measured here because a disclosed
        # limitation with no number attached is still an unmeasured claim, and
        # because an ad-hoc shell stripper produced a wild, wrong figure (609) by
        # mangling string literals - see tools/orphan_exports.txt.
        $codeKey = "$($f.Crate)|$($f.Role)|code"
        $cbucket = $seen[$codeKey]
        if (-not $cbucket) { $cbucket = @{}; $seen[$codeKey] = $cbucket }
        $codeText = if ($f.Full -match '\.rs$') { Remove-RustProse -Text $text -CommentsOnly } else { $text }
        foreach ($m in $ident.Matches($codeText)) {
            $n = $m.Value
            $cbucket[$n] = 1 + [int]$cbucket[$n]
        }
        if ($f.Role -eq 'src') {
            foreach ($m in [regex]::Matches($text, $declRegex)) {
                $name = $m.Groups[1].Value
                $dkey = "$($f.Crate)|$name"
                $decls[$dkey] = $true
            }
        }
    }
    $orphans = @()
    $internalOnly = @()
    $commentSupported = @()
    $externalRef = 0
    foreach ($dkey in $decls.Keys) {
        $parts = $dkey -split '\|'
        $crate = $parts[0]
        $name = $parts[1]
        $outside = 0
        $insideSrc = 0
        $insideDev = 0
        $codeOutside = 0
        $codeInsideSrc = 0
        $codeInsideDev = 0
        foreach ($key in $seen.Keys) {
            $kp = $key -split '\|'
            if ($kp.Count -eq 3) { continue }   # the -CommentsOnly census, below
            $count = [int]$seen[$key][$name]
            if ($count -eq 0) { continue }
            if ($kp[0] -ne $crate) { $outside += $count }
            elseif ($kp[1] -eq 'dev') { $insideDev += $count }
            else { $insideSrc += $count }
        }
        foreach ($key in $seen.Keys) {
            $kp = $key -split '\|'
            if ($kp.Count -ne 3) { continue }
            $count = [int]$seen[$key][$name]
            if ($count -eq 0) { continue }
            if ($kp[0] -ne $crate) { $codeOutside += $count }
            elseif ($kp[1] -eq 'dev') { $codeInsideDev += $count }
            else { $codeInsideSrc += $count }
        }
        # An item is "kept alive by prose" when the raw sweep calls it used but the
        # code-only sweep calls it an orphan: every reference outside its own
        # declaration line sits in a comment.
        if (($outside -gt 0) -or ($insideSrc -gt 1) -or ($insideDev -gt 0)) {
            if (($codeOutside -eq 0) -and ($codeInsideSrc -le 1) -and ($codeInsideDev -eq 0)) {
                $commentSupported += "$crate::$name"
            }
        }
        if ($outside -gt 0) { $externalRef++; continue }
        # Inside src: the declaration itself accounts for one occurrence, plus
        # `pub use` re-exports and intra-crate calls.
        $usedInsideCrate = ($insideSrc -gt 1) -or ($insideDev -gt 0)
        if ($usedInsideCrate) { $internalOnly += "$crate::$name" }
        else { $orphans += "$crate::$name" }
    }
    return @{
        Orphans          = @($orphans | Sort-Object)
        InternalOnly     = @($internalOnly | Sort-Object)
        Declared         = $decls.Count
        ExternalRef      = $externalRef
        CommentSupported = @($commentSupported | Sort-Object)
    }
}

function Test-DeadSurface {
    param(
        [string]$Root = $RepoRoot,
        [string]$BaselineFile = "tools\orphan_exports.txt",
        [hashtable]$Measured = $null
    )
    $baselinePath = Join-Path $Root $BaselineFile
    if (-not (Test-Path $baselinePath)) {
        return Write-Fail "dead-surface baseline missing: $baselinePath - the orphan count is unverifiable"
    }
    $baseline = @(Get-Content $baselinePath | Where-Object { $_ -and $_ -notmatch '^\s*#' } |
        ForEach-Object { ($_ -split '\|', 2)[0].Trim() })
    $m = if ($Measured) { $Measured } else { Measure-DeadSurface -Root $Root }
    $newOnes = @($m.Orphans | Where-Object { $baseline -notcontains $_ })
    $resolved = @($baseline | Where-Object { $m.Orphans -notcontains $_ })
    if ($newOnes.Count -gt 0) {
        $newOnes | ForEach-Object { Write-Host "    $_ is pub with zero references anywhere else" -ForegroundColor Red }
        return Write-Fail "$($newOnes.Count) new orphaned pub item(s) - consume them, delete them, or add them to $BaselineFile with a reason (ADR-0023: dead surface is the anim_anim_core defect one level down)"
    }
    if ($resolved.Count -gt 0) {
        $resolved | ForEach-Object { Write-Host "    $_ no longer orphaned" -ForegroundColor Yellow }
        return Write-Fail "$BaselineFile lists $($resolved.Count) item(s) that now have references - prune them so the register stays true"
    }
    # THE HEADER'S FOUR NUMBERS WERE UNENFORCED. The register's own comment
    # block advertises declared / cross-crate / internal-only / orphan counts,
    # and until now only the ORPHAN NAMES were compared, so the three other
    # figures could rot silently while the gate stayed green - a register whose
    # prose is not checked is the exact defect class ADR-0023 exists to close,
    # and this pass found it in its own numbers twice (the stale trio below and
    # the unenforced 72nd weak assertion). The recorded orphan count is compared
    # too, which also repairs the pass message that printed $m.Orphans.Count
    # twice and labelled the second copy "baseline": a message that shows one
    # number under two names proves nothing about agreement.
    $raw = Get-Content $baselinePath -Raw
    $recorded = @{}
    foreach ($pair in @(
            @('declared', '#\s*declared pub items\s+(\d+)'),
            @('cross', '#\s*consumed cross-crate\s+(\d+)'),
            @('internal', '#\s*internal-only\s+(\d+)'),
            @('orphans', '#\s*orphans \(this file\)\s+(\d+)')
        )) {
        if ($raw -match $pair[1]) { $recorded[$pair[0]] = [int]$Matches[1] }
    }
    $drift = @()
    foreach ($k in @('declared', 'cross', 'internal', 'orphans')) {
        if (-not $recorded.ContainsKey($k)) {
            $drift += "$k is not recorded in $BaselineFile's header - the register no longer advertises its own measurement"
            continue
        }
        $now = switch ($k) {
            'declared' { $m.Declared }
            'cross' { $m.ExternalRef }
            'internal' { $m.InternalOnly.Count }
            'orphans' { $m.Orphans.Count }
        }
        if ($recorded[$k] -ne $now) {
            $drift += "${k}: $BaselineFile records $($recorded[$k]), measured $now - regenerate the header with -DeadSurfaceReport"
        }
    }
    if ($drift.Count -gt 0) {
        $drift | ForEach-Object { Write-Host "    $_" -ForegroundColor Red }
        return Write-Fail "$BaselineFile header numbers disagree with the scan (ADR-0023: an unenforced register number is a claim, not a measurement)"
    }
    Write-Pass ("orphaned pub items: {0} (register records {4}); {1} internal-only, {2} of {3} declared items consumed cross-crate; {5} of those are referenced ONLY in comments, so a code-only sweep would call them orphans (disclosed leniency, ADR-0023)" -f `
            $m.Orphans.Count, $m.InternalOnly.Count, $m.ExternalRef, $m.Declared, $recorded['orphans'], @($m.CommentSupported).Count)
    return $true
}

function Test-AllowSuppressions {
    <#
        Every `#[allow(dead_code)]` / `#[allow(unused*)]` in the workspace is an
        ADMITTED blind spot: it silences exactly the lint that would show a
        declaration nobody consumes. ADR-0022 item 26 spent effort DELETING dead
        code (`safe_atan2`, `apply_limits`), and the sweep that found them was
        manual - so the suppressions that keep new dead code invisible were never
        counted. This freezes the count per file; it may go down, and going down
        without updating the file fails too, so the register cannot rot upward
        through "temporary" allowances.
    #>
    param(
        [string]$Root = $RepoRoot,
        [string]$BaselineFile = "tools\allow_suppressions.txt",
        [hashtable]$Measured = $null
    )
    $path = Join-Path $Root $BaselineFile
    if (-not (Test-Path $path)) { return Write-Fail "suppression baseline missing: $path" }
    $baseline = @{}
    foreach ($line in (Get-Content $path)) {
        if (-not $line -or $line -match '^\s*#') { continue }
        $parts = $line -split '\|', 2
        $baseline[$parts[0].Trim()] = [int]$parts[1].Trim()
    }
    $now = if ($Measured) { $Measured } else { Measure-AllowSuppressions -Root $Root }
    $worse = @($now.Keys | Where-Object { $baseline.ContainsKey($_) -and $now[$_] -gt $baseline[$_] })
    $brandNew = @($now.Keys | Where-Object { -not $baseline.ContainsKey($_) })
    $stale = @($baseline.Keys | Where-Object { (-not $now.ContainsKey($_)) -or ($now[$_] -lt $baseline[$_]) })
    $ok = $true
    if ($brandNew.Count -gt 0) {
        $brandNew | ForEach-Object { Write-Host "    $_ introduces suppressions with no baseline entry" -ForegroundColor Red }
        $ok = $false
    }
    if ($worse.Count -gt 0) {
        foreach ($k in $worse) {
            Write-Host "    ${k}: $($now[$k]) suppressions, baseline records $($baseline[$k])" -ForegroundColor Red
        }
        $ok = $false
    }
    if ($stale.Count -gt 0) {
        foreach ($k in $stale) {
            $current = if ($now.ContainsKey($k)) { $now[$k] } else { 0 }
            Write-Host "    ${k}: now $current suppressions, baseline records $($baseline[$k]) - LOWER the number" -ForegroundColor Yellow
        }
        $ok = $false
    }
    if (-not $ok) {
        return Write-Fail "#[allow(dead_code/unused)] drift - fix the suppression or record it deliberately in $BaselineFile (ADR-0023)"
    }
    $total = ($now.Values | Measure-Object -Sum).Sum
    Write-Pass "allow(dead_code/unused) suppressions: $total across $($now.Count) files, at or under every baseline entry"
    return $true
}

function Measure-WeakAssertions {
    <#
        Counts, per crate, the lines containing BOTH `assert!` and `.is_ok()`.
        That is the exact rule written into tools/weak_assertions.txt, so the
        register and the gate cannot drift in their definition. Multi-line
        assertion invocations are not counted, which makes the rule slightly
        permissive by design - a ratchet may undercount, it may not overcount,
        because an overcount makes the "lower it" branch fire on clean code.
    #>
    param([string]$Root = $RepoRoot)
    $counts = @{}
    foreach ($crateDir in (Get-ChildItem -Path (Join-Path $Root "crates") -Directory)) {
        $n = 0
        foreach ($f in (Get-ChildItem -Path $crateDir.FullName -Recurse -Filter *.rs -File)) {
            $code = Remove-RustProse (Get-Content $f.FullName -Raw)
            foreach ($line in ($code -split "`r?`n")) {
                if ($line.Contains('assert!') -and $line.Contains('.is_ok()')) { $n++ }
            }
        }
        if ($n -gt 0) { $counts[$crateDir.Name] = $n }
    }
    return $counts
}

function Test-WeakAssertions {
    <#
        `assert!(x.is_ok())` verifies one bit and nothing about the value inside,
        so a refactor that returns Ok(None) - or Ok(default) after deleting the
        computation - passes. ADR-0022 item f3d460f fixed one such site and the
        pattern survived it, which is why this is ratcheted rather than swept.
        Register and rationale: tools/weak_assertions.txt.
    #>
    param(
        [string]$Root = $RepoRoot,
        [string]$BaselineFile = "tools\weak_assertions.txt",
        [hashtable]$Measured = $null
    )
    $path = Join-Path $Root $BaselineFile
    if (-not (Test-Path $path)) { return Write-Fail "weak-assertion register missing: $path" }
    $baseline = @{}
    foreach ($line in (Get-Content $path)) {
        if (-not $line -or $line -match '^\s*#') { continue }
        $parts = $line -split '\|', 2
        if ($parts.Count -lt 2) { continue }
        $baseline[$parts[0].Trim()] = [int]$parts[1].Trim()
    }
    $now = if ($Measured) { $Measured } else { Measure-WeakAssertions -Root $Root }

    $grown = @($now.Keys | Where-Object { $baseline.ContainsKey($_) -and $now[$_] -gt $baseline[$_] })
    $unlisted = @($now.Keys | Where-Object { -not $baseline.ContainsKey($_) })
    # A crate that reaches ZERO no longer appears in $now at all, so "absent"
    # must count as stale too. Without this the ratchet silently keeps a ceiling
    # for cleanup that already happened - and its own control proved it did.
    $stale = @($baseline.Keys | Where-Object {
            (-not $now.ContainsKey($_)) -or ($now[$_] -lt $baseline[$_])
        })
    $ok = $true
    foreach ($k in $unlisted) {
        Write-Host "    ${k}: $($now[$k]) weak assertions with no register row" -ForegroundColor Red
        $ok = $false
    }
    foreach ($k in $grown) {
        Write-Host "    ${k}: $($now[$k]) weak assertions, ceiling $($baseline[$k])" -ForegroundColor Red
        $ok = $false
    }
    foreach ($k in $stale) {
        # A crate that reached ZERO is absent from $now, so printing $now[$k]
        # here rendered "now , ceiling still 3" - a message that hid which of
        # "zero sites" and "scanner found nothing at all" had happened.
        $current = if ($now.ContainsKey($k)) { $now[$k] } else { 0 }
        Write-Host "    ${k}: now $current, ceiling still $($baseline[$k]) - LOWER it" -ForegroundColor Yellow
        $ok = $false
    }
    if (-not $ok) {
        return Write-Fail "weak-assertion drift - assert on the VALUE inside Ok(..), or record the removal in $BaselineFile (ADR-0023)"
    }
    $total = ($now.Values | Measure-Object -Sum).Sum
    Write-Pass "weak assertions (assert!(..is_ok())): $total across $($now.Count) crates, at or under every ceiling"
    return $true
}

function Test-ReferencedDataFiles {
    <#
        A data file no code path opens is a claim of coverage that cannot
        execute - the schemas/project/project_v1.schema.json case: it pinned
        schema_version to 1 while the Rust type emits 2, and NOTHING reads the
        schemas, so the "versioned JSON schemas" comments were pure fiction.
        Every file under the tracked data directories must therefore be named by
        some source or tool file, or be allowlisted WITH A REASON.
    #>
    param(
        [string]$Root = $RepoRoot,
        [string]$AllowListFile = "tools\unreferenced_data_allowed.txt",
        [string[]]$Dirs = @("assets", "config", "schemas", "artifacts", "tests"),
        [string[]]$SceneDirs = @()
    )
    if ($SceneDirs.Count -eq 0) {
        $bench = Join-Path $Root "benchmarks\scenes"
        if (Test-Path $bench) {
            $SceneDirs = @(Get-ChildItem -Path $bench -Directory | ForEach-Object { $_.Name })
        }
    }
    $allowPath = Join-Path $Root $AllowListFile
    $allowed = @{}
    if (Test-Path $allowPath) {
        foreach ($line in (Get-Content $allowPath)) {
            if (-not $line -or $line -match '^\s*#') { continue }
            $parts = $line -split '\|', 2
            $allowed[$parts[0].Trim()] = if ($parts.Count -gt 1) { $parts[1].Trim() } else { "" }
        }
    } else {
        return Write-Fail "data-file allowlist missing: $allowPath"
    }
    # One corpus of every referenceable source, scanned once. Markdown is
    # DELIBERATELY EXCLUDED: STATUS.md/HANDOVER.md/FILE_INDEX.md name these
    # paths as documentation, and a prose mention is not a code path opening a
    # file. Including it would let someone satisfy this guard by writing the
    # filename in a doc - the same "claim of coverage" defect the guard exists
    # to catch (schemas/project/project_v1.schema.json was referenced by nothing
    # but comments while its pinned version was already wrong).
    $corpus = New-Object System.Text.StringBuilder
    foreach ($f in (Get-WorkspaceSources -Root $Root)) {
        $raw = Get-Content $f.Full -Raw
        if (-not $raw) { continue }
        # Comments are stripped, LITERALS ARE KEPT. A file named only inside a
        # comment is not a code path opening it - that is the very fiction this
        # guard exists to catch, and the raw-text version of this corpus let
        # `//! schemas/...` prose satisfy it. String literals stay because the
        # path dependency of `include_str!`/`File::open` lives IN the literal, so
        # the counting-mode stripper (which blanks literals too) would be wrong
        # here: -CommentsOnly is the mode that answers THIS question.
        $code = Remove-RustProse -Text $raw -CommentsOnly
        if ($code) { [void]$corpus.AppendLine($code) }
    }
    $text = $corpus.ToString()
    $unreferenced = @()
    # Entries ending in '/' cover GENERATED output (the wp00 probe reports are
    # written through a constructed filename, so their basenames appear nowhere
    # as literals); entries without a trailing slash are exact file paths.
    $dirKeys = @($allowed.Keys | Where-Object { $_.EndsWith('/') })
    $fileKeys = @($allowed.Keys | Where-Object { -not $_.EndsWith('/') })
    foreach ($d in $Dirs) {
        $dir = Join-Path $Root $d
        if (-not (Test-Path $dir)) { continue }
        foreach ($f in (Get-ChildItem -Path $dir -Recurse -File)) {
            $rel = $f.FullName.Substring($Root.Length) -replace '^[\\/]', '' -replace '\\', '/'
            if ($fileKeys -contains $rel) { continue }
            if (@($dirKeys | Where-Object { $rel.StartsWith($_) }).Count -gt 0) { continue }
            if (-not $text.Contains($f.Name)) { $unreferenced += $rel }
        }
    }
    # Benchmark SCENES are checked by directory name: `manifest.json` is
    # referenced by every scene through a shared literal, so a per-file check
    # cannot see that test_b..test_e are never loaded by any digest test.
    foreach ($s in $SceneDirs) {
        $sceneRel = "benchmarks/scenes/$s"
        if ($fileKeys -contains $sceneRel) { continue }
        if (@($dirKeys | Where-Object { $sceneRel.StartsWith($_) }).Count -gt 0) { continue }
        if (-not $text.Contains($s)) { $unreferenced += $sceneRel }
    }
    if ($unreferenced.Count -gt 0) {
        $unreferenced | ForEach-Object { Write-Host "    $_ is not opened by any code path" -ForegroundColor Red }
        return Write-Fail "$($unreferenced.Count) unreferenced data file(s) - wire them or record each in $AllowListFile with the reason it stays (ADR-0023)"
    }
    # A generated-output directory entry is legitimate only while something
    # still writes there; otherwise it is excusing stale debris.
    $deadDirs = @($dirKeys | Where-Object { -not $text.Contains((Split-Path $_.TrimEnd('/') -Leaf)) })
    if ($deadDirs.Count -gt 0) {
        $deadDirs | ForEach-Object { Write-Host "    $_ : no code path writes here anymore" -ForegroundColor Red }
        return Write-Fail "$AllowListFile covers $deadDirs whose producer is gone - delete the stale output and the entry"
    }
    $nowUsed = @($fileKeys | Where-Object { $text.Contains((Split-Path $_ -Leaf)) })
    if ($nowUsed.Count -gt 0) {
        $nowUsed | ForEach-Object { Write-Host "    $_ is now referenced by code - remove the allowlist entry" -ForegroundColor Yellow }
        return Write-Fail "$AllowListFile contains $nowUsed - prune it"
    }
    Write-Pass "every data file under $($Dirs -join '/') + benchmarks/scenes is referenced or allowlisted ($($allowed.Count) waived)"
    return $true
}

function Test-NoSchemaDirectory {
    <#
        The decision for this tier was to retire schemas/*.schema.json in favour
        of the Rust types, because the JSON copies had already drifted
        (project_v1.schema.json pinned `"schema_version": { "const": 1 }` while
        crates/anim_project/src/document.rs:20 emits PROJECT_SCHEMA_VERSION = 2,
        and `additionalProperties: false` meant no real v2 document validated)
        and NOTHING read them. Deleting the files with no guard leaves the same
        drift one `git checkout` away, so this pins the ABSENCE: the directory
        must not exist and no CODE may read a path under it. A COMMENT naming it
        is allowed and counted, because ADR-0023 has to be explainable next to the
        code it describes - the first version forbade the string anywhere in a
        source file, which meant an explanatory comment failed the gate.
    #>
    param([string]$Root = $RepoRoot)
    if (Test-Path (Join-Path $Root "schemas")) {
        return Write-Fail "schemas/ exists again - a JSON Schema copy must not return without a reader (ADR-0023: the Rust types in anim_project/anim_commands ARE the contract)"
    }
    $offenders = @()
    $documented = 0
    foreach ($f in (Get-WorkspaceSources -Root $Root)) {
        # This gate file documents the rule and must be allowed to name the path
        # it forbids; excluding it is the difference between a guard and a
        # self-inflicted failure.
        if ($f.Path -eq 'tools/verify_release.ps1') { continue }
        $raw = Get-Content $f.Full -Raw
        if (-not $raw) { continue }
        # WHAT ACTUALLY MATTERS: no CODE may depend on the deleted directory.
        # The first version of this check scanned raw text, so a comment
        # EXPLAINING the ADR-0023 decision failed the gate - which forced the
        # ledger to avoid naming the thing it records, and is the same
        # punctuation-pinning defect this tier has been removing all pass (it
        # caught me twice: once in the suppression register, once here, in my own
        # new test's comment). Now: code is scanned after Remove-RustProse, and a
        # prose mention is counted and DISCLOSED instead of failing, so the pass
        # line never claims more than it checked.
        $code = Remove-RustProse -Text $raw -CommentsOnly
        if ($code.Contains('schemas/')) { $offenders += $f.Path }
        elseif ($raw.Contains('schemas/')) { $documented++ }
    }
    if ($offenders.Count -gt 0) {
        $offenders | ForEach-Object { Write-Host "    $_ has CODE that reads schemas/" -ForegroundColor Red }
        return Write-Fail "dangling schemas/ references in code - point them at the Rust types instead (ADR-0023)"
    }
    Write-Pass "schemas/ is gone; no code path names it ($documented file(s) document the deletion in prose)"
    return $true
}

# ——————————————————————————————— cargo/toolchain steps (full gate only)

function Invoke-AdapterPreGate {
    param([string]$Root = $RepoRoot)
    # Runs BEFORE the test suites: since ADR-0023 the GPU tests hard-fail
    # without an adapter, so this is now a diagnostic convenience rather than
    # the only thing standing between an adapterless box and a green suite.
    # It also RECORDS what the machine is, which ADR-0022 asserted without
    # evidence ("G5 goldens 8/8 live").
    Push-Location $Root
    try {
        # Invoke-Probe deletes any prior report, requires the run to exit 0, and
        # rejects a report whose mtime predates the run. Before this, this line was
        # `Test-Path` on a file NOTHING WROTE - so it has been certifying the
        # 2026-11-04 hand-redirect on every gate run since it was introduced.
        $res = Invoke-Probe -Root $Root -Bin 'wp00_gpu'
        if (-not $res[0]) { return , @($false, "wp00_gpu: $($res[1])") }
        $report = $res[1]
        $discrete = @($report.adapters | Where-Object { $_.device_type -eq "DiscreteGpu" -and $_.driver -like "*NVIDIA*" })
        if ($discrete.Count -eq 0) { return , @($false, "no DiscreteGpu/NVIDIA adapter found - D-11 forbids silent Intel fallback") }
        # The two capabilities STATUS/ADR rows quote as fact. They were never
        # asserted here - the gate read the adapter NAME and stopped, while the
        # ledger claimed "compute_readback_verified / rgba16f_attachment" as
        # gate-verified. A field the report carries and the gate ignores is a
        # claim waiting to be false.
        if (-not [bool]$report.compute_readback_verified) { return , @($false, "wp00_gpu reports compute_readback_verified=false - the spec 9.7 readback path did not verify") }
        if (-not [bool]$report.rgba16f_attachment) { return , @($false, "wp00_gpu reports rgba16f_attachment=false - spec 15.6 requires the RGBA16F attachment format") }
        if ($report.success -ne $true) { return , @($false, "wp00_gpu report success is not true") }
        Write-Pass "adapter present: $($discrete[0].name) (driver $($discrete[0].driver)); compute_readback_verified + rgba16f_attachment asserted from this run's report"
        return , @($true, $discrete[0].name)
    } finally { Pop-Location }
}

function Invoke-Probe {
    <#
        Run one wp00_* probe and hand back its FRESH report.

        THE DEFECT THIS EXISTS FOR (measured 2026-11-18, found by running the
        probes and then looking at the directory): no probe ever wrote a report.
        `probe::emit_and_exit` printed JSON to stdout and exited, and the five
        files in artifacts/probe/ were hand-made shell redirects dated
        2026-11-04. `Invoke-AdapterPreGate` read one of them, so the release gate's
        "adapter present" evidence — quoted in STATUS and ADR rows — was a
        two-week-old file the run had not touched. I ran all four probes on
        2026-11-18: every one exited 0 and every mtime stayed at 2026-11-04.

        Hence three checks that a naive "parse the JSON" step would skip:
          1. the file is DELETED before the run, so a leftover can never satisfy
             the step (same lesson as the determinism runner's pre-seeded
             report.json, repaired earlier this tier);
          2. the file must exist AFTER the run, and the probe must have exited 0;
          3. its mtime must be newer than the moment the run started — an
             existing file is not evidence, a freshly written one is.
    #>
    param(
        [string]$Root = $RepoRoot,
        [Parameter(Mandatory = $true)][string]$Bin
    )
    $reportPath = Join-Path $Root "artifacts\probe\$($Bin)_report.json"
    if (Test-Path $reportPath) { Remove-Item $reportPath -Force }
    $started = Get-Date
    $run = Invoke-Logged -FilePath "cargo" -Arguments @("run", "--bin", $Bin)
    if ($run.Exit -ne 0) {
        return , @($false, "$Bin exited $($run.Exit) (stdout retained in the gate log)")
    }
    if (-not (Test-Path $reportPath)) {
        return , @($false, "$Bin exited 0 but wrote no report at $reportPath - a probe that leaves no receipt did not run usefully")
    }
    if ((Get-Item $reportPath).LastWriteTime -lt $started) {
        return , @($false, "$($Bin)_report.json is STALE (written $((Get-Item $reportPath).LastWriteTime), run started $started) - the gate refuses to certify an old artifact as this run's evidence")
    }
    $parsed = $null
    try { $parsed = Get-Content $reportPath -Raw | ConvertFrom-Json }
    catch { return , @($false, "$($Bin)_report.json did not parse: $_") }
    if ($null -eq $parsed) { return , @($false, "$($Bin)_report.json parsed to nothing") }
    return , @($true, $parsed)
}

function Test-ProbeReportContent {
    <#
        The contract each probe's report must satisfy. Split out from Invoke-Probe
        so -SelfTest can plant violations in synthetic reports and watch each rule
        fire, without running the binaries: a contract nobody can feed a bad case to
        is a claim, not a check.
    #>
    param(
        [Parameter(Mandatory = $true)]$Report,
        [Parameter(Mandatory = $true)][string]$Capability
    )
    $bad = @()
    if ([int]$Report.schema_version -ne 1) { $bad += "schema_version is $($Report.schema_version), expected 1" }
    if ($Report.capability -ne $Capability) { $bad += "capability is '$($Report.capability)', expected '$Capability'" }
    if (-not [bool]$Report.success) { $bad += "success is false - the probe itself reported an unmet requirement" }
    switch ($Capability) {
        'adapter_luid_correlation' {
            $corrs = @($Report.correlations)
            if ($corrs.Count -eq 0) { $bad += "no correlations recorded - an empty list satisfies every per-item rule below" }
            $mismatched = @($corrs | Where-Object { $_.result -ne 'Matched' })
            if ($mismatched.Count -gt 0) {
                $bad += "$($mismatched.Count) Vulkan device(s) did not correlate to a DXGI adapter (D-11: no substitution) - $(($mismatched | ForEach-Object { $_.vulkan_device }) -join ', ')"
            }
            if ($Report.negative_rule_check -notlike 'ok*') {
                $bad += "the negative rule check is '$($Report.negative_rule_check)' - a mismatched LUID must match NO adapter"
            }
            if ([uint64]$Report.budget.budget -eq 0) { $bad += "budget.budget is 0 - the DXGI budget query did not return a real figure" }
            $discrete = @($Report.vulkan_devices | Where-Object { $_.device_type -eq 'DISCRETE_GPU' })
            if ($discrete.Count -eq 0) { $bad += "no DISCRETE_GPU in the Vulkan device list" }
            foreach ($d in $discrete) {
                $pair = @($Report.dxgi_adapters | Where-Object { $_.luid -eq $d.luid -and $_.vendor_id -eq $d.vendor_id -and $_.device_id -eq $d.device_id })
                if ($pair.Count -eq 0) { $bad += "discrete device '$($d.device_name)' has no DXGI adapter agreeing on LUID + vendor/device ids" }
                elseif (@($pair | Where-Object { [uint64]$_.dedicated_video_memory -gt 0 }).Count -eq 0) {
                    $bad += "the adapter matched to '$($d.device_name)' reports 0 dedicated video memory"
                }
            }
        }
        'media_decode_resample' {
            $probed = @($Report.probed)
            $decoded = @($Report.decoded)
            if ($probed.Count -eq 0 -or $decoded.Count -eq 0) { $bad += "probed=$($probed.Count) decoded=$($decoded.Count) - nothing was actually decoded" }
            if (@($decoded | Where-Object { $_.file -notin $probed.file }).Count -gt 0) {
                $bad += "a file was decoded that ffprobe never reported - the two halves of the check are not the same inputs"
            }
            # `exact` in the report means "within THIS file's declared tolerance",
            # and the tolerance is legitimately non-zero for lossy containers
            # (vorbis carries codec delay/padding: 88640 decoded vs 88200 expected
            # with declared_tolerance 4096). My first version of this rule demanded
            # decoded == expected for every entry and FAILED THE GATE ON CORRECT
            # EVIDENCE - a false red is the same family of defect as a false green,
            # so the rule is now what the report actually models:
            #   exact must be true, AND a declared tolerance of 0 must be honoured
            #   with an exact sample count (the spec 20.6 PCM case).
            foreach ($d in $decoded) {
                if (-not [bool]$d.exact) { $bad += "$($d.file): exact=false"; continue }
                if (([int64]$d.declared_tolerance) -eq 0 -and
                    ([int64]$d.decoded_samples -ne [int64]$d.expected_samples)) {
                    $bad += "$($d.file): declared_tolerance=0 but decoded $($d.decoded_samples) != expected $($d.expected_samples) - spec 20.6 forbids tolerance on PCM"
                }
                if (([int64]$d.declared_tolerance) -lt 0) { $bad += "$($d.file): negative declared_tolerance" }
            }
            if ([int64]$Report.resampler.output_samples -le 0) { $bad += "resampler produced $($Report.resampler.output_samples) samples" }
            if (-not [bool]$Report.resampler.exact) { $bad += "resampler exact=false against expected_output" }
            if (([int64]$Report.resampler.declared_tolerance) -eq 0 -and
                ([int64]$Report.resampler.output_samples -ne [int64]$Report.resampler.expected_output)) {
                $bad += "resampler declares zero tolerance but output $($Report.resampler.output_samples) != expected $($Report.resampler.expected_output)"
            }
            if (-not (@($Report.diagnostics) -contains 'all media checks verified')) { $bad += "diagnostics does not carry 'all media checks verified'" }
        }
        'export_rawvideo_wav_mux_verify' {
            if (@($Report.streams_found).Count -ne 2) { $bad += "expected 2 muxed streams (video+audio), found $(@($Report.streams_found).Count): $($Report.streams_found -join ',')" }
            if (-not [bool]$Report.video_bytes_equal) { $bad += "video_bytes_equal is false - the muxed video did not round-trip byte for byte" }
            if ([int64]$Report.video_frames_declared -le 0) { $bad += "video_frames_declared is $($Report.video_frames_declared)" }
            if ([int64]$Report.audio_samples_decoded -le 0) { $bad += "audio_samples_decoded is $($Report.audio_samples_decoded)" }
        }
        'atomic_replacement' {
            if ($Report.old_bytes -eq $Report.new_bytes) { $bad += "old_bytes == new_bytes - the replacement replaced nothing, so every hash equality below is vacuous" }
            if ($Report.fault_before_dest_hash -ne $Report.old_bytes) { $bad += "a fault injected before the rename left the destination at $($Report.fault_before_dest_hash) - atomicity broken" }
            if ($Report.after_commit_dest_hash -ne $Report.new_bytes) { $bad += "after commit the destination is not the new content" }
            if ($Report.backup_hash -ne $Report.old_bytes) { $bad += "the backup does not hold the previous content" }
            $diag = @($Report.diagnostics) -join ' | '
            if ($diag -notlike '*fault-before rejected as expected*') { $bad += "diagnostics does not record the rejected fault injection: '$diag'" }
        }
        default { $bad += "no contract is defined for capability '$Capability' - add one instead of waving it through" }
    }
    foreach ($b in $bad) { $null = Write-Fail "${Capability}: $b" }
    return ($bad.Count -eq 0)
}

function Test-ProbeReports {
    <#
        Runs the four WP00 capability probes as gate steps and asserts their
        reports. Until now the gate only invoked wp00_gpu; the other four wrote
        (well, printed) evidence nothing read, which is why
        tools/bin_target_allowlist.txt could carry them as "manual" for two
        tiers without anyone noticing the evidence was being thrown away.
    #>
    param(
        [string]$Root = $RepoRoot,
        [hashtable]$Contracts = $null
    )
    if (-not $Contracts) {
        $Contracts = @{
            'wp00_adapter' = 'adapter_luid_correlation'
            'wp00_media'   = 'media_decode_resample'
            'wp00_export'  = 'export_rawvideo_wav_mux_verify'
            'wp00_replace' = 'atomic_replacement'
        }
    }
    if ($Contracts.Count -eq 0) { return Write-Fail "Test-ProbeReports was given no probes - a loop over an empty list passes by construction" }
    $ok = $true
    foreach ($bin in ($Contracts.Keys | Sort-Object)) {
        $res = Invoke-Probe -Root $Root -Bin $bin
        if (-not $res[0]) {
            $null = Write-Fail "probe $bin : $($res[1])"
            $ok = $false
            continue
        }
        if (-not (Test-ProbeReportContent -Report $res[1] -Capability $Contracts[$bin])) { $ok = $false; continue }
        Write-Pass "$bin verified ($($Contracts[$bin])): report written by this run and its contract holds"
    }
    return $ok
}

function Get-GpuSuiteEvidence {
    <#
        Parses a `cargo test` log for the GPU test binaries and returns the
        per-binary pass counts. A suite that "passed" while every GPU test
        returned early was the ADR-0023 defect; the counts are what make it
        visible in the gate record instead of in a commit message.
    #>
    param([string]$LogPath)
    if (-not (Test-Path $LogPath)) { return @() }
    $gpu = @("golden", "smoke", "motion_edge_renorm", "extract_pipeline_truth", "post_wiring", "gpu_adapter_gate")
    $results = @()
    $current = $null
    foreach ($line in (Get-Content $LogPath)) {
        if ($line -match 'Running .*[\\/]([^\\/]+?)(?:-[0-9a-f]+)?\.exe') { $current = $Matches[1] }
        if ($line -match 'test result: ok\. (\d+) passed; (\d+) failed' -and $current) {
            $base = ($current -split '-')[0]
            foreach ($g in $gpu) {
                if ($base -eq $g) { $results += [pscustomobject]@{ Suite = $g; Passed = [int]$Matches[1]; Failed = [int]$Matches[2] } }
            }
        }
    }
    return $results
}

function Invoke-TestSuite {
    param(
        [string]$Label,
        [string[]]$CargoArgs,
        [string]$LogPath
    )
    Write-Status "  $Label ..."
    $run = Invoke-Logged -FilePath "cargo" -Arguments $CargoArgs -LogPath $LogPath
    if ($run.Exit -ne 0) {
        @($run.Lines | Where-Object { $_ -match "test result: FAILED|^failures:|panicked" } |
            Select-Object -First 20) | ForEach-Object { Write-Host "    $_" -ForegroundColor Red }
        return Write-Fail "$Label failed (log: $LogPath)"
    }
    $total = 0
    foreach ($line in (Get-Content $LogPath)) {
        if ($line -match 'test result: ok\. (\d+) passed') { $total += [int]$Matches[1] }
        if ($line -match 'test result: FAILED') { return Write-Fail "$Label reported a FAILED suite" }
    }
    Write-Pass "$Label green: $total tests passed"
    if ($Label -like "*debug*") {
        $evidence = Get-GpuSuiteEvidence -LogPath $LogPath
        if ($evidence.Count -eq 0) { return Write-Fail "no GPU suite results found in $LogPath - the goldens did not run" }
        foreach ($e in $evidence) {
            if ($e.Passed -lt 1) { return Write-Fail "GPU suite $($e.Suite) reported 0 passed" }
            Write-Host "    GPU evidence: $($e.Suite) $($e.Passed) passed / $($e.Failed) failed" -ForegroundColor DarkGray
        }
        Write-Pass "GPU suites executed real work: $($evidence.Count) suites, $(($evidence | Measure-Object -Sum Passed).Sum) checks"
    }
    return $true
}

# ——————————————————————————————— negative controls

function Invoke-SelfTest {
    <#
        Each block plants the exact violation the corresponding check claims to
        catch and requires the check to FAIL. A control that does not fire is
        itself a failure - this is the rule the rest of the tier applies to
        Rust tests, applied here to the gate script.
    #>
    Write-Status "SELF-TEST: planted violations must each be caught"
    $root = Join-Path $RepoRoot "crates"
    $missed = @()

    function New-TempRepo {
        $t = Join-Path ([IO.Path]::GetTempPath()) ("vr_selftest_" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
        New-Item -ItemType Directory -Path $t | Out-Null
        New-Item -ItemType Directory -Path (Join-Path $t "crates") | Out-Null
        Set-Content -Path (Join-Path $t "Cargo.toml") -Value "[workspace]"
        return $t
    }

    # 1. orphan crate directory
    $t = New-TempRepo
    Set-Content -Path (Join-Path $t "Cargo.toml") -Value "[workspace]`nmembers = [`"crates/real`"]`n"
    New-Item -ItemType Directory -Path (Join-Path $t "crates\real") | Out-Null
    Set-Content -Path (Join-Path $t "crates\real\Cargo.toml") -Value "[package]`nname = `"real`""
    New-Item -ItemType Directory -Path (Join-Path $t "crates\ghost") | Out-Null
    $script:Failures = 0
    $null = Test-WorkspaceMembership -Root $t
    if ($script:Failures -eq 0) { $missed += "orphan crate directory not caught" }
    Remove-Item -Recurse -Force $t

    # 2. memberless crate (has Cargo.toml, not listed)
    $t = New-TempRepo
    Set-Content -Path (Join-Path $t "Cargo.toml") -Value "[workspace]`nmembers = [`"crates/real`"]`n"
    New-Item -ItemType Directory -Path (Join-Path $t "crates\real") | Out-Null
    Set-Content -Path (Join-Path $t "crates\real\Cargo.toml") -Value "[package]`nname = `"real`""
    New-Item -ItemType Directory -Path (Join-Path $t "crates\unlisted") | Out-Null
    Set-Content -Path (Join-Path $t "crates\unlisted\Cargo.toml") -Value "[package]`nname = `"unlisted`""
    $script:Failures = 0
    $null = Test-WorkspaceMembership -Root $t
    if ($script:Failures -eq 0) { $missed += "memberless crate not caught" }
    Remove-Item -Recurse -Force $t

    # 3. THE ZERO-VALUE REGRESSION: a manifest whose required field is 0 must
    #    PASS, and the same manifest missing a field must FAIL. This is the
    #    PowerShell `-not $x` trap the old step 11 fell into.
    $good = '{"scene_id":"s","title":"t","fps_num":24,"fps_den":1,"width":64,"height":48,"duration_frames":0,"node_count":0,"track_count":0,"event_count":0,"resource_counts":{},"image_tolerance":0,"pcm_tolerance":0}'
    $r = Test-ManifestFieldPresence -ManifestJson $good
    if (-not $r[0]) { $missed += "legitimate zero-valued manifest rejected (the -not `$m.`$req bug): $($r[1])" }
    $bad = $good -replace '"node_count":0,', ''
    $r = Test-ManifestFieldPresence -ManifestJson $bad
    if ($r[0]) { $missed += "manifest missing node_count accepted" }
    $r = Test-ManifestFieldPresence -ManifestJson '{"scene_id":'
    if ($r[0]) { $missed += "malformed JSON manifest accepted instead of reported as a failure" }
    $tol = $good -replace '"pcm_tolerance":0', '"pcm_tolerance":0.001'
    $r = Test-ManifestFieldPresence -ManifestJson $tol
    if ($r[0]) { $missed += "non-zero pcm_tolerance accepted (spec 20.6 requires exact)" }

    # 11b. Test-DeterminismReports, with every plant verified to have applied
    #      before its verdict is believed (a substitution that silently matched
    #      nothing has twice turned a red into a false green in this tier).
    $det = '{"frames":96,"ticks":96,"frame_input_hash":"a","pcm_hash":"b","simulation_hash":"c","event_hash":"d","peak_rss_bytes":1,"engine":{"document_hash":"e","ticks":96,"ticks_per_frame":1,"cadence_ticks":120,"schedule_occurrences":4,"audio_sample_frames":192000,"measured_nodes":4,"measured_tracks":4,"measured_events":2,"readback_slots":4,"readback_exercised":false}}'
    $detObj = ConvertFrom-Json $det
    $same = Test-DeterminismReports -R1 $detObj -R2 $detObj
    if (-not $same[0]) { $missed += "two identical determinism reports were rejected: $($same[1])" }
    # (i) a document-only change must be caught even though every hash matches
    $detDoc = $det -replace '"document_hash":"e"', '"document_hash":"CHANGED"'
    if ($detDoc -eq $det) { $missed += "determinism control (i): the document_hash plant did not apply" }
    $r = Test-DeterminismReports -R1 $detObj -R2 (ConvertFrom-Json $detDoc)
    if ($r[0]) { $missed += "a determinism pair differing ONLY in engine.document_hash was accepted - the echo comparison is decorative" }
    # (ii) a scene triple that moved while the hashes happened to agree
    $detNodes = $det -replace '"measured_nodes":4', '"measured_nodes":5'
    if ($detNodes -eq $det) { $missed += "determinism control (ii): the measured_nodes plant did not apply" }
    $r = Test-DeterminismReports -R1 $detObj -R2 (ConvertFrom-Json $detNodes)
    if ($r[0]) { $missed += "a determinism pair differing ONLY in the measured scene triple was accepted" }
    # (iii) the pre-#12 report shape: hashes, no echo
    $detLegacy = '{"frames":96,"ticks":96,"frame_input_hash":"a","pcm_hash":"b","simulation_hash":"c","event_hash":"d"}'
    $r = Test-DeterminismReports -R1 (ConvertFrom-Json $detLegacy) -R2 (ConvertFrom-Json $detLegacy)
    if ($r[0]) { $missed += "a determinism report with NO engine echo passed - nothing would force the runner to say what it consumed" }
    # (iv) a zero-valued echo field must read as PRESENT, not missing
    $detZero = $det -replace '"cadence_ticks":120', '"cadence_ticks":0'
    if ($detZero -eq $det) { $missed += "determinism control (iv): the cadence_ticks zero plant did not apply" }
    $r = Test-DeterminismReports -R1 (ConvertFrom-Json $detZero) -R2 (ConvertFrom-Json $detZero)
    if (-not $r[0]) { $missed += "a legitimate zero-valued engine field was rejected as missing: $($r[1])" }
    # (v) readback claimed as exercised - §9 says it is not
    $detRb = $det -replace '"readback_exercised":false', '"readback_exercised":true'
    if ($detRb -eq $det) { $missed += "determinism control (v): the readback_exercised plant did not apply" }
    $r = Test-DeterminismReports -R1 (ConvertFrom-Json $detRb) -R2 (ConvertFrom-Json $detRb)
    if ($r[0]) { $missed += "readback_exercised=true was accepted - this runner echoes the slot count and " +
        "does not consume it; the §20.7 slot-equivalence property lives on the export " +
        "path (ADR-0023 9, scoped by ADR-0026)" }

    # 4. test-faults smuggled into a default feature list
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\evil") | Out-Null
    Set-Content -Path (Join-Path $t "crates\evil\Cargo.toml") -Value "[package]`nname = `"evil`"`n[features]`ndefault = [`"test-faults`"]`ntest-faults = []`n"
    $script:Failures = 0
    $null = Test-TestFaultsReleaseSafe -Root $t
    if ($script:Failures -eq 0) { $missed += "test-faults in default features not caught" }
    Remove-Item -Recurse -Force $t
    # and the inverse: the DECLARATION alone must NOT look like a failure
    # (that match-anything pattern was the old step 5's entire logic)
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\honest") | Out-Null
    Set-Content -Path (Join-Path $t "crates\honest\Cargo.toml") -Value "[package]`nname = `"honest`"`n[features]`ndefault = []`ntest-faults = []`n"
    $script:Failures = 0
    $null = Test-TestFaultsReleaseSafe -Root $t
    if ($script:Failures -ne 0) { $missed += "a correctly-declared (off by default) test-faults feature was rejected" }
    Remove-Item -Recurse -Force $t

    # 5. clippy ceiling both directions
    $tmpCeiling = Join-Path ([IO.Path]::GetTempPath()) "vr_ceiling.txt"
    Set-Content -Path $tmpCeiling -Value "# synthetic`n40"
    $script:Failures = 0
    $null = Test-ClippyCeiling -Measured 41 -CeilingFile $tmpCeiling
    if ($script:Failures -eq 0) { $missed += "warning count above ceiling accepted" }
    $script:Failures = 0
    $null = Test-ClippyCeiling -Measured 39 -CeilingFile $tmpCeiling
    if ($script:Failures -ne 0) { $missed += "warning count below ceiling rejected" }
    Remove-Item -Force $tmpCeiling

    # 6. packaging: absent docs fail, absent binaries fail unless waived
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "packaging\windows") | Out-Null
    $script:Failures = 0
    $null = Test-PackagingLayout -Root $t -BinariesOptional
    if ($script:Failures -eq 0) { $missed += "missing README/LICENSE in packaging accepted" }
    $script:Failures = 0
    $null = Test-PackagingLayout -Root $t
    if ($script:Failures -eq 0) { $missed += "absent packaging binaries silently passed" }
    $package = Join-Path $t 'packaging\windows'
    $hashes = @{}
    foreach ($name in @('anim_headless.exe', 'anim_app.exe', 'ffmpeg.exe', 'ffprobe.exe', 'README.txt', 'LICENSE.txt', 'FFMPEG-LICENSE.txt')) {
        $path = Join-Path $package $name
        Set-Content -LiteralPath $path -Value "fixture $name"
        $hashes[$name] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    }
    @{ files = $hashes } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $package 'manifest.json')
    $script:Failures = 0
    $null = Test-PackagingLayout -Root $t
    if ($script:Failures -ne 0) { $missed += "valid package manifest rejected" }
    Set-Content -LiteralPath (Join-Path $package 'anim_headless.exe') -Value 'tampered'
    $script:Failures = 0
    $null = Test-PackagingLayout -Root $t
    if ($script:Failures -eq 0) { $missed += "tampered package binary accepted" }
    Remove-Item -Recurse -Force $t

    # 6b. package provenance, controls C1-C8 (spec: Test-PackageProvenance-plan
    #     section 3). A fresh fixture per case; the scoped Git stub counts
    #     attempted reads even if a future implementation discards their
    #     result. Each strict negative mutates exactly one input from C1 and
    #     requires exactly one failure; C3 requires the specific waiver; C8
    #     checks for silent success on all streams.
    foreach ($case in @('C1','C2','C3','C4','C5','C6','C7','C8')) {
        $t = New-TempRepo
        $savedFailures = $script:Failures
        $savedSkipped = $script:Skipped
        try {
            $script:Failures = 0
            $script:Skipped = @()
            $commit = '1' * 40
            $pkg = Join-Path $t 'package'
            $rel = Join-Path $t 'release'
            $null = [IO.Directory]::CreateDirectory($pkg)
            $null = [IO.Directory]::CreateDirectory($rel)
            foreach ($file in @('anim_headless.exe','anim_app.exe')) {
                $bytes = [Text.Encoding]::ASCII.GetBytes($file)
                [IO.File]::WriteAllBytes((Join-Path $rel $file), $bytes)
                if ($case -eq 'C7' -and $file -eq 'anim_headless.exe') {
                    $bytes[0] = $bytes[0] -bxor 1
                }
                [IO.File]::WriteAllBytes((Join-Path $pkg $file), $bytes)
            }
            $manifest = @{ engine_commit = $commit; source_dirty = $false }
            switch ($case) {
                'C2' { $manifest.engine_commit = '2' * 40 }
                'C3' { $manifest.engine_commit = '2' * 40 }
                'C4' { $manifest.source_dirty = $true }
                'C5' { $null = $manifest.Remove('source_dirty') }
                'C6' { $null = $manifest.Remove('engine_commit') }
            }
            if ($case -ne 'C8') {
                $manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $pkg 'manifest.json') -Encoding utf8
            }
            $call = @{
                Root = $t
                PackagePath = $pkg
                ReleaseDir = $rel
                CertifyCommit = $commit
                WarnOnly = ($case -eq 'C3')
            }
            $probe = @{ Reads = 0 }
            $output = @(& {
                function Get-PackageCertifyCommit { param($Root) $probe.Reads++; return '<unexpected read>' }
                Test-PackageProvenance @call
            } *>&1)
            $returns = @($output | Where-Object { $_ -is [bool] })
            $expectPass = $case -in @('C1','C3','C8')
            $expectFailures = [int](-not $expectPass)
            $expectWaivers = [int]($case -eq 'C3')
            if ($returns.Count -ne 1 -or $returns[0] -ne $expectPass -or
                $probe.Reads -ne 0 -or $script:Failures -ne $expectFailures -or
                $script:Skipped.Count -ne $expectWaivers) {
                $missed += "package provenance $case returned unexpected result, counts, or Git reads: $output"
            }
            if ($case -eq 'C3' -and ($script:Skipped -join ' ') -notlike '*engine_commit=*') {
                $missed += 'package provenance C3 did not name the waived commit mismatch'
            }
            if ($case -eq 'C8' -and $output.Count -ne 1) {
                $missed += 'package provenance C8 produced output besides the success boolean'
            }
        } finally {
            $script:Failures = $savedFailures
            $script:Skipped = $savedSkipped
            # Only remove the immediate vr_selftest_* child returned by New-TempRepo.
            $fixture = [IO.Path]::GetFullPath($t)
            $parent = [IO.Path]::GetDirectoryName($fixture)
            if ($parent -ne [IO.Path]::GetTempPath().TrimEnd('\') -or
                [IO.Path]::GetFileName($fixture) -notmatch '^vr_selftest_[a-f0-9]{8}$') {
                throw "unexpected fixture path $fixture"
            }
            Remove-Item -LiteralPath $fixture -Recurse -Force
        }
    }

    # 6c. the prose list that used to live at the bottom of the spec's section 3,
    #     now named controls (required nit N2): parse failure, empty
    #     engine_commit, a missing executable on each side, and a live HEAD
    #     lookup in a directory outside Git. Each strict case must return one
    #     false and record exactly one failure; the SAME case rerun with
    #     -WarnOnly must return true and append exactly its own reason. C13 also
    #     pins the plan's rule that an unavailable launch fingerprint fails on a
    #     valid package even if a later live lookup would succeed.
    foreach ($case in @('C9','C10','C11','C12','C13')) {
        $t = New-TempRepo
        $savedFailures = $script:Failures
        $savedSkipped = $script:Skipped
        try {
            $commit = '1' * 40
            $pkg = Join-Path $t 'package'
            $rel = Join-Path $t 'release'
            $null = [IO.Directory]::CreateDirectory($pkg)
            $null = [IO.Directory]::CreateDirectory($rel)
            foreach ($file in @('anim_headless.exe','anim_app.exe')) {
                $bytes = [Text.Encoding]::ASCII.GetBytes($file)
                [IO.File]::WriteAllBytes((Join-Path $rel $file), $bytes)
                [IO.File]::WriteAllBytes((Join-Path $pkg $file), $bytes)
            }
            @{ engine_commit = $commit; source_dirty = $false } |
                ConvertTo-Json | Set-Content -LiteralPath (Join-Path $pkg 'manifest.json') -Encoding utf8
            switch ($case) {
                'C9'  { Set-Content -LiteralPath (Join-Path $pkg 'manifest.json') -Value 'not json at all' -Encoding utf8 }
                'C10' { @{ engine_commit = ''; source_dirty = $false } |
                            ConvertTo-Json | Set-Content -LiteralPath (Join-Path $pkg 'manifest.json') -Encoding utf8 }
                'C11' { Remove-Item -LiteralPath (Join-Path $pkg 'anim_headless.exe') -Force }
                'C12' { Remove-Item -LiteralPath (Join-Path $rel 'anim_headless.exe') -Force }
            }
            $commitArg = if ($case -eq 'C13') { Get-PackageCertifyCommit -Root $t } else { $commit }
            if ($case -eq 'C13' -and $commitArg -ne '<HEAD unavailable>') {
                $missed += "package provenance C13: a live HEAD lookup outside a Git directory returned '$commitArg' instead of the unavailable sentinel"
            }
            $script:Failures = 0
            $script:Skipped = @()
            $strict = Test-PackageProvenance -Root $t -PackagePath $pkg -ReleaseDir $rel -CertifyCommit $commitArg
            if ($strict -ne $false -or $script:Failures -ne 1 -or $script:Skipped.Count -ne 0) {
                $missed += "package provenance $case strict pass returned $strict with $($script:Failures) failure(s), expected exactly one"
            }
            $script:Failures = 0
            $script:Skipped = @()
            $waived = Test-PackageProvenance -Root $t -PackagePath $pkg -ReleaseDir $rel -CertifyCommit $commitArg -WarnOnly
            if ($waived -ne $true -or $script:Failures -ne 0 -or $script:Skipped.Count -ne 1) {
                $missed += "package provenance $case waiver pass returned $waived with $($script:Skipped.Count) skipped reason(s), expected true with exactly one"
            }
            if (($script:Skipped -join ' ') -notlike 'package provenance:*') {
                $missed += "package provenance $case waiver did not name its reason: '$($script:Skipped -join '; ')'"
            }
        } finally {
            $script:Failures = $savedFailures
            $script:Skipped = $savedSkipped
            $fixture = [IO.Path]::GetFullPath($t)
            $parent = [IO.Path]::GetDirectoryName($fixture)
            if ($parent -ne [IO.Path]::GetTempPath().TrimEnd('\') -or
                [IO.Path]::GetFileName($fixture) -notmatch '^vr_selftest_[a-f0-9]{8}$') {
                throw "unexpected fixture path $fixture"
            }
            Remove-Item -LiteralPath $fixture -Recurse -Force
        }
    }

    # 6d. C14: the in-run staging WIRING, not just the checker. Same defect
    #     class Test-BinTargetCoverage guards for the probes: a claim about
    #     what the gate RUNS must not live only in a comment, because deleting
    #     the step would leave every unit control above still green while the
    #     full gate silently stopped staging (which is how -SkipLongExport
    #     stayed inert once). MEASURED LIMIT, found by planting this very
    #     control: a bare substring search is fooled by the call's own text
    #     surviving in a comment - commenting the stage call out kept C14
    #     green. So every pattern below must match the ACTIVE CALL FORM at the
    #     start of a line. These are tripwires against accidental deletion, not
    #     defences against deliberate forgery; the behavioural guarantee stays
    #     the full-gate in-run staging line plus the strict provenance check.
    #     (The older Test-BinTargetCoverage guards share the comment loophole;
    #     named as a residual rather than silently left alone.)
    $vrText = Get-Content -LiteralPath $PSCommandPath -Raw
    if ($vrText -notmatch "(?m)^\s*\`$runPackageDir\s*=\s*Stage-PackageInRun -Root") {
        $missed += "the gate no longer has an active Stage-PackageInRun assignment - in-run staging was deleted or commented out while its unit controls C1-C13 stayed green"
    }
    if ($vrText -notmatch "(?m)^\s*\`$null = Test-PackageProvenance -Root") {
        $missed += "the gate no longer has an active Test-PackageProvenance call - provenance wiring was removed"
    }
    if ($vrText -notmatch "'packaging\\windows\\layout\.ps1'") {
        $missed += "Stage-PackageInRun no longer names packaging\\windows\\layout.ps1 - the stager was repointed and C1-C13 cannot see it"
    }

    # 7. bin target / feature coverage: an unlisted new target must fail
    $script:Failures = 0
    $null = Test-BinTargetCoverage -BinTargets @("wp00_gpu", "brand_new_bin")
    if ($script:Failures -eq 0) { $missed += "bin target with no gate step and no allowlist accepted" }
    $script:Failures = 0
    $realBins = @(
        "anim_app", "anim_headless", "budget_report", "export", "g3_probe", "g4_probe",
        "wp00_adapter", "wp00_export", "wp00_gpu", "wp00_media", "wp00_replace"
    )
    $null = Test-BinTargetCoverage -BinTargets $realBins
    if ($script:Failures -ne 0) { $missed += "the real 11-bin set was rejected by Test-BinTargetCoverage (allowlist out of date)" }
    # and a target that has GONE must be pruned from the allowlist, not left
    # as a permanent claim of coverage that no longer applies
    $script:Failures = 0
    $null = Test-BinTargetCoverage -BinTargets @("wp00_gpu")
    if ($script:Failures -eq 0) { $missed += "allowlist entries for deleted bin targets accepted" }

    # 7b. an unlinked lib crate must FAIL when nothing allowlists it, and must
    #     pass once it is allowlisted (so the check is not simply always-red).
    $t = New-TempRepo
    Set-Content -Path (Join-Path $t "Cargo.toml") -Value "[workspace]`nmembers = [`"crates/app`",`"crates/lonely`"]`n"
    New-Item -ItemType Directory -Path (Join-Path $t "crates\app\src") -Force | Out-Null
    Set-Content -Path (Join-Path $t "crates\app\Cargo.toml") -Value "[package]`nname = `"app`""
    Set-Content -Path (Join-Path $t "crates\app\src\main.rs") -Value "fn main() {}"
    New-Item -ItemType Directory -Path (Join-Path $t "crates\lonely\src") -Force | Out-Null
    Set-Content -Path (Join-Path $t "crates\lonely\Cargo.toml") -Value "[package]`nname = `"lonely`""
    Set-Content -Path (Join-Path $t "crates\lonely\src\lib.rs") -Value "pub fn f() {}"
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    Set-Content -Path (Join-Path $t "tools\unlinked_crates_allowed.txt") -Value "# intentionally empty"
    $script:Failures = 0
    $null = Test-CrateLinkage -Root $t
    if ($script:Failures -eq 0) { $missed += "unlinked lib crate accepted without an allowlist entry" }
    Set-Content -Path (Join-Path $t "tools\unlinked_crates_allowed.txt") -Value "lonely | demo reason | demo revisit"
    $script:Failures = 0
    $null = Test-CrateLinkage -Root $t
    if ($script:Failures -ne 0) { $missed += "an allowlisted unlinked crate was still rejected" }
    Remove-Item -Recurse -Force $t

    # 7c. a declared non-default feature with no coverage command must fail.
    #     This is the regression guard for the empty-capture feature regex: if
    #     the parser finds no features, 'mystery' is never declared and this
    #     control reports the defect instead of certifying a vacuous pass.
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\feat\src") -Force | Out-Null
    Set-Content -Path (Join-Path $t "crates\feat\Cargo.toml") -Value "[package]`nname = `"feat`"`n[features]`ndefault = []`nmystery = []`n"
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    Set-Content -Path (Join-Path $t "tools\feature_allowlist.txt") -Value "other | cargo test -p feat --features other"
    $script:Failures = 0
    $null = Test-FeatureCoverage -Root $t
    if ($script:Failures -eq 0) { $missed += "a feature with no declared build coverage was accepted" }
    Set-Content -Path (Join-Path $t "tools\feature_allowlist.txt") -Value "mystery | cargo test -p feat --features mystery"
    $script:Failures = 0
    $null = Test-FeatureCoverage -Root $t
    if ($script:Failures -ne 0) { $missed += "a covered feature was still reported uncovered" }
    Remove-Item -Recurse -Force $t

    # 7d. the metadata PARSE, not just the coverage logic. The first
    #     end-to-end run of this gate failed here: the code read a top-level
    #     `.targets` key that `cargo metadata` does not produce (targets live
    #     under packages[]), so the bin list came back EMPTY and
    #     Test-BinTargetCoverage reported all seven allowlisted targets as
    #     deleted. The hand-fed control in 7 could not see that, because it
    #     supplied the list itself - a checker can be correctly implemented and
    #     still be fed nothing.
    $synthetic = '{"packages":[{"targets":[{"name":"g3_probe","kind":["bin"]},' +
        '{"name":"anim_render","kind":["lib"]}]},{"targets":[{"name":"wp00_gpu","kind":["bin"]}]}]}'
    $parsedBins = Get-BinTargetsFromMetadata -MetadataJson $synthetic
    if ($parsedBins.Count -ne 2 -or $parsedBins -notcontains "g3_probe" -or $parsedBins -notcontains "wp00_gpu") {
        $missed += "metadata bin parse returned '$($parsedBins -join ',')' instead of the two bins a real cargo-metadata document carries"
    }

    # 9. dead-surface registers: each must fire on a planted violation, pass
    #    when the violation is recorded, and fire AGAIN when the record goes
    #    stale. A ratchet that only grows is not a ratchet.
    #    The temp registers now carry the header BLOCK too, because
    #    Test-DeadSurface reads those four numbers; without it this control
    #    would be failing on "the register advertises nothing" and would certify
    #    nothing about the orphan-name ratchet it means to test.
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\lib1\src") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    $libPath = Join-Path $t "crates\lib1\src\lib.rs"
    $deadReg = Join-Path $t "tools\orphan_exports.txt"
    Set-Content -Path $libPath -Value "pub fn zzz_planted_unused() {}`npub fn zzz_second_unused() {}`n"
    Set-Content -Path $deadReg -Value "# baseline`n#   declared pub items      2`n#   consumed cross-crate    0`n#   internal-only           0`n#   orphans (this file)      2`nlib1::zzz_planted_unused"
    $script:Failures = 0
    $null = Test-DeadSurface -Root $t
    if ($script:Failures -eq 0) { $missed += "a new orphaned pub item passed the dead-surface register" }
    # recorded -> must pass
    Set-Content -Path $deadReg -Value "#   declared pub items      2`n#   consumed cross-crate    0`n#   internal-only           0`n#   orphans (this file)      2`nlib1::zzz_planted_unused`nlib1::zzz_second_unused"
    $script:Failures = 0
    $null = Test-DeadSurface -Root $t
    if ($script:Failures -ne 0) { $missed += "a fully-recorded orphan set with an honest header was still rejected" }
    # A STALE HEADER NUMBER must fail loudly. This is the defect the register
    # itself carried up to this commit: three of its four figures were prose
    # nobody compared, so they could rot while the gate stayed green.
    Set-Content -Path $deadReg -Value "#   declared pub items      99`n#   consumed cross-crate    0`n#   internal-only           0`n#   orphans (this file)      2`nlib1::zzz_planted_unused`nlib1::zzz_second_unused"
    $script:Failures = 0
    $null = Test-DeadSurface -Root $t
    if ($script:Failures -eq 0) { $missed += "a register advertising declared=99 against a measured 2 was accepted - the header numbers are prose, not a checked figure" }
    # consumed -> the record must go stale loudly
    Set-Content -Path $libPath -Value "pub fn zzz_planted_unused() {}`npub fn zzz_second_unused() {}`nfn caller() { let _ = zzz_second_unused(); }`n"
    Set-Content -Path $deadReg -Value "#   declared pub items      2`n#   consumed cross-crate    0`n#   internal-only           1`n#   orphans (this file)      1`nlib1::zzz_planted_unused`nlib1::zzz_second_unused"
    $script:Failures = 0
    $null = Test-DeadSurface -Root $t
    if ($script:Failures -eq 0) { $missed += "a resolved orphan stayed accepted in the register (no prune pressure)" }
    Remove-Item -Recurse -Force $t

    # 9b. allow-suppression ratchet, both directions
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\lib2\src") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    $l2 = Join-Path $t "crates\lib2\src\lib.rs"
    Set-Content -Path (Join-Path $t "tools\allow_suppressions.txt") -Value "crates/lib2/src/lib.rs | 1"
    Set-Content -Path $l2 -Value "#[allow(dead_code)]`nfn a() {}`n"
    $script:Failures = 0
    $null = Test-AllowSuppressions -Root $t
    if ($script:Failures -ne 0) { $missed += "an at-baseline suppression file was rejected" }
    Set-Content -Path $l2 -Value "#[allow(dead_code)]`nfn a() {}`n#[allow(unused)]`nfn b() {}`n"
    $script:Failures = 0
    $null = Test-AllowSuppressions -Root $t
    if ($script:Failures -eq 0) { $missed += "an extra #[allow(dead_code)] passed the ratchet" }
    Set-Content -Path $l2 -Value "fn a() {}`n"
    $script:Failures = 0
    $null = Test-AllowSuppressions -Root $t
    if ($script:Failures -eq 0) { $missed += "a suppression REMOVED without lowering the baseline passed (register can rot upward)" }
    Remove-Item -Recurse -Force $t

    # 9c. schemas/ must stay absent, and no CODE may depend on it. Prose that
    #     DOCUMENTS the deletion is allowed and counted (control below asserts
    #     both halves, because a guard that only ever rejects cannot tell the
    #     reader whether it is still looking at all).
    $t = New-TempRepo
    $script:Failures = 0
    $null = Test-NoSchemaDirectory -Root $t
    if ($script:Failures -ne 0) { $missed += "a clean tree without schemas/ was rejected by Test-NoSchemaDirectory" }
    New-Item -ItemType Directory -Path (Join-Path $t "schemas\project") -Force | Out-Null
    Set-Content -Path (Join-Path $t "schemas\project\x.json") -Value "{}"
    $script:Failures = 0
    $null = Test-NoSchemaDirectory -Root $t
    if ($script:Failures -eq 0) { $missed += "schemas/ recreated on disk passed the guard" }
    Remove-Item -Recurse -Force $t
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\lib3\src") -Force | Out-Null
    # (i) CODE that opens the deleted path - the defect the guard exists for.
    Set-Content -Path (Join-Path $t "crates\lib3\src\lib.rs") -Value 'pub fn contract() -> String { let p = "../../../schemas/thing.json"; p.to_string() }'
    $script:Failures = 0
    $null = Test-NoSchemaDirectory -Root $t
    if ($script:Failures -eq 0) { $missed += "a source file with CODE naming schemas/ passed while the directory is deleted (dangling contract reference)" }
    # (ii) the SAME path in a comment only - must pass, and must be counted as
    #      documentation rather than silently ignored, or ADR-0023 cannot be
    #      explained anywhere near the code it describes.
    Set-Content -Path (Join-Path $t "crates\lib3\src\lib.rs") -Value "//! schemas/ was deleted; the Rust types are the contract (ADR-0023)`npub fn ok() {}`n"
    $script:Failures = 0
    $null = Test-NoSchemaDirectory -Root $t
    if ($script:Failures -ne 0) { $missed += "a comment merely EXPLAINING the schemas/ deletion failed the guard - prose cannot be a code dependency" }
    Remove-Item -Recurse -Force $t

    # 9d. unreferenced data file must fail; allowlisting it must pass
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "config") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    Set-Content -Path (Join-Path $t "config\orphan_config.toml") -Value "[nothing]"
    Set-Content -Path (Join-Path $t "tools\unreferenced_data_allowed.txt") -Value "# none yet"
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $t
    if ($script:Failures -eq 0) { $missed += "a data file opened by no code path passed the guard" }
    Set-Content -Path (Join-Path $t "tools\unreferenced_data_allowed.txt") -Value "config/orphan_config.toml | deliberate waiver"
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $t
    if ($script:Failures -ne 0) { $missed += "a properly allowlisted data file was still rejected" }
    # THE REFERENCE MUST BE CODE. Removing the waiver and naming the file ONLY in
    # a comment has to fail: the raw-text corpus this check used to build counted
    # a `//! see config/x.toml` sentence as a code path opening the file, which is
    # the same fiction the guard exists to catch (schemas/project/project_v1.schema.json
    # sat behind nothing but comments while its pinned version was already wrong).
    # Naming it in a STRING LITERAL must pass, because that is the real
    # dependency - so the pair pins both directions of the strip.
    Set-Content -Path (Join-Path $t "tools\unreferenced_data_allowed.txt") -Value "# none yet"
    New-Item -ItemType Directory -Path (Join-Path $t "crates\data\src") -Force | Out-Null
    Set-Content -Path (Join-Path $t "crates\data\src\lib.rs") -Value "//! opened via config/orphan_config.toml when needed`npub fn nothing() {}`n"
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $t
    if ($script:Failures -eq 0) { $missed += "a data file named only in a COMMENT counted as referenced - prose satisfied the guard" }
    Set-Content -Path (Join-Path $t "crates\data\src\lib.rs") -Value 'pub const CONFIG: &str = "config/orphan_config.toml";'
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $t
    if ($script:Failures -ne 0) { $missed += "a data file named in a STRING LITERAL was reported unreferenced - the strip is eating the literals that ARE the dependency" }
    Remove-Item -Recurse -Force $t

    # 9e. weak-assertion ratchet: new one must fail, matched ceiling must pass,
    #     and a cleaned-up crate whose register was not lowered must also fail.
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\weak\src") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    $weakFile = Join-Path $t "crates\weak\src\lib.rs"
    Set-Content -Path $weakFile -Value "#[cfg(test)]`nmod t {`nuse super::*;`n#[test] fn a() { assert!(f().is_ok()); }`n}`n"
    Set-Content -Path (Join-Path $t "tools\weak_assertions.txt") -Value "# empty register"
    $script:Failures = 0
    $null = Test-WeakAssertions -Root $t
    if ($script:Failures -eq 0) { $missed += "an assert!(..is_ok()) in a crate with no register row passed the ratchet" }
    Set-Content -Path (Join-Path $t "tools\weak_assertions.txt") -Value "weak | 1"
    $script:Failures = 0
    $null = Test-WeakAssertions -Root $t
    if ($script:Failures -ne 0) { $missed += "a weak assertion exactly at its recorded ceiling was rejected" }
    # The counting rule must be the REGISTERED rule: `assert_eq!(x.is_ok(), true)`
    # is the same defect with different punctuation, and a rule that only matches
    # one spelling gets satisfied by rewriting the line. Asserted on the MEASURE
    # (not on the ratchet outcome): at ceiling 1 a zero-count file also trips the
    # stale branch, so "the check failed" cannot distinguish "rule did not match"
    # from "rule matched and the register is honest" - a control that conflates
    # the two certifies nothing about either.
    Set-Content -Path $weakFile -Value "#[test] fn b() { assert_eq!(f().is_ok(), true); }`n"
    $unmatched = Measure-WeakAssertions -Root $t
    if ($unmatched.ContainsKey('weak')) { $missed += "assert_eq!(..is_ok(), true) was counted as a weak assertion - the register documents a `contains assert! AND .is_ok()` rule, so this spelling is deliberately out of scope and must stay so (recorded, not fixed, in tools/weak_assertions.txt)" }
    # ... and the deliberate scope gap must be VISIBLE, not silent: the same
    #     line rewritten in the counted spelling must register.
    Set-Content -Path $weakFile -Value "#[test] fn b() { assert!(f().is_ok()); }`n"
    $matched = Measure-WeakAssertions -Root $t
    if (-not $matched.ContainsKey('weak')) { $missed += "the weak-assertion scan saw zero sites in a file that plainly contains one - the checker is blind, not clean" }
    # A cleaned-up crate must force the register down, or the ceiling is fiction.
    Set-Content -Path $weakFile -Value "#[test] fn c() { assert_eq!(f().unwrap(), 1); }`n"
    $script:Failures = 0
    $null = Test-WeakAssertions -Root $t
    if ($script:Failures -eq 0) { $missed += "a crate cleaned of weak assertions kept its stale ceiling silently" }
    Remove-Item -Recurse -Force $t

    # 9f. PROSE MUST NOT MOVE A COUNT. The first version of both ratchets
    #     scanned raw file bytes, and the debt note in
    #     crates/anim_audio/src/plan.rs - a sentence quoting
    #     `#[allow(dead_code)]` - registered as a suppression site that does
    #     not exist, while a commented-out `assert!(x.is_ok())` registered as a
    #     weak assertion. A number a comment can change is not a measurement.
    #     The controls below are paired deliberately: every one plants prose
    #     NEXT TO real code, so a "fix" that disables the scan entirely shows up
    #     as the real-code half of the pair going blind. Each claim is asserted
    #     against Measure-* directly, NOT against the ratchet outcome: a zero
    #     count also trips the "LOWER the number" branch, so "the check failed"
    #     cannot distinguish "prose was skipped" from "the register went stale".
    $t = New-TempRepo
    New-Item -ItemType Directory -Path (Join-Path $t "crates\prose\src") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $t "tools") -Force | Out-Null
    $pl = Join-Path $t "crates\prose\src\lib.rs"
    $ps = Join-Path $t "tools\allow_suppressions.txt"
    $pw = Join-Path $t "tools\weak_assertions.txt"
    $countSup = {
        param($text)
        Set-Content -Path $pl -Value $text
        $m = Measure-AllowSuppressions -Root $t
        if ($m.ContainsKey('crates/prose/src/lib.rs')) { $m['crates/prose/src/lib.rs'] } else { 0 }
    }
    $countWeak = {
        param($text)
        Set-Content -Path $pl -Value $text
        $m = Measure-WeakAssertions -Root $t
        if ($m.ContainsKey('prose')) { $m['prose'] } else { 0 }
    }
    # (i) line comment beside a real attribute: exactly 1, never 2 and never 0.
    if ((& $countSup "// this code used to carry #[allow(dead_code)]`n#[allow(dead_code)]`nfn a() {}`n") -ne 1) {
        $missed += "a // comment quoting #[allow(dead_code)] moved the site count away from 1 (the real attribute next to it is the control that says the scan is not simply disabled)"
    }
    if ((& $countSup "// #[allow(dead_code)]`nfn a() {}`n") -ne 0) {
        $missed += "a commented-out #[allow(dead_code)] counted as a suppression site - the register can be inflated by prose"
    }
    # (ii) nested block comment: Rust comments NEST, so the inner region is
    #      still comment and only text after the OUTER `*/` is code. A scanner
    #      without a depth counter gets BOTH halves wrong in opposite directions.
    if ((& $countSup "/* outer /* inner #[allow(dead_code)] still comment */ outer tail */`n#[allow(dead_code)]`nfn a() {}`n") -ne 1) {
        $missed += "an attribute inside a NESTED block comment counted as a suppression site"
    }
    if ((& $countSup "/* outer /* inner */ #[allow(dead_code)] still comment */`nfn a() {}`n") -ne 0) {
        $missed += "a nested-comment scanner desynchronised at the inner `*/` and counted prose as code"
    }
    # (iii) raw string fixture: r#"..."# is where this repo embeds WGSL and Rust
    #       samples; sample text is not a suppression either.
    if ((& $countSup ('let fixture = r#"#[allow(dead_code)] fn planted() {}"#;' + "`n" + '#[allow(dead_code)]' + "`n" + 'fn real() {}')) -ne 1) {
        $missed += "an attribute inside an r#""# fixture counted as a suppression site, or the real one next to it did not"
    }
    # (iv) weak assertions: the same pair.
    if ((& $countWeak "// the old test said assert!(f().is_ok()); we assert on the value now`n#[test] fn a() { assert!(f().is_ok()); }`n") -ne 1) {
        $missed += "prose quoting assert!(..is_ok()) changed the weak-assertion count"
    }
    if ((& $countWeak "// #[test] fn a() { assert!(f().is_ok()); }`n") -ne 0) {
        $missed += "a commented-out weak assertion counted - the register can be satisfied by deleting live code"
    }
    # (v) and prose must not be able to SATISFY a register either: with the code
    #     deleted but the comment kept, the ratchet has to fail loudly.
    Set-Content -Path $pl -Value "// #[allow(dead_code)]`nfn a() {}`n"
    Set-Content -Path $ps -Value "crates/prose/src/lib.rs | 1"
    $script:Failures = 0
    $null = Test-AllowSuppressions -Root $t
    if ($script:Failures -eq 0) { $missed += "a file whose only remaining `#[allow(dead_code)]` is a comment passed a baseline of 1 - prose satisfied the register" }
    Remove-Item -Recurse -Force $t

    # 9g. PROBE REPORT CONTRACTS. The four WP00 probes used to produce evidence
    #     nothing read, so the contracts are new; a contract that has never been
    #     shown to reject a bad report is a wish. Each capability gets its real
    #     shape (must pass) plus planted violations (must fail), and the vacuous
    #     cases are planted too - an empty correlations list, old_bytes == new_bytes,
    #     a probe whose "success" is the only content — because those are the shapes
    #     that let a green suite certify nothing.
    $expectContractPass = {
        param($json, $cap, $what)
        $script:Failures = 0
        $null = Test-ProbeReportContent -Report ($json | ConvertFrom-Json) -Capability $cap
        if ($script:Failures -ne 0) { $missed += "probe contract '$cap' rejected a compliant report ($what)" }
    }
    $expectContractFail = {
        param($json, $cap, $what)
        $script:Failures = 0
        $null = Test-ProbeReportContent -Report ($json | ConvertFrom-Json) -Capability $cap
        if ($script:Failures -eq 0) { $missed += "probe contract '$cap' accepted a violating report: $what" }
    }

    $adapterGood = '{"schema_version":1,"capability":"adapter_luid_correlation","success":true,"vulkan_devices":[{"device_name":"NVIDIA RTX 3050 A","device_type":"DISCRETE_GPU","vendor_id":4318,"device_id":10403,"luid_valid":true,"luid":123}],"dxgi_adapters":[{"description":"NVIDIA RTX 3050 A","vendor_id":4318,"device_id":10403,"luid":123,"dedicated_video_memory":4081057792}],"correlations":[{"vulkan_device":"NVIDIA RTX 3050 A","result":"Matched","reason":"luid+ids","matched_adapter":{"luid":123}}],"negative_rule_check":"ok: mismatched LUID matches no adapter","budget":{"budget":3468899124},"diagnostics":[]}'
    & $expectContractPass $adapterGood 'adapter_luid_correlation' 'the shape the real probe emits'
    & $expectContractFail ($adapterGood -replace '"result":"Matched"', '"result":"MismatchedByVendorDevice"') 'adapter_luid_correlation' 'a Vulkan device that did not correlate'
    & $expectContractFail ($adapterGood -replace '"correlations":\[\{"vulkan_device":"NVIDIA RTX 3050 A","result":"Matched","reason":"luid\+ids","matched_adapter":\{"luid":123\}\}\]', '"correlations":[]') 'adapter_luid_correlation' 'an EMPTY correlations list (everything else would pass vacuously)'
    & $expectContractFail ($adapterGood -replace '"budget":3468899124', '"budget":0') 'adapter_luid_correlation' 'a zero budget figure'
    & $expectContractFail ($adapterGood -replace '"dedicated_video_memory":4081057792', '"dedicated_video_memory":0') 'adapter_luid_correlation' 'an adapter matched to a discrete device but reporting no VRAM'
    & $expectContractFail ($adapterGood -replace '"success":true', '"success":false') 'adapter_luid_correlation' 'success=false'
    & $expectContractFail ($adapterGood -replace '"luid":123,"dedicated_video_memory"', '"luid":999,"dedicated_video_memory"') 'adapter_luid_correlation' 'a DXGI adapter whose LUID disagrees with the Vulkan device'

    # The compliant shape is the REAL one, lossy entry included: v.ogg carries a
    # declared tolerance and a non-matching sample count, and that is correct. The
    # first version of the media rule demanded equality everywhere and failed the
    # gate on valid evidence, so this pair is the regression guard for BOTH
    # directions - accept tolerance when declared, reject it when not.
    $mediaGood = '{"schema_version":1,"capability":"media_decode_resample","success":true,"ffmpeg_version":"ffmpeg 9","probed":[{"file":"src.wav","codec":"pcm_s16le","sample_rate":44100,"duration_secs":2.0,"streams_declared":1},{"file":"v.ogg","codec":"vorbis","sample_rate":44100,"duration_secs":2.0,"streams_declared":1}],"decoded":[{"file":"src.wav","decoded_samples":88200,"expected_samples":88200,"declared_tolerance":0,"exact":true},{"file":"v.ogg","decoded_samples":88640,"expected_samples":88200,"declared_tolerance":4096,"exact":true}],"resampler":{"config":"rubato","input_samples":88576,"output_samples":96268,"expected_output":96000,"declared_tolerance":768,"exact":true},"diagnostics":["all media checks verified"]}'
    & $expectContractPass $mediaGood 'media_decode_resample' 'the shape the real probe emits, lossy vorbis entry included'
    & $expectContractFail ($mediaGood -replace '"exact":true},{"file":"v.ogg"', '"exact":false},{"file":"v.ogg"') 'media_decode_resample' 'a lossless decode marked not exact'
    & $expectContractFail ($mediaGood -replace '"declared_tolerance":4096', '"declared_tolerance":0') 'media_decode_resample' 'a tolerance-free claim on a decode whose samples do NOT match (the spec 20.6 PCM case)'
    & $expectContractFail ($mediaGood -replace '"file":"v.ogg","decoded_samples"', '"file":"v.unprobed.ogg","decoded_samples"') 'media_decode_resample' 'a decoded file ffprobe never reported'
    & $expectContractFail ($mediaGood -replace '"output_samples":96268,"expected_output":96000,"declared_tolerance":768', '"output_samples":96268,"expected_output":96000,"declared_tolerance":0') 'media_decode_resample' 'a resampler declaring zero tolerance while overshooting by 268 samples'
    & $expectContractFail ($mediaGood -replace '"output_samples":96268', '"output_samples":0') 'media_decode_resample' 'a resampler that produced nothing'
    & $expectContractFail ($mediaGood -replace '"diagnostics":\["all media checks verified"\]', '"diagnostics":[]') 'media_decode_resample' 'the verification line missing from diagnostics'

    $exportGood = '{"schema_version":1,"capability":"export_rawvideo_wav_mux_verify","success":true,"streams_found":[1,1],"video_frames_declared":16,"video_bytes_equal":true,"audio_samples_decoded":44100,"diagnostics":[]}'
    & $expectContractPass $exportGood 'export_rawvideo_wav_mux_verify' 'the shape the real probe emits'
    & $expectContractFail ($exportGood -replace '"streams_found":\[1,1\]', '"streams_found":[1]') 'export_rawvideo_wav_mux_verify' 'a mux with no audio stream'
    & $expectContractFail ($exportGood -replace '"video_bytes_equal":true', '"video_bytes_equal":false') 'export_rawvideo_wav_mux_verify' 'video that did not round-trip byte for byte'

    $replaceGood = '{"schema_version":1,"capability":"atomic_replacement","success":true,"old_bytes":"aaa","new_bytes":"bbb","fault_before_dest_hash":"aaa","after_commit_dest_hash":"bbb","backup_hash":"aaa","diagnostics":["fault-before rejected as expected","atomic replacement verified end to end"]}'
    & $expectContractPass $replaceGood 'atomic_replacement' 'the shape the real probe emits'
    & $expectContractFail ($replaceGood -replace '"new_bytes":"bbb"', '"new_bytes":"aaa"') 'atomic_replacement' 'old_bytes == new_bytes, which makes every hash equality below vacuous'
    & $expectContractFail ($replaceGood -replace '"fault_before_dest_hash":"aaa"', '"fault_before_dest_hash":"ccc"') 'atomic_replacement' 'a fault injection that corrupted the destination'
    & $expectContractFail ($replaceGood -replace '"diagnostics":\["fault-before rejected as expected","atomic replacement verified end to end"\]', '"diagnostics":[]') 'atomic_replacement' 'the rejected-fault evidence missing from diagnostics'

    # An unknown capability must not be waved through, and an empty probe list must
    # not "pass" the step.
    & $expectContractFail '{"schema_version":1,"capability":"brand_new_capability","success":true}' 'brand_new_capability' 'a capability with no contract defined'
    $script:Failures = 0
    $null = Test-ProbeReports -Root $t -Contracts @{}
    if ($script:Failures -eq 0) { $missed += "Test-ProbeReports passed with ZERO probes configured - a loop over an empty list is not a gate step" }

    # 10. the checks must PASS on the real tree, or the self-test is a lie too
    $script:Failures = 0
    $null = Test-SceneManifests -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "real benchmarks/scenes manifests do not satisfy Test-SceneManifests" }
    $script:Failures = 0
    $null = Test-FeatureCoverage -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "real feature set does not satisfy Test-FeatureCoverage" }
    # The scanner itself must not be silently returning nothing: a coverage
    # check over zero features passes by construction.
    $realFeatures = Get-DeclaredFeatures -Root $RepoRoot
    if ($realFeatures.Count -lt 2) {
        $missed += "feature scanner found $($realFeatures.Count) feature(s), but this tree declares at least preview-audio and test-faults - the parser is under-reporting"
    }
    $script:Failures = 0
    $null = Test-CrateLinkage -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "real crate linkage set does not satisfy Test-CrateLinkage (update tools/unlinked_crates_allowed.txt deliberately)" }
    $script:Failures = 0
    $realDead = Measure-DeadSurface -Root $RepoRoot
    $null = Test-DeadSurface -Root $RepoRoot -Measured $realDead
    if ($script:Failures -ne 0) { $missed += "real orphan register (tools/orphan_exports.txt) does not match the scan - regenerate it with -DeadSurfaceReport" }
    if ($realDead.Declared -lt 500 -or $realDead.ExternalRef -lt 100) {
        $missed += "dead-surface scan reported declared=$($realDead.Declared) external=$($realDead.ExternalRef); this workspace has thousands of pub items, so the scanner is under-reading the tree"
    }
    $script:Failures = 0
    $null = Test-AllowSuppressions -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "real suppression register (tools/allow_suppressions.txt) is out of step - regenerate with -DataReport" }
    $script:Failures = 0
    $realWeak = Measure-WeakAssertions -Root $RepoRoot
    $null = Test-WeakAssertions -Root $RepoRoot -Measured $realWeak
    if ($script:Failures -ne 0) { $missed += "real weak-assertion register (tools/weak_assertions.txt) does not match the scan - recount and update it deliberately" }
    $weakTotal = ($realWeak.Values | Measure-Object -Sum).Sum
    if ($weakTotal -lt 40) {
        $missed += "weak-assertion scan found only $weakTotal sites tree-wide (this tree measures ~72); the counter is under-reading"
    }
    $script:Failures = 0
    $null = Test-NoSchemaDirectory -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "schemas/ or a dangling schemas/ reference exists on the real tree (the deletion is a deliberate ADR-0023 decision)" }
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $RepoRoot
    if ($script:Failures -ne 0) { $missed += "real data-file set does not satisfy Test-ReferencedDataFiles" }

    if ($missed.Count -gt 0) {
        Write-Host ""
        $missed | ForEach-Object { Write-Host "  SELF-TEST DEFECT: $_" -ForegroundColor Red }
        Write-Fail "$($missed.Count) gate check(s) cannot fail - the script would certify what it never tested"
        return $false
    }
    Write-Pass "all self-test controls fired: every gate above can fail"
    return $true
}

# ——————————————————————————————— main

if ($SelfTest) {
    $ok = Invoke-SelfTest
    # A leaking control can make $ok an ARRAY (measured 2026-11-20: a bare
    # [hashtable].Remove() in the C5/C6 arms pushed extra elements in, a
    # planted C1 defect printed SELF-TEST DEFECT, and -SelfTest still exited
    # 0 - a non-empty array coerces to $true, so `-not $ok` skipped the exit).
    # Judge by BOTH the single returned verdict and the failure count that the
    # final Write-Fail always increments.
    $okList = @($ok)
    if ($okList.Count -ne 1 -or $okList[0] -ne $true -or $script:Failures -gt 0) {
        Pop-Location -ErrorAction SilentlyContinue
        exit 1
    }
    exit 0
}

if ($DeadSurfaceReport) {
    # Diagnostic mode: prints the measurement so the baseline can be regenerated
    # and reviewed by a human instead of trusted from a count.
    $m = Measure-DeadSurface -Root $RepoRoot
    Write-Host "declared=$($m.Declared) consumed_cross_crate=$($m.ExternalRef) internal_only=$($m.InternalOnly.Count) orphans=$($m.Orphans.Count)"
    $m.Orphans | ForEach-Object { Write-Host "ORPHAN $_" }
    # The leniency, measured: items the raw sweep calls USED whose only
    # mentions outside the declaration sit in a comment. Printed for review,
    # never ratcheted - the point is that the register can now say HOW MUCH it
    # understates instead of only that it might.
    $proseCount = @($m.CommentSupported).Count
    Write-Host "comment-only-referenced ($proseCount): would be orphans under a code-only sweep"
    $m.CommentSupported | ForEach-Object { Write-Host "  PROSE-ONLY $_" }
    exit 0
}

if ($DataReport) {
    # Diagnostic mode for the two file-level registers, so their baselines are
    # generated from measurement rather than from a hand-maintained list.
    # Both listings call the SAME function the enforcing gate calls, so a
    # register regenerated here cannot be built from a measurement the check
    # itself would never make.
    Write-Host "--- allow(dead_code/unused) suppressions per file (code only) ---"
    $sup = Measure-AllowSuppressions -Root $RepoRoot
    foreach ($k in ($sup.Keys | Sort-Object)) { Write-Host "$k | $($sup[$k])" }
    Write-Host "--- weak assertions per crate (code only, assert! + .is_ok()) ---"
    $weak = Measure-WeakAssertions -Root $RepoRoot
    foreach ($k in ($weak.Keys | Sort-Object)) { Write-Host "$k | $($weak[$k])" }
    Write-Host "--- unreferenced data files (against the current allowlist) ---"
    $script:Failures = 0
    $null = Test-ReferencedDataFiles -Root $RepoRoot
    exit 0
}

# Resolve HEAD ONCE for every entry point below so the provenance checks and
# the printed fingerprint cannot disagree with each other.
$script:CertifyCommit = Get-PackageCertifyCommit -Root $RepoRoot

if ($PackagingReport) {
    # Staging copies files. This fast report checks a package WITHOUT starting
    # Cargo; provenance adds four executable hashes and the one Git read above.
    # What the byte pairs mean across runs: Test-PackageProvenance's header.
    $releaseDir = Join-Path $TargetDir 'release'
    Write-Status "Repo: $RepoRoot"
    Write-Status "Package: $PackageDir"
    Write-Status "Release: $releaseDir"
    Write-Status "Certified commit: $script:CertifyCommit"
    $null = Test-PackagingLayout -Root $RepoRoot -PackagePath $PackageDir -BinariesOptional:$AllowUnstagedBinaries
    $null = Test-PackageProvenance -Root $RepoRoot -PackagePath $PackageDir -ReleaseDir $releaseDir -CertifyCommit $script:CertifyCommit -WarnOnly:$AllowUnstagedBinaries
    if ($script:Failures -gt 0) { exit 1 }
    exit 0
}

Push-Location $RepoRoot
try {
    Write-Status "=== verify_release.ps1 - spec 20.12 release gate ==="
    Write-Status "Repo: $RepoRoot"
    Write-Status "Target dir: $TargetDir"
    Write-Status "Certified commit: $script:CertifyCommit"
    $env:CARGO_TARGET_DIR = $TargetDir

    $null = Test-CargoLock
    Write-Status "toolchain: $(rustc --version) / $(cargo --version)"

    if (-not (Test-Format)) { $null = Write-Fail "cargo fmt --check failed" }

    $null = Test-NoFatalMacros -Root $RepoRoot
    $null = Test-WorkspaceMembership -Root $RepoRoot
    $null = Test-CrateLinkage -Root $RepoRoot
    $deadSurface = Measure-DeadSurface -Root $RepoRoot
    $null = Test-DeadSurface -Root $RepoRoot -Measured $deadSurface
    $null = Test-AllowSuppressions -Root $RepoRoot
    $weakCounted = Measure-WeakAssertions -Root $RepoRoot
    $null = Test-WeakAssertions -Root $RepoRoot -Measured $weakCounted
    $null = Test-NoSchemaDirectory -Root $RepoRoot
    $null = Test-ReferencedDataFiles -Root $RepoRoot
    $null = Test-TestFaultsReleaseSafe -Root $RepoRoot
    $null = Test-FeatureCoverage -Root $RepoRoot

    # clippy: measure, then ratchet. `-D warnings` is what spec 20.12 asks for;
    # the ceiling is how a tree with legacy warnings honors it honestly.
    Write-Status "clippy --workspace --all-targets (warning count for the ratchet)..."
    $clippyLog = Join-Path $TargetDir "verify_clippy.log"
    $clippy = Invoke-Logged -FilePath "cargo" -Arguments @("clippy", "--workspace", "--all-targets", "--message-format=short") -LogPath $clippyLog
    if ($clippy.Exit -ne 0) { $null = Write-Fail "clippy reported ERRORS (see $clippyLog)" }
    $warnCount = @($clippy.Lines | Where-Object { $_ -match '\.rs:\d+:\d+: warning:' }).Count
    $null = Test-ClippyCeiling -Measured $warnCount

    $adapter = Invoke-AdapterPreGate -Root $RepoRoot
    if (-not $adapter[0]) { $null = Write-Fail "adapter pre-gate: $($adapter[1])" }

    # The other four WP00 capability probes, as gate steps rather than manual
    # rituals. Their reports used to be printed and never read; now each one is
    # written by THIS run and its content is asserted (see Invoke-Probe's header for
    # what was measured before this line existed).
    Write-Status "WP00 capability probes (adapter correlation, media decode+resample, export mux verify, atomic replacement)..."
    $null = Test-ProbeReports -Root $RepoRoot

    $debugLog = Join-Path $TargetDir "verify_tests_debug.log"
    $null = Invoke-TestSuite -Label "test suite (debug)" -CargoArgs @("test", "--workspace", "--locked", "--no-fail-fast") -LogPath $debugLog

    Write-Status "fault-injection suite (test-faults ON, test profile only)..."
    $null = Invoke-TestSuite -Label "fault suites (test-faults)" -CargoArgs @("test", "-p", "anim_export", "--features", "test-faults") -LogPath (Join-Path $TargetDir "verify_faults.log")

    Write-Status "audio preview transport (preview-audio feature)..."
    $null = Invoke-TestSuite -Label "anim_audio (preview-audio)" -CargoArgs @("test", "-p", "anim_audio", "--features", "preview-audio") -LogPath (Join-Path $TargetDir "verify_audio_preview.log")

    Write-Status "release build..."
    $releaseBuild = Invoke-Logged -FilePath "cargo" -Arguments @("build", "--workspace", "--locked", "--release") -LogPath (Join-Path $TargetDir "verify_release_build.log")
    if ($releaseBuild.Exit -ne 0) { $null = Write-Fail "release build failed (see $(Join-Path $TargetDir 'verify_release_build.log'))" } else { Write-Pass "release build successful" }

    $null = Invoke-TestSuite -Label "test suite (release)" -CargoArgs @("test", "--workspace", "--locked", "--release", "--no-fail-fast") -LogPath (Join-Path $TargetDir "verify_tests_release.log")

    if (-not $SkipDeterminism10k) {
        Write-Status "10,000-frame determinism (two fresh processes)..."
        $runner = Join-Path $TargetDir "release\anim_headless.exe"
        if (-not (Test-Path $runner)) { $null = Write-Fail "runner missing: $runner (release build did not produce it)" }
        else {
            $sceneA = Join-Path $RepoRoot "benchmarks\scenes\test_a\scene.frozen"
            $out1 = Join-Path ([IO.Path]::GetTempPath()) "det_10k_run1"
            $out2 = Join-Path ([IO.Path]::GetTempPath()) "det_10k_run2"
            $detArgs = @("determinism", "--scene", $sceneA, "--frames", "10000", "--cadence",
                "120", "--audio-chunk", "1024", "--readback-slots", "4", "--out")
            $ranBoth = $true
            foreach ($o in @($out1, $out2)) {
                $det = Invoke-Logged -FilePath $runner -Arguments ($detArgs + @($o))
                if ($det.Exit -ne 0) {
                    $null = Write-Fail "determinism run failed for $o (exit $($det.Exit))"
                    $ranBoth = $false
                }
            }
            if ($ranBoth) {
                foreach ($p in @($out1, $out2)) {
                    if (-not (Test-Path (Join-Path $p "report.json"))) {
                        $null = Write-Fail "determinism exited 0 but wrote no report.json in $p"
                        $ranBoth = $false
                    }
                }
            }
            if ($ranBoth) {
                $r1 = Get-Content (Join-Path $out1 "report.json") -Raw | ConvertFrom-Json
                $r2 = Get-Content (Join-Path $out2 "report.json") -Raw | ConvertFrom-Json
                $cmp = Test-DeterminismReports -R1 $r1 -R2 $r2
                if (-not $cmp[0]) {
                    $null = Write-Fail "10,000-frame determinism: $($cmp[1])"
                } else {
                    Write-Pass ("10,000-frame determinism: two fresh processes identical " +
                        "on frame_input/simulation/event/pcm and on frames+ticks, AND on " +
                        "what the runner echoed as consumed - document " +
                        "$($r1.engine.document_hash), $($r1.engine.ticks) ticks at cadence " +
                        "$($r1.engine.cadence_ticks) ticks, " +
                        "$($r1.engine.schedule_occurrences) scheduled occurrences, " +
                        "$($r1.engine.audio_sample_frames) mixed sample frames over a scene " +
                        "measuring $($r1.engine.measured_nodes) nodes / " +
                        "$($r1.engine.measured_tracks) tracks / " +
                        "$($r1.engine.measured_events) events (was: BLAKE3 over frame " +
                        "indices, ADR-0023 §7 -> §9). SCOPED: this runner echoes readback " +
                        "slots and does not consume them; the §20.7 slot-equivalence " +
                        "property is proven on the export path instead (ADR-0026: the " +
                        "ring capacity is a live input, echoed in ExportReport, " +
                        "byte-invariant across 1/3/8, and refused at 0).")
                }
            }
        }
    } else {
        Write-Warn "10,000-frame determinism SKIPPED by -SkipDeterminism10k"
        $script:Skipped += "10,000-frame determinism"
    }

    # Spec 20.12 requires a "successful long export". The previous revision
    # declared -SkipLongExport and then NEVER referenced it: there was no
    # export step at all, so the flag was inert and the gate silently omitted a
    # mandatory spec check while still printing ALL GATES PASSED. Now: either
    # the export really runs, or its absence is a FAILURE, or the skip is
    # recorded and the run ends as "PASSED WITH SKIPS" instead of a pass.
    if ($SkipLongExport) {
        Write-Warn "long export SKIPPED by -SkipLongExport (spec 20.12 requires it - this is NOT a full release certification)"
        $script:Skipped += "long export (spec 20.12)"
    } else {
        Write-Status "long export (600 frames) ..."
        $runner = Join-Path $TargetDir "release\anim_headless.exe"
        $project = Join-Path $RepoRoot "benchmarks\scenes\long_export\long_export_project.anim.json"
        $outFile = Join-Path ([IO.Path]::GetTempPath()) "vr_long_export.mp4"
        if (-not (Test-Path $runner)) {
            $null = Write-Fail "runner missing: $runner (release build did not produce it)"
        } elseif (-not (Test-Path $project)) {
            $null = Write-Fail "no long-export project fixture at $project - add one or pass -SkipLongExport (which records the omission rather than hiding it)"
        } else {
            # FFmpeg progress goes to stderr by design, so this must not run
            # under $ErrorActionPreference = "Stop" (see Invoke-Logged).
            $exp = Invoke-Logged -FilePath $runner -Arguments @(
                "export", "--project", $project, "--output", $outFile,
                "--frames", "0..600", "--alpha", "composite", "--background", "000000", "--overwrite"
            )
            if ($exp.Exit -ne 0) { $null = Write-Fail "long export failed (exit $($exp.Exit))" }
            elseif (-not (Test-Path $outFile)) { $null = Write-Fail "long export exited 0 but produced no output file" }
            else {
                $size = (Get-Item $outFile).Length
                if ($size -lt 1024) {
                    $null = Write-Fail "long export output implausible: $size bytes"
                } else {
                    # THE EXPORT REPORT IS EVIDENCE, NOT LOG DRESSING. The CLI now
                    # prints an ExportReport naming the device that drew the frames;
                    # the gate reads it and refuses if that is not the same discrete
                    # adapter its own GPU pre-gate recorded. Without this line a
                    # long export rendered on the iGPU would have been certified by a
                    # gate that had just measured the RTX 3050 A.
                    $reportLine = @($exp.Lines | Where-Object { $_ -match '^\s*\{' } | Select-Object -Last 1)
                    if ($reportLine.Count -ne 1) {
                        $null = Write-Fail "long export printed no JSON ExportReport (the CLI must print exactly one)"
                    } else {
                        $report = $null
                        try { $report = $reportLine[0] | ConvertFrom-Json } catch {
                            $null = Write-Fail "long export report is not JSON: $($_.Exception.Message)"
                        }
                        if ($null -ne $report) {
                            if ($report.video_frames -ne 600) {
                                $null = Write-Fail "long export report says $($report.video_frames) video frames, expected 600"
                            } elseif ([string]::IsNullOrWhiteSpace($report.adapter)) {
                                $null = Write-Fail "long export report names no adapter - the device that drew these frames is unknown"
                            } elseif ($report.adapter -notmatch 'DiscreteGpu') {
                                $null = Write-Fail "long export rendered on $($report.adapter); spec 20.12 evidence must come from the discrete adapter the pre-gate recorded"
                            } elseif ($report.output_hash -notmatch '^[0-9a-f]{64}$') {
                                $null = Write-Fail "long export output_hash is not a blake3 hex digest: $($report.output_hash)"
                            } else {
                                $null = Write-Pass "long export completed ($size bytes, $($report.video_frames) frames, adapter $($report.adapter))"
                            }
                        }
                    }
                    Remove-Item $outFile -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }

    $null = Test-SceneManifests -Root $RepoRoot
    $prodGateScript = Join-Path $PSScriptRoot "verify_level3_production.ps1"
    $runnerForProd = Join-Path $TargetDir "release\anim_headless.exe"
    if (-not (Test-Path $prodGateScript)) {
        $null = Write-Fail "production gate script missing: $prodGateScript"
    } elseif (-not (Test-Path $runnerForProd)) {
        $null = Write-Fail "runner missing for production gate: $runnerForProd"
    } else {
        $prodOutDir = Join-Path ([IO.Path]::GetTempPath()) ("vr_level3_prod_" + [Guid]::NewGuid().ToString("N"))
        $prodRun = Invoke-Logged -FilePath "powershell" -Arguments @(
            "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $prodGateScript,
            "-Runner", $runnerForProd,
            "-OutputDirectory", $prodOutDir
        )
        if ($prodRun.Exit -ne 0) {
            $null = Write-Fail "five-scene production gate failed (exit $($prodRun.Exit))"
        } else {
            $null = Write-Pass "five-scene production gate passed (report in $prodOutDir)"
        }
    }
    if ($AllowUnstagedBinaries) {
        # Routine flow: nothing is staged, so both checks point at -PackageDir
        # as it exists and every provenance problem becomes a NAMED waiver.
        # On a stale directory those waivers are the #38 finding surfacing as
        # numbers, not a regression; the byte pairs there are cross-run noise
        # by construction (see Test-PackageProvenance's header).
        $null = Test-PackagingLayout -Root $RepoRoot -PackagePath $PackageDir -BinariesOptional
        $null = Test-PackageProvenance -Root $RepoRoot -PackagePath $PackageDir -ReleaseDir (Join-Path $TargetDir 'release') -CertifyCommit $script:CertifyCommit -WarnOnly
    } else {
        # Full certification: staging happens HERE - after every build step of
        # this run (step [4] of the ordering proof in Test-PackageProvenance),
        # into a fresh GUID-named directory - so both checks run STRICT against
        # the bytes this run produced. A stale -PackageDir can no longer be
        # silently certified by a green banner.
        $runPackageDir = Stage-PackageInRun -Root $RepoRoot -ReleaseTarget $TargetDir -BasePackageDir $PackageDir
        if ($null -ne $runPackageDir) {
            $null = Test-PackagingLayout -Root $RepoRoot -PackagePath $runPackageDir
            $null = Test-PackageProvenance -Root $RepoRoot -PackagePath $runPackageDir -ReleaseDir (Join-Path $TargetDir 'release') -CertifyCommit $script:CertifyCommit
        }
    }

    # bin target coverage from cargo metadata (the authoritative list)
    Push-Location $RepoRoot
    $metaRun = Invoke-Logged -FilePath "cargo" -Arguments @("metadata", "--no-deps", "--format-version", "1")
    Pop-Location
    $metaJson = @($metaRun.Lines | Where-Object { $_.StartsWith("{") } | Select-Object -First 1)
    if ($metaRun.Exit -ne 0 -or $metaJson.Count -eq 0) {
        $null = Write-Fail "cargo metadata failed (exit $($metaRun.Exit)) - bin target coverage is unverifiable"
    } else {
        $bins = Get-BinTargetsFromMetadata -MetadataJson $metaJson[0]
        # Vacuity guard: an empty list makes the coverage check pass by
        # construction while certifying nothing (exactly what happened on the
        # first end-to-end run of this rewritten gate).
        if ($bins.Count -lt 5) {
            $null = Write-Fail "cargo metadata parse yielded $($bins.Count) bin target(s); this workspace builds 11 - the parse is broken, not the coverage"
        } else {
            $null = Test-BinTargetCoverage -BinTargets $bins
        }
    }

    Write-Host ""
    if ($script:Failures -gt 0) {
        Write-Host "=== GATE FAILED: $($script:Failures) check(s) failed ===" -ForegroundColor Red
        if ($script:Skipped.Count -gt 0) { Write-Host "    checks waived or not run: $($script:Skipped -join '; ')" -ForegroundColor Yellow }
        exit 1
    }
    if ($script:Skipped.Count -gt 0) {
        # The previous revision printed "ALL GATES PASSED" with gates skipped,
        # which is how an opt-out silently became a certification.
        Write-Host "=== GATE PASSED WITH $($script:Skipped.Count) SKIPPED CHECK(S): $($script:Skipped -join '; ') ===" -ForegroundColor Yellow
        Write-Host "    This is NOT a full release certification." -ForegroundColor Yellow
        exit 0
    }
    Write-Host "=== ALL GATES PASSED - release candidate verified ===" -ForegroundColor Green
    Write-Host "    adapter: $($adapter[1])" -ForegroundColor DarkGray
    exit 0
} finally {
    Pop-Location -ErrorAction SilentlyContinue
}
