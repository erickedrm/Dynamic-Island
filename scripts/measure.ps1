param(
    [string]$ProcessName = "dynamic-island",
    [int]$Seconds = 60
)

$ErrorActionPreference = "Stop"
$logicalCores = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors

function Get-ProcessTreeIds([string]$rootName) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $roots = $all | Where-Object { $_.Name -ieq "$rootName.exe" -or $_.Name -ieq $rootName }
    if (-not $roots) { return @() }

    $ids = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    foreach ($r in $roots) {
        if ($ids.Add([int]$r.ProcessId)) { $queue.Enqueue([int]$r.ProcessId) }
    }

    while ($queue.Count -gt 0) {
        $pidCur = $queue.Dequeue()
        foreach ($child in ($all | Where-Object { [int]$_.ParentProcessId -eq $pidCur })) {
            if ($ids.Add([int]$child.ProcessId)) { $queue.Enqueue([int]$child.ProcessId) }
        }
    }
    return @($ids)
}

function Get-PrivateWorkingSetMb([int[]]$pids) {
    if (-not $pids -or $pids.Count -eq 0) { return 0.0 }
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -ErrorAction SilentlyContinue
    $sumBytes = 0.0
    if ($perf) {
        foreach ($row in $perf) {
            if ($pids -contains [int]$row.IDProcess) {
                $sumBytes += [double]$row.WorkingSetPrivate
            }
        }
    }
    if ($sumBytes -le 0) {
        foreach ($p in (Get-Process -Id $pids -ErrorAction SilentlyContinue)) {
            $sumBytes += [double]$p.WorkingSet64
        }
    }
    return [math]::Round($sumBytes / 1MB, 2)
}

function Get-TotalCpuSeconds([int[]]$pids) {
    $sum = 0.0
    foreach ($p in (Get-Process -Id $pids -ErrorAction SilentlyContinue)) {
        $sum += $p.TotalProcessorTime.TotalSeconds
    }
    return $sum
}

$initialPids = Get-ProcessTreeIds $ProcessName
if ($initialPids.Count -eq 0) {
    Write-Error "No se encontro ningun proceso activo llamado '$ProcessName.exe'."
    exit 1
}

Write-Host "Midiendo '$ProcessName' (+ WebView2 hijos) durante $Seconds s ($logicalCores hilos logicos)..."

$ramSamples = @()
$cpuSamples = @()
$prevCpu = Get-TotalCpuSeconds $initialPids
$prevTime = Get-Date

for ($i = 1; $i -le $Seconds; $i++) {
    Start-Sleep -Seconds 1
    $pids = Get-ProcessTreeIds $ProcessName
    if ($pids.Count -eq 0) {
        Write-Warning "El proceso termino en el segundo $i."
        break
    }

    $ramMb = Get-PrivateWorkingSetMb $pids
    $now = Get-Date
    $curCpu = Get-TotalCpuSeconds $pids
    $elapsed = ($now - $prevTime).TotalSeconds
    $cpuPct = if ($elapsed -gt 0) {
        [math]::Max(0.0, (($curCpu - $prevCpu) / ($elapsed * $logicalCores)) * 100.0)
    } else { 0.0 }

    $ramSamples += $ramMb
    $cpuSamples += [math]::Round($cpuPct, 2)
    $prevCpu = $curCpu
    $prevTime = $now
}

if ($ramSamples.Count -eq 0) { exit 1 }

$ramStats = $ramSamples | Measure-Object -Minimum -Maximum -Average
$cpuStats = $cpuSamples | Measure-Object -Minimum -Maximum -Average

Write-Host ""
Write-Host "=== Resultados ($($ramSamples.Count) muestras) ==="
[PSCustomObject]@{
    ProcesosActuales = (Get-ProcessTreeIds $ProcessName).Count
    RAM_Min_MB       = [math]::Round($ramStats.Minimum, 2)
    RAM_Prom_MB      = [math]::Round($ramStats.Average, 2)
    RAM_Max_MB       = [math]::Round($ramStats.Maximum, 2)
    CPU_Prom_Pct     = [math]::Round($cpuStats.Average, 2)
    CPU_Max_Pct      = [math]::Round($cpuStats.Maximum, 2)
    Meta_RAM_OK      = ($ramStats.Average -le 80)
    Meta_CPU_OK      = ($cpuStats.Average -le 0.25)
} | Format-Table -AutoSize
