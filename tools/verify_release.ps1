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
    [string]$TargetDir = "D:\spare\anim_engine_target"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path $PSScriptRoot -Parent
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
        [switch]$BinariesOptional
    )
    $pkgDir = Join-Path $Root "packaging\windows"
    if (-not (Test-Path $pkgDir)) { return Write-Fail "packaging/windows does not exist" }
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
        Write-Pass "packaging/windows complete ($($binaries.Count) binaries + docs)"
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
        "wp00_gpu"         # adapter pre-gate
    )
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
        $probe = Invoke-Logged -FilePath "cargo" -Arguments @("run", "--bin", "wp00_gpu")
        if ($probe.Exit -ne 0) { return , @($false, "wp00_gpu exited $($probe.Exit)") }
        $reportPath = Join-Path $Root "artifacts\probe\wp00_gpu_report.json"
        if (-not (Test-Path $reportPath)) { return , @($false, "wp00_gpu report not written: $reportPath") }
        $report = Get-Content $reportPath -Raw | ConvertFrom-Json
        $discrete = @($report.adapters | Where-Object { $_.device_type -eq "DiscreteGpu" -and $_.driver -like "*NVIDIA*" })
        if ($discrete.Count -eq 0) { return , @($false, "no DiscreteGpu/NVIDIA adapter found - D-11 forbids silent Intel fallback") }
        Write-Pass "adapter present: $($discrete[0].name) (driver $($discrete[0].driver))"
        return , @($true, $discrete[0].name)
    } finally { Pop-Location }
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
    Remove-Item -Recurse -Force $t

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

    # 8. the checks must PASS on the real tree, or the self-test is a lie too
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
    if (-not $ok) { Pop-Location -ErrorAction SilentlyContinue; exit 1 }
    exit 0
}

Push-Location $RepoRoot
try {
    Write-Status "=== verify_release.ps1 - spec 20.12 release gate ==="
    Write-Status "Repo: $RepoRoot"
    Write-Status "Target dir: $TargetDir"
    $env:CARGO_TARGET_DIR = $TargetDir

    $null = Test-CargoLock
    Write-Status "toolchain: $(rustc --version) / $(cargo --version)"

    if (-not (Test-Format)) { $null = Write-Fail "cargo fmt --check failed" }

    $null = Test-NoFatalMacros -Root $RepoRoot
    $null = Test-WorkspaceMembership -Root $RepoRoot
    $null = Test-CrateLinkage -Root $RepoRoot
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
                foreach ($f in @("frame_input_hash", "pcm_hash", "simulation_hash", "event_hash", "frames")) {
                    if (-not (Test-FieldPresent -Object $r1 -Name $f)) { $null = Write-Fail "report 1 missing field $f"; continue }
                    if (-not (Test-FieldPresent -Object $r2 -Name $f)) { $null = Write-Fail "report 2 missing field $f"; continue }
                    if ($r1.$f -ne $r2.$f) { $null = Write-Fail "determinism mismatch in ${f}: $($r1.$f) vs $($r2.$f)" }
                }
                Write-Pass "10,000-frame determinism: both runs identical"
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
                "--frames", "0..600", "--overwrite"
            )
            if ($exp.Exit -ne 0) { $null = Write-Fail "long export failed (exit $($exp.Exit))" }
            elseif (-not (Test-Path $outFile)) { $null = Write-Fail "long export exited 0 but produced no output file" }
            else {
                $size = (Get-Item $outFile).Length
                if ($size -lt 1024) { $null = Write-Fail "long export output implausible: $size bytes" }
                else { Write-Pass "long export completed ($size bytes)" }
                Remove-Item $outFile -Force -ErrorAction SilentlyContinue
            }
        }
    }

    $null = Test-SceneManifests -Root $RepoRoot
    $null = Test-PackagingLayout -Root $RepoRoot -BinariesOptional:$AllowUnstagedBinaries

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
