param(
    [string]$AnnaDir = "$env:USERPROFILE\Anna"
)

$ErrorActionPreference = "Stop"

$drv = "$env:USERPROFILE\AppData\Local\Programs\Cua\cua-driver\bin\cua-driver.exe"
$session = "anna-" + [guid]::NewGuid().ToString("N").Substring(0, 8)

function Call-Cua([string]$Tool, [hashtable]$Payload) {
    $Payload["session"] = $session
    $json = $Payload | ConvertTo-Json -Compress -Depth 6
    $out = $json | & $drv call $Tool 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) {
        throw "cua-driver $Tool failed ($LASTEXITCODE): $out"
    }
    return ($out | ConvertFrom-Json)
}

Write-Host "=== 0. Wait for cua-driver ($session) ==="
$ready = $false
for ($i = 1; $i -le 30; $i++) {
    try {
        $w = Call-Cua "list_windows" @{}
        if ($null -ne $w.windows -and $w.windows.Count -gt 0) { $ready = $true; break }
    } catch {
        if ($i -eq 1 -or $i -eq 4) {
            & $drv autostart kick | Out-Null
        }
    }
    Start-Sleep -Seconds 3
}
if (-not $ready) { throw "cua-driver daemon did not become ready" }
Start-Sleep -Seconds 5

function Launch-App([string]$Path, [string]$ProcName) {
    Unblock-File -Path $Path -ErrorAction SilentlyContinue
    $before = @(Get-Process -Name $ProcName -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
    $taskName = "AnnaVerify_" + [guid]::NewGuid().ToString("N").Substring(0, 8)
    & schtasks.exe /create /tn $taskName /tr "`"$Path`"" /sc ONCE /st 00:00 /it /f | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "schtasks /create failed for $Path ($LASTEXITCODE)"
    }
    try {
        & schtasks.exe /run /tn $taskName | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "schtasks /run failed for $Path ($LASTEXITCODE)"
        }
        for ($i = 1; $i -le 60; $i++) {
            $proc = Get-Process -Name $ProcName -ErrorAction SilentlyContinue |
                Where-Object { $before -notcontains $_.Id } |
                Select-Object -First 1
            if ($null -ne $proc) {
                return @{ pid = [int]$proc.Id }
            }
            Start-Sleep -Milliseconds 500
        }
        throw "Process $ProcName ($Path) did not start within 30s"
    } finally {
        & schtasks.exe /delete /tn $taskName /f 2>$null | Out-Null
    }
}

Write-Host "=== 1. Clean state & verify CLI --help ==="
Stop-Process -Name Anna, charmap -Force -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue "$env:LOCALAPPDATA\Anna"
$helpOut = (& "$AnnaDir\bin\anna.exe" --help 2>&1 | Out-String).Trim()
Write-Host "CLI --help: $helpOut"
if ($helpOut -notlike "*Usage: anna get <export-id>*") {
    throw "Unexpected --help output: $helpOut"
}

Write-Host "=== 2. Launch Anna.exe and inspect Review window ==="
$launch = Launch-App "$AnnaDir\Anna.exe" "Anna"
$annaPid = [int]$launch.pid
Write-Host "Anna pid=$annaPid"

$winId = $null
for ($i = 1; $i -le 20; $i++) {
    $lw = Call-Cua "list_windows" @{ pid = $annaPid }
    $win = $lw.windows | Where-Object { $_.title -eq "Anna" } | Select-Object -First 1
    if ($null -ne $win) { $winId = [int]$win.window_id; break }
    Start-Sleep -Milliseconds 500
}
if ($null -eq $winId) { throw "Anna Review window did not appear" }
Write-Host "Review window_id=$winId"
Start-Sleep -Seconds 2
Call-Cua "get_window_state" @{ pid = $annaPid; window_id = $winId; include_screenshot = $false } | Out-Null

$emptyState = Call-Cua "get_window_state" @{
    pid = $annaPid
    window_id = $winId
    screenshot_out_file = "$AnnaDir\review-empty.png"
}
Write-Host "Review tree (empty):"
Write-Host $emptyState.tree_markdown
if ($emptyState.tree_markdown -notlike "*Select Area*") {
    throw "Select Area button missing from Review window"
}
Write-Host "Review window verified"

Write-Host "=== 3. Verify single-instance ==="
$dupTask = "AnnaVerifyDup_" + [guid]::NewGuid().ToString("N").Substring(0, 8)
& schtasks.exe /create /tn $dupTask /tr "`"$AnnaDir\Anna.exe`"" /sc ONCE /st 00:00 /it /f 2>$null | Out-Null
& schtasks.exe /run /tn $dupTask 2>$null | Out-Null
Start-Sleep -Seconds 2
$count = 0
for ($i = 1; $i -le 20; $i++) {
    $procs = @(Get-Process -Name Anna -ErrorAction SilentlyContinue)
    $count = $procs.Count
    if ($count -eq 1) { break }
    Start-Sleep -Milliseconds 500
}
& schtasks.exe /delete /tn $dupTask /f 2>$null | Out-Null
Write-Host "Anna process count: $count"
if ($count -ne 1) {
    throw "Expected single Anna instance, found $count"
}

Write-Host "=== 4. Launch charmap.exe, click Select Element in Review, capture element, add note ==="
$target = Launch-App "C:\Windows\System32\charmap.exe" "charmap"
$targetPid = [int]$target.pid
$targetWinId = $null
for ($i = 1; $i -le 20; $i++) {
    $lw = Call-Cua "list_windows" @{ pid = $targetPid }
    $win = $lw.windows | Select-Object -First 1
    if ($null -ne $win) { $targetWinId = [int]$win.window_id; break }
    Start-Sleep -Milliseconds 500
}
if ($null -eq $targetWinId) { throw "Target window (charmap) did not appear" }
Start-Sleep -Seconds 1

$targetState = Call-Cua "get_window_state" @{
    pid = $targetPid
    window_id = $targetWinId
    include_screenshot = $false
}
$bx = if ($null -ne $targetState.window.bounds.x) { [int]$targetState.window.bounds.x } else { 200 }
$by = if ($null -ne $targetState.window.bounds.y) { [int]$targetState.window.bounds.y } else { 200 }
$clickX = $bx + 120
$clickY = $by + 120
Write-Host "Target window_id=$targetWinId (pid=$targetPid), clicking ($clickX, $clickY)"

# Trigger native element picker via Select Element button in Review window.
$preSelect = Call-Cua "get_window_state" @{ pid = $annaPid; window_id = $winId; include_screenshot = $false }
$selMatch = [regex]::Match($preSelect.tree_markdown, '\[(\d+)\][^\r\n]*Select Element')
if ($selMatch.Success) {
    $selToken = "$($preSelect.snapshot_id):$($selMatch.Groups[1].Value)"
    Call-Cua "click" @{ pid = $annaPid; window_id = $winId; element_token = $selToken } | Out-Null
} else {
    $winW = if ($null -ne $preSelect.window.bounds.width) { [int]$preSelect.window.bounds.width } else { 820 }
    Call-Cua "click" @{ pid = $annaPid; window_id = $winId; x = ($winW - 460); y = 55 } | Out-Null
}
Start-Sleep -Seconds 1
Call-Cua "click" @{ scope = "desktop"; x = $clickX; y = $clickY } | Out-Null
Start-Sleep -Seconds 1

$commentWinId = $null
for ($i = 1; $i -le 10; $i++) {
    $lw = Call-Cua "list_windows" @{ pid = $annaPid }
    $win = $lw.windows | Where-Object { $_.title -like "*Add Note*" } | Select-Object -First 1
    if ($null -ne $win) { $commentWinId = [int]$win.window_id; break }
    Start-Sleep -Milliseconds 500
}
if ($null -eq $commentWinId) {
    throw "Anna CommentPanel did not appear after element click"
}
Write-Host "CommentPanel window_id=$commentWinId"

Call-Cua "get_window_state" @{
    pid = $annaPid
    window_id = $commentWinId
    screenshot_out_file = "$AnnaDir\comment-panel.png"
} | Out-Null

Call-Cua "type_text" @{
    pid = $annaPid
    window_id = $commentWinId
    text = "Windows VM native capture check"
} | Out-Null
Start-Sleep -Milliseconds 400
Call-Cua "key" @{
    pid = $annaPid
    window_id = $commentWinId
    key = "enter"
} | Out-Null
Start-Sleep -Seconds 1

Write-Host "=== 5. Verify Review window with note & Copy for Agent ==="
$reviewState = Call-Cua "get_window_state" @{
    pid = $annaPid
    window_id = $winId
    screenshot_out_file = "$AnnaDir\review-with-note.png"
}
$match = [regex]::Match($reviewState.tree_markdown, '\[(\d+)\][^\r\n]*Copy for Agent')
if ($match.Success) {
    $token = "$($reviewState.snapshot_id):$($match.Groups[1].Value)"
    Call-Cua "click" @{ pid = $annaPid; window_id = $winId; element_token = $token } | Out-Null
} else {
    $winW = if ($null -ne $reviewState.window.bounds.width) { [int]$reviewState.window.bounds.width } else { 820 }
    Call-Cua "click" @{ pid = $annaPid; window_id = $winId; x = ($winW - 90); y = 55 } | Out-Null
}
Start-Sleep -Seconds 1

Write-Host "=== 6. Verify anna.exe get 1 ==="
$exportMd = (& "$AnnaDir\bin\anna.exe" get 1 2>&1 | Out-String)
Write-Host $exportMd
if ($exportMd -notlike "*Windows VM native capture check*") {
    throw "Export markdown missing note text"
}
if ($exportMd -notlike "*1.png*") {
    throw "Export markdown missing 1.png path"
}
if (-not (Test-Path "$env:LOCALAPPDATA\Anna\Exports\1\1.png")) {
    throw "Annotated PNG not found at $env:LOCALAPPDATA\Anna\Exports\1\1.png"
}

Stop-Process -Name Anna, charmap -Force -ErrorAction SilentlyContinue
Write-Host "ALL WINDOWS VM CHECKS PASSED"
