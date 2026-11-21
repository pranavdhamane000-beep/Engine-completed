param(
    [Parameter(Mandatory)]
    [string]$Runner,

    [Parameter(Mandatory)]
    [string]$OutputDirectory,

    [string]$Ffprobe = "ffprobe",

    [string]$ExpectedAdapter = "NVIDIA GeForce RTX 3050 A"
)

& "$PSScriptRoot/benchmark_scene.ps1" -Scene test_e @PSBoundParameters
