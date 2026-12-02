param(
    [string]$HostExe = ""
)

$ErrorActionPreference = "Stop"

$AnnaRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($HostExe)) {
    $HostExe = Join-Path $AnnaRoot "target\x86_64-pc-windows-msvc\release\anna-chrome-host.exe"
}
$HostExe = (Resolve-Path $HostExe).Path

$ExtensionDir = Join-Path $AnnaRoot ".build\chrome-extension"
New-Item -ItemType Directory -Force -Path $ExtensionDir | Out-Null

Copy-Item (Join-Path $AnnaRoot "Chrome\manifest.json") $ExtensionDir -Force
Copy-Item (Join-Path $AnnaRoot "Chrome\background.js") $ExtensionDir -Force

$Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$PickerContent = Get-Content (Join-Path $AnnaRoot "Safari\picker.js") -Raw
$PickerContent = $PickerContent -replace "browser\.runtime", "chrome.runtime"
[System.IO.File]::WriteAllText((Join-Path $ExtensionDir "picker.js"), $PickerContent, $Utf8NoBom)

$ManifestJson = Get-Content (Join-Path $ExtensionDir "manifest.json") -Raw | ConvertFrom-Json
$KeyBytes = [Convert]::FromBase64String($ManifestJson.key)
$Sha256 = [System.Security.Cryptography.SHA256]::Create()
$HashBytes = $Sha256.ComputeHash($KeyBytes)
$Hex = ([BitConverter]::ToString($HashBytes) -replace "-", "").ToLower().Substring(0, 32)
$ExtId = -join ($Hex.ToCharArray() | ForEach-Object {
    $Idx = "0123456789abcdef".IndexOf($_)
    "abcdefghijklmnop"[$Idx]
})

$HostName = "com.r13v.anna.chrome"
$ConfigDir = Join-Path $env:LOCALAPPDATA "Anna\ChromeNativeMessaging"
New-Item -ItemType Directory -Force -Path $ConfigDir | Out-Null
$HostManifestPath = Join-Path $ConfigDir "$HostName.json"

$CwsExtId = "ebljpjpjbodhhiecphcbddfcoaddlhjj"
$HostManifest = @{
    name = $HostName
    description = "Anna Chrome companion"
    path = $HostExe
    type = "stdio"
    allowed_origins = @(
        "chrome-extension://$ExtId/",
        "chrome-extension://$CwsExtId/"
    )
} | ConvertTo-Json -Depth 4
[System.IO.File]::WriteAllText($HostManifestPath, "$HostManifest`n", $Utf8NoBom)

foreach ($BrowserPath in @(
    "HKCU:\Software\Google\Chrome\NativeMessagingHosts\$HostName",
    "HKCU:\Software\Microsoft\Edge\NativeMessagingHosts\$HostName"
)) {
    New-Item -Path $BrowserPath -Force | Out-Null
    Set-ItemProperty -Path $BrowserPath -Name "(Default)" -Value $HostManifestPath
}

Write-Host "Chrome extension ID: $ExtId"
Write-Host "Load unpacked: $ExtensionDir"
