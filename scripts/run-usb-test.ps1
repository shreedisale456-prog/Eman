# One-command USB Direct launcher for eman (v1.0.0)
param([switch]$UseDebug)
$ErrorActionPreference = "Stop"

$AdbPath = "C:\Users\LENOVO\AppData\Local\Android\Sdk\platform-tools\adb.exe"
$ApkPath = if ($UseDebug) {
    "G:\eman\releases\v1.0.0\eman-android-v1.0.0-debug.apk"
} else {
    "G:\eman\releases\v1.0.0\eman-android-v1.0.0-release.apk"
}
$HostExe = "G:\eman\target\release\eman-host.exe"

if (-not (Test-Path $AdbPath)) {
    throw "adb.exe not found at $AdbPath"
}
if (-not (Test-Path $ApkPath)) {
    throw "APK not found at $ApkPath"
}
if (-not (Test-Path $HostExe)) {
    $HostExe = "G:\eman\target\debug\eman-host.exe"
    if (-not (Test-Path $HostExe)) {
        throw "eman-host.exe not found in G:\eman\target\release or debug"
    }
}

Write-Host "[1/4] Checking connected Android devices..."
$devices = & $AdbPath devices -l
Write-Host $devices
if ($devices -notmatch "\bdevice\b") {
    throw "No authorized Android device found. Plug in phone via USB with USB Debugging enabled."
}

Write-Host "[2/4] Installing $ApkPath..."
& $AdbPath install -r $ApkPath
if ($LASTEXITCODE -ne 0) { throw "adb install failed" }

Write-Host "[3/4] Forwarding tcp:7420 via adb reverse..."
& $AdbPath reverse tcp:7420 tcp:7420
if ($LASTEXITCODE -ne 0) { throw "adb reverse failed" }

Write-Host "[4/4] Starting eman-host.exe (TLS 1.3 + Tray + mDNS)..."
& $HostExe
