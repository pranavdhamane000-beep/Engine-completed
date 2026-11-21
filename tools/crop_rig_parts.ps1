<#
.SYNOPSIS
    Trim the supplied rig masters to their alpha bounding boxes and emit the
    trim table the document builder reads.

.DESCRIPTION
    The rig arrives as 1024 x 1536 canvases (README: "import every cutout at
    (0, 0) with trimming disabled"). The renderer packs ONE atlas of
    ATLAS_MAX_WIDTH x ATLAS_MAX_HEIGHT = 4096 x 4096 with a 1-texel shelf pad
    (anim_render/src/texture.rs), so a 1025 x 1537 cell fits three per row and
    26 of them would need ~13,842 texels of height: pack_atlas refuses with
    ExceedsAtlasCapacity. Trimming each part to its opaque box is therefore not
    a size optimisation, it is the only way this rig can be drawn at all.

    Trimming moves the artwork inside its own canvas, so the pivot is no longer
    the cell centre. The builder recovers that by offsetting each node by
    (trim centre - pivot) in world units; this script therefore records BOTH
    the trim rect and the pivot from the rig README, so the offset is computed
    from committed data rather than re-derived by whoever writes the next scene.

    Determinism: the bounding box is a pure function of the pixels, the output
    order is sorted by file name, and the table is written with fixed formatting.
    Re-running over the same inputs must produce byte-identical PNGs and JSON.

.USAGE
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/crop_rig_parts.ps1 `
        -SourceDir benchmarks/scenes/level3_walk_jump_landing/source `
        -OutDir    benchmarks/scenes/level3_walk_jump_landing/trimmed
#>

[CmdletBinding()]
param(
    [string]$SourceDir = "benchmarks\scenes\level3_walk_jump_landing\source",
    [string]$OutDir = "benchmarks\scenes\level3_walk_jump_landing\trimmed",
    [string]$TablePath = "benchmarks\scenes\level3_walk_jump_landing\trim_table.json"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$RepoRoot = Split-Path $PSScriptRoot -Parent
$SourceDir = Join-Path $RepoRoot $SourceDir
$OutDir = Join-Path $RepoRoot $OutDir
$TablePath = Join-Path $RepoRoot $TablePath

if (-not (Test-Path $SourceDir)) {
    throw "source rig directory not found: $SourceDir"
}
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

# Rig README pivots, master-canvas pixels, origin top-left. Keyed by the file
# stem so a renamed part fails loudly instead of defaulting silently.
$Pivots = @{
    'inner_cloak_lining'      = @(516, 730)
    'outer_cloak_far'         = @(573, 732)
    'cuff_lining_far'         = @(644, 573)
    'hand_far'                = @(687, 788)
    'forearm_far'             = @(644, 573)
    'upper_arm_far'           = @(601, 391)
    'foot_far'                = @(550, 1346)
    'shin_far'                = @(551, 1037)
    'thigh_far'               = @(548, 843)
    'foot_near'               = @(361, 1387)
    'shin_near'               = @(431, 1069)
    'thigh_near'              = @(464, 843)
    'pelvis'                  = @(506, 799)
    'outer_cloak_near'        = @(552, 733)
    'rear_collar'             = @(516, 730)
    'head_neck'               = @(520, 319)
    'upper_torso_collar'      = @(516, 730)
    'contact_shadow_near'     = @(516, 730)
    'cuff_lining_near'        = @(368, 573)
    'hand_near'               = @(354, 777)
    'forearm_near'            = @(368, 573)
    'upper_arm_near'          = @(420, 354)
    # Foot swaps keep the ankle pivot of the flat foot they replace (README:
    # "Keep the same layer origin and ankle pivot when swapping").
    'foot_far_heel_contact'   = @(550, 1346)
    'foot_far_toe_off'        = @(550, 1346)
    'foot_near_heel_contact'  = @(361, 1387)
    'foot_near_toe_off'       = @(361, 1387)
}

Add-Type -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class AlphaCrop
{
    public class Result
    {
        public int CanvasW;
        public int CanvasH;
        public int X;
        public int Y;
        public int W;
        public int H;
        public long Opaque;
    }

    public static Result Measure(Bitmap bmp)
    {
        int w = bmp.Width, h = bmp.Height;
        var rect = new Rectangle(0, 0, w, h);
        BitmapData data = bmp.LockBits(rect, ImageLockMode.ReadOnly,
            PixelFormat.Format32bppArgb);
        int[] buf = new int[w * h];
        Marshal.Copy(data.Scan0, buf, 0, buf.Length);
        bmp.UnlockBits(data);

        int minX = w, minY = h, maxX = -1, maxY = -1;
        long opaque = 0;
        for (int y = 0; y < h; y++)
        {
            int row = y * w;
            for (int x = 0; x < w; x++)
            {
                int a = (int)((uint)buf[row + x] >> 24);
                if (a == 0) { continue; }
                opaque++;
                if (x < minX) { minX = x; }
                if (x > maxX) { maxX = x; }
                if (y < minY) { minY = y; }
                if (y > maxY) { maxY = y; }
            }
        }
        if (maxX < 0) { return null; }
        return new Result
        {
            CanvasW = w,
            CanvasH = h,
            X = minX,
            Y = minY,
            W = maxX - minX + 1,
            H = maxY - minY + 1,
            Opaque = opaque
        };
    }
}
'@ -ReferencedAssemblies System.Drawing

$rows = @()
$files = Get-ChildItem $SourceDir -Recurse -Filter *.png | Sort-Object Name

foreach ($file in $files) {
    $stem = [System.IO.Path]::GetFileNameWithoutExtension($file.Name)
    if (-not $Pivots.ContainsKey($stem)) {
        throw "no pivot recorded for part '$stem' - add it to `$Pivots with the README value"
    }
    $pivot = $Pivots[$stem]

    $bmp = New-Object System.Drawing.Bitmap($file.FullName)
    try {
        $crop = [AlphaCrop]::Measure($bmp)
        if ($null -eq $crop) {
            throw "part '$stem' is fully transparent - nothing to draw"
        }
        if ($crop.CanvasW -ne 1024 -or $crop.CanvasH -ne 1536) {
            throw ("part '{0}' is {1}x{2}, not the 1024x1536 master canvas the " +
                "README pivots are expressed in") -f $stem, $crop.CanvasW, $crop.CanvasH
        }

        $trimmed = $bmp.Clone((New-Object System.Drawing.Rectangle(
            $crop.X, $crop.Y, $crop.W, $crop.H)),
            [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $outPath = Join-Path $OutDir ($stem + '.png')
            $trimmed.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally { $trimmed.Dispose() }

        # World-unit math the builder needs, at 1920x1080 with
        # VIEW_HEIGHT_WORLD = 10.0: 1 px = 10/1080 world units at zoom 1.
        $unitsPerPx = 10.0 / 1080.0
        $centreX = $crop.X + ($crop.W / 2.0)
        $centreY = $crop.Y + ($crop.H / 2.0)

        $rows += [ordered]@{
            part           = $stem
            source         = $file.FullName.Substring((Join-Path $RepoRoot '').Length).Replace('\', '/')
            canvas         = @($crop.CanvasW, $crop.CanvasH)
            trim           = @($crop.X, $crop.Y, $crop.W, $crop.H)
            pivot          = @([int]$pivot[0], [int]$pivot[1])
            opaque_pixels  = [long]$crop.Opaque
            # Quad centre relative to the pivot, master-canvas pixels, y down.
            offset_px      = @(($centreX - $pivot[0]), ($centreY - $pivot[1]))
            # World units at 1920x1080, zoom 1: node scale for 1:1 artwork size.
            scale_units    = @([math]::Round($crop.W * $unitsPerPx, 10),
                               [math]::Round($crop.H * $unitsPerPx, 10))
        }
    } finally { $bmp.Dispose() }
}

$table = [ordered]@{
    schema_version = 1
    canvas         = @(1024, 1536)
    viewport       = @(1920, 1080)
    view_height_world = 10.0
    units_per_pixel = [math]::Round(10.0 / 1080.0, 10)
    note = ('Trimmed from the supplied 1024x1536 masters by tools/crop_rig_parts.ps1. ' +
        'pivot/offset_px/scale_units are the values anim_test_support reads; the atlas ' +
        'holds trimmed cells because 26 untrimmed canvases exceed 4096x4096.')
    parts = $rows
}

$json = ($table | ConvertTo-Json -Depth 6)
[System.IO.File]::WriteAllText($TablePath, ($json -replace "`r`n", "`n"),
    (New-Object System.Text.UTF8Encoding($false)))

$totalOpaque = 0
foreach ($row in $rows) { $totalOpaque += [long]$row['opaque_pixels'] }
Write-Host ("trimmed {0} parts, {1} opaque pixels, table -> {2}" -f $rows.Count,
    $totalOpaque, $TablePath)
