[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
function Read-Source([string]$Path) {
    Get-Content -LiteralPath (Join-Path $root $Path) -Raw
}
foreach ($path in @('windows/conduit-tauri', '.github/workflows/tauri-preview.yml', 'windows/conduit-rune', '.github/workflows/rune-preview.yml')) {
    if (Test-Path -LiteralPath (Join-Path $root $path)) {
        throw "Retired frontend remains in source: $path"
    }
}
$workflow = Read-Source '.github/workflows/build.yml'
if ($workflow -match 'setup-bun|bun run|conduit-tauri|NovaExecutable|RuneExecutable|conduit-rune') {
    throw 'Windows build must not install or build retired frontends'
}
if ($workflow -notmatch 'test-native-only-desktop.ps1' -or $workflow -notmatch 'DesktopExecutable') {
    throw 'Native desktop packaging and regression gate are required'
}
$packager = Read-Source 'scripts/package-windows.ps1'
if ($packager -match '\$NovaExecutable|\$RuneExecutable' -or $packager -notmatch '\[Parameter\(Mandatory\)\]\s*\[string\]\$DesktopExecutable') {
    throw 'Packager must require DesktopExecutable and have no retired frontend inputs'
}
$desktop = Read-Source 'windows/conduit-desktop/src/main.rs'
$bridge = Read-Source 'windows/conduit-desktop/src/bridge.rs'
$tray = Read-Source 'windows/conduit-daemon/src/tray.rs'
$shareHost = Read-Source 'windows/conduit-share-target/src/main.rs'
$send = (Read-Source 'windows/conduit-daemon/src/bin/conduit-send.rs') -split '#\[cfg\(test\)\]', 2
foreach ($source in @($bridge, $tray, $shareHost, $send[0])) {
    if ($source -match 'open_nova_ui|conduit-nova\.exe|conduit-tauri-preview\.exe|conduit-rune\.exe') {
        throw 'A runtime launcher still selects a retired frontend'
    }
}
if ($desktop -match 'open_nova_ui|open_legacy_ui|fn stat\(') {
    throw 'Desktop must not expose alternative desktop buttons or dashboard statistic cards'
}
if ($shareHost -notmatch 'ActivationKind::ShareTarget' -or
    $shareHost -notmatch 'GetStorageItemsAsync' -or
    $shareHost -notmatch 'conduit-send.exe') {
    throw 'The native Rust share host must activate, receive StorageItems and send through conduit-send'
}
if (Test-Path (Join-Path $root 'windows/conduit-ui/Conduit.csproj')) {
    throw 'The retired WinUI compatibility project remains in source'
}
$installer = Read-Source 'windows/conduit-daemon/tools/install-windows.ps1'
if ($installer -match '\$novaExe|\$runeExe|DefaultDesktop\s*=.*(Nova|Rune)') {
    throw 'Installer still advertises a retired desktop'
}
if ($installer -notmatch "'conduit-share-target\.exe'" -or
    $installer -notmatch "'Conduit\.ShareTarget\.msix'" -or
    $installer -notmatch "'data'") {
    throw 'The install allowlist must preserve native runtime and user data while excluding WinUI payload'
}
Write-Output 'NATIVE_SOURCE_CHECK_PASSED: Direct2D desktop, Rust Share Target, no retired frontends, persisted data preserved'
