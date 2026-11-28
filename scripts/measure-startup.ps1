# Measures SweetPad's time from process start to the first painted frame.
# Runs target\release\sweetpad.exe --measure-startup --exit-after-first-frame 10 times
# after one warm-up run on a fresh temporary data directory. Exits 1 if median >= 300 ms.

param(
    [string]$Exe = "target\release\sweetpad.exe",
    [int]$Runs = 10,
    [int]$TargetMs = 300
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $Exe)) {
    Write-Error "Release binary not found at $Exe. Run 'make build' first."
    exit 1
}

$ExePath = (Resolve-Path $Exe).Path
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("sweetpad-bench-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TempDir | Out-Null
$LogPath = Join-Path $TempDir "logs\sweetpad.log"

function Invoke-OneRun {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $ExePath -ArgumentList @("--data-dir", $TempDir, "--measure-startup", "--exit-after-first-frame") -Wait -PassThru
    $sw.Stop()
    if ($p.ExitCode -ne 0) {
        throw "SweetPad exited with code $($p.ExitCode)"
    }
    $lines = Get-Content $LogPath -ErrorAction Stop
    $matchLine = $lines | Select-String -Pattern "startup_ms=(\d+)" | Select-Object -Last 1
    if (-not $matchLine) {
        throw "No startup_ms entry found in $LogPath"
    }
    return @{
        StartupMs = [int]$matchLine.Matches[0].Groups[1].Value
        WallMs    = [int]$sw.ElapsedMilliseconds
    }
}

try {
    # Warm-up run
    Invoke-OneRun | Out-Null

    $StartupTimes = @()
    $WallTimes = @()

    for ($i = 1; $i -le $Runs; $i++) {
        $res = Invoke-OneRun
        $StartupTimes += $res.StartupMs
        $WallTimes += $res.WallMs
        Write-Host ("Run {0,2}: startup_ms={1,3} ms  (wall={2,3} ms)" -f $i, $res.StartupMs, $res.WallMs)
    }

    $Sorted = $StartupTimes | Sort-Object
    $WallSorted = $WallTimes | Sort-Object
    $Mid = [int]($Runs / 2)
    if ($Runs % 2 -eq 0) {
        $Median = [int](($Sorted[$Mid - 1] + $Sorted[$Mid]) / 2)
        $WallMedian = [int](($WallSorted[$Mid - 1] + $WallSorted[$Mid]) / 2)
    } else {
        $Median = $Sorted[$Mid]
        $WallMedian = $WallSorted[$Mid]
    }
    $Min = $Sorted[0]
    $Max = $Sorted[$Runs - 1]

    Write-Host ""
    Write-Host ("startup_ms: median={0} ms, min={1} ms, max={2} ms (target < {3} ms)" -f $Median, $Min, $Max, $TargetMs)
    Write-Host ("wall_ms:    median={0} ms" -f $WallMedian)

    if ($Median -ge $TargetMs) {
        Write-Error "Startup median ($Median ms) exceeded target (< $TargetMs ms)"
        exit 1
    }
} finally {
    Remove-Item -Recurse -Force $TempDir -ErrorAction SilentlyContinue
}
