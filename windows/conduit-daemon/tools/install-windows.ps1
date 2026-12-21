[CmdletBinding()]
param(
    [string]$SourceDir = (Join-Path $PSScriptRoot '..\..\..\target\release'),
    [string]$InstallDir,
    [switch]$NoStart
)

$ErrorActionPreference = 'Stop'

function Invoke-WindowsPowerShell([string]$Script) {
    $exe = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw "Windows PowerShell is required for Appx registration: $exe"
    }
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($Script))
    $output = & $exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $encoded 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "Windows PowerShell command failed ($LASTEXITCODE): $($output -join [Environment]::NewLine)"
    }
    return @($output)
}

function Get-CertificateThumbprint([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $null }
    $certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($Path)
    try { return $certificate.Thumbprint } finally { $certificate.Dispose() }
}

function Get-ShareTargetMsixVersion([string]$Path) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        $entry = $archive.GetEntry('AppxManifest.xml')
        if (-not $entry) { throw "Share Target package is missing AppxManifest.xml: $Path" }
        $reader = [IO.StreamReader]::new($entry.Open())
        try { [xml]$manifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($manifest.Package.Identity.Name -ne 'Conduit.Desktop.ShareTarget') {
            throw "Unexpected Share Target package identity: $($manifest.Package.Identity.Name)"
        }
        return [version]$manifest.Package.Identity.Version
    }
    finally { $archive.Dispose() }
}

$source = (Resolve-Path $SourceDir).Path
$localAppData = [Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)
$appData = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if ([string]::IsNullOrWhiteSpace($localAppData) -or [string]::IsNullOrWhiteSpace($appData)) {
    throw 'Windows Known Folder lookup for AppData failed'
}
$installDir = if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    Join-Path $localAppData 'Programs\Conduit'
} else {
    [IO.Path]::GetFullPath($InstallDir)
}
$programs = Join-Path $appData 'Microsoft\Windows\Start Menu\Programs'
$shortcut = Join-Path $programs 'Conduit.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$aumidKey = 'HKCU:\Software\Classes\AppUserModelId\Conduit.Desktop'
$explorerVerbKey = 'Registry::HKEY_CURRENT_USER\Software\Classes\*\shell\Conduit.SendToPhone'

$required = @('conduit-desktop.exe', 'conduit-daemon.exe', 'conduit-send.exe', 'conduit-share-target.exe')
foreach ($name in $required) {
    if (-not (Test-Path (Join-Path $source $name))) {
        throw "Missing $name in $source"
    }
}

$assetDir = Join-Path $PSScriptRoot '..\assets'
$requiredIconAssets = @('conduit-icon.ico', 'conduit-icon.png', 'conduit-icon-light.ico', 'conduit-icon-light.png', 'conduit-icon-dark.ico', 'conduit-icon-dark.png')
$optionalIconAssets = @('conduit-explorer-light.ico', 'conduit-explorer-dark.ico')
foreach ($name in $requiredIconAssets) {
    if (-not (Test-Path (Join-Path $assetDir $name))) {
        throw "Missing icon asset $name"
    }
}

# Preserve the user's current Start-at-sign-in choice. Installation updates the executable path
# only when the option was already enabled; it never silently opts the user in.
$hadAutostart = $null -ne (Get-ItemProperty -Path $runKey -Name Conduit -ErrorAction SilentlyContinue).Conduit
$hadExplorerIntegration = Test-Path -LiteralPath $explorerVerbKey

$running = @(Get-Process conduit-daemon, Conduit, conduit-share-target, conduit-nova, conduit-tauri-preview, conduit-rune, conduit-desktop -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    # Stop-Process requests termination but the executable image can stay mapped for a short
    # moment. Wait for actual process exit before replacing binaries so an update never races the
    # final file-handle release on a busy desktop.
    $running | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue
    $stuck = @($running | Where-Object { -not $_.HasExited })
    if ($stuck.Count -gt 0) {
        throw "Conduit processes did not exit before update: $($stuck.Id -join ', ')"
    }
}
New-Item -ItemType Directory -Force -Path $installDir, $programs | Out-Null

function Remove-StaleEntry([IO.FileSystemInfo]$Entry) {
    $isReparse = ($Entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0
    if ($isReparse) {
        # Scoop marks junctions read-only (+R /L). Strip the link attribute and unlink only
        # the reparse point itself so we never recurse into persisted data or fail with Access Denied.
        & attrib.exe -R /L $Entry.FullName 2>$null | Out-Null
        if ($Entry.PSIsContainer) {
            [IO.Directory]::Delete($Entry.FullName, $false)
        } else {
            [IO.File]::Delete($Entry.FullName)
        }
        return
    }
    Remove-Item -LiteralPath $Entry.FullName -Recurse -Force -ErrorAction SilentlyContinue
}

# Remove the old self-contained WinUI/.NET/WebView payload while preserving Conduit's data,
# Scoop metadata, and installer support directories. This is an allowlist because old language
# folders and framework DLLs have no stable name to enumerate safely.
$runtimeKeep = @(
    'data', 'tools', 'assets', 'README.md',
    'scoop-install.json', 'scoop-manifest.json', 'install.json', 'manifest.json',
    'conduit-desktop.exe', 'conduit-daemon.exe', 'conduit-send.exe', 'conduit-share-target.exe',
    'Conduit.ShareTarget.msix', 'Conduit.ShareTarget.cer'
)
foreach ($entry in @(Get-ChildItem -LiteralPath $installDir -Force)) {
    if ($runtimeKeep -ccontains $entry.Name) { continue }
    try { Remove-StaleEntry $entry } catch { }
}
# If Scoop ever moved an existing read-only `data` junction to `data.original` in a sibling
# version directory, `scoop cleanup` cannot remove it because Scoop only unlinks names listed
# in `persist`. Unlink any stale `data.original` reparse points across sibling Scoop versions.
$scoopAppRoot = Split-Path -Path $installDir -Parent
if ($scoopAppRoot -and ([IO.Path]::GetFileName($scoopAppRoot) -ieq 'conduit') -and
    ([IO.Path]::GetFileName((Split-Path -Path $scoopAppRoot -Parent)) -ieq 'apps')) {
    foreach ($verDir in @(Get-ChildItem -LiteralPath $scoopAppRoot -Directory -Force -ErrorAction SilentlyContinue)) {
        if ($verDir.Name -ieq 'current') { continue }
        $staleBackup = Join-Path $verDir.FullName 'data.original'
        if (Test-Path -LiteralPath $staleBackup) {
            $staleItem = Get-Item -LiteralPath $staleBackup -Force -ErrorAction SilentlyContinue
            if ($staleItem -and (($staleItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)) {
                try { Remove-StaleEntry $staleItem } catch { }
            }
        }
    }
}
foreach ($entry in @(Get-ChildItem -LiteralPath $source -Force)) {
    if ($entry.Name -eq 'data') { continue }
    $to = Join-Path $installDir $entry.Name
    if ([string]::Equals($entry.FullName, $to, [StringComparison]::OrdinalIgnoreCase)) { continue }
    if ($entry.PSIsContainer) {
        Copy-Item -LiteralPath $entry.FullName -Destination $installDir -Recurse -Force
    } else {
        Copy-Item -LiteralPath $entry.FullName -Destination $to -Force
    }
}
Remove-Item (Join-Path $installDir 'conduit-control.exe') -Force -ErrorAction SilentlyContinue
foreach ($name in @($requiredIconAssets + $optionalIconAssets)) {
    $candidate = Join-Path $assetDir $name
    if (-not (Test-Path $candidate)) { continue }
    $from = (Resolve-Path (Join-Path $assetDir $name)).Path
    $to = Join-Path $installDir $name
    if (-not [string]::Equals($from, $to, [StringComparison]::OrdinalIgnoreCase)) {
        Copy-Item -Force $from $to
    }
}

# Windows Share targets require package identity even though Conduit's binaries stay managed by
# Scoop/the existing installer. The identity-only sparse package is signed in CI with a short-lived
# build certificate. Appx deployment on current Windows builds checks the Local Machine trust store,
# so first registration temporarily adds that public leaf to TrustedPeople, registers the package,
# then removes it immediately. No signing certificate remains trusted after installation.
#
# The sparse identity must track the Share Target manifest version as well as the executable.
# Previously any registered version caused registration to be skipped, which could leave an old
# shell registration pointing at a removed host.
# Update in place only when the registered identity is older. Keep the stable `current` path.
$sharePackageName = 'Conduit.Desktop.ShareTarget'
$sharePackage = Join-Path $installDir 'Conduit.ShareTarget.msix'
$shareCertificate = Join-Path $installDir 'Conduit.ShareTarget.cer'
$shareTargetRegistered = $false
$shareExpectedVersion = if (Test-Path -LiteralPath $sharePackage -PathType Leaf) {
    Get-ShareTargetMsixVersion $sharePackage
} else { $null }
$shareRegistrationProbe = @"
`$ErrorActionPreference = 'Stop'
Import-Module (Join-Path `$env:SystemRoot 'System32\WindowsPowerShell\v1.0\Modules\Appx\Appx.psd1') -ErrorAction Stop
`$installed = Get-AppxPackage -Name '$sharePackageName' -ErrorAction SilentlyContinue
if (`$installed) { 'CONDUIT_SHARE_TARGET_VERSION=' + `$installed.Version.ToString() }
"@
$shareProbeOutput = @(Invoke-WindowsPowerShell $shareRegistrationProbe)
$shareVersionMatch = [regex]::Match(($shareProbeOutput -join "`n"), 'CONDUIT_SHARE_TARGET_VERSION=(\d+\.\d+\.\d+\.\d+)')
$shareRegisteredVersion = if ($shareVersionMatch.Success) { [version]$shareVersionMatch.Groups[1].Value } else { $null }
$shareTargetRegistered = $null -ne $shareRegisteredVersion
$shareTargetNeedsUpdate = $shareExpectedVersion -and
    (-not $shareTargetRegistered -or $shareRegisteredVersion -lt $shareExpectedVersion)

if ($shareTargetNeedsUpdate -and -not (Test-Path -LiteralPath $shareCertificate -PathType Leaf)) {
    throw "Cannot update Conduit Share Target ${shareExpectedVersion}: signing certificate missing from $installDir"
}
if ($shareTargetNeedsUpdate -and [Environment]::OSVersion.Version.Build -lt 19041) {
    throw "Conduit Share Target $shareExpectedVersion requires Windows build 19041 or newer."
}

if ($shareTargetNeedsUpdate -and
    (Test-Path -LiteralPath $sharePackage -PathType Leaf) -and
    (Test-Path -LiteralPath $shareCertificate -PathType Leaf)) {
    $packageLiteral = "'" + $sharePackage.Replace("'", "''") + "'"
    $locationLiteral = "'" + $installDir.Replace("'", "''") + "'"
    $certificateLiteral = "'" + $shareCertificate.Replace("'", "''") + "'"
    $temporaryThumbprint = Get-CertificateThumbprint $shareCertificate
    if ([string]::IsNullOrWhiteSpace($temporaryThumbprint)) {
        throw "Could not inspect Share Target signing certificate: $shareCertificate"
    }
    $registerScript = @"
`$ErrorActionPreference = 'Stop'
Import-Module (Join-Path `$env:SystemRoot 'System32\WindowsPowerShell\v1.0\Modules\Appx\Appx.psd1') -ErrorAction Stop
`$wasTrusted = Test-Path -LiteralPath 'Cert:\LocalMachine\TrustedPeople\$temporaryThumbprint'
`$addedTrust = `$false
try {
    if (-not `$wasTrusted) {
        & certutil.exe -f -addstore TrustedPeople $certificateLiteral | Out-Null
        if (`$LASTEXITCODE -ne 0) { throw 'Could not temporarily trust Conduit Share Target signer' }
        `$addedTrust = `$true
    }
    Add-AppxPackage -Path $packageLiteral -ExternalLocation $locationLiteral -ForceApplicationShutdown -ErrorAction Stop
    `$registered = Get-AppxPackage -Name '$sharePackageName' -ErrorAction Stop
    if (-not `$registered -or `$registered.Version -ne [version]'$shareExpectedVersion') {
        throw 'Conduit Share Target did not register the matching XAML version'
    }
}
finally {
    if (`$addedTrust) {
        & certutil.exe -delstore TrustedPeople '$temporaryThumbprint' | Out-Null
    }
}
"@
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        Invoke-WindowsPowerShell $registerScript | Out-Null
    } else {
        Write-Host 'Conduit requires administrator approval to update its Share Target package identity.'
        $encodedRegistration = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($registerScript))
        $ps5 = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
        $elevated = Start-Process -FilePath $ps5 -Verb RunAs -PassThru -Wait -ArgumentList @(
            '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $encodedRegistration)
        if ($elevated.ExitCode -ne 0) {
            throw "Conduit Share Target registration failed (exit $($elevated.ExitCode))"
        }
    }
    $shareProbeOutput = @(Invoke-WindowsPowerShell $shareRegistrationProbe)
    if (($shareProbeOutput -join "`n") -notmatch "CONDUIT_SHARE_TARGET_VERSION=$([regex]::Escape($shareExpectedVersion.ToString()))") {
        throw "Share Target version mismatch after installation (expected $shareExpectedVersion)"
    }
    $shareTargetRegistered = $true
}

$shortcutSource = @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

[ComImport]
[Guid("00021401-0000-0000-C000-000000000046")]
internal class ShellLinkClass { }

[ComImport]
[Guid("000214F9-0000-0000-C000-000000000046")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IShellLinkW {
    void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int cch, IntPtr findData, uint flags);
    void GetIDList(out IntPtr pidl);
    void SetIDList(IntPtr pidl);
    void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder name, int cch);
    void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string name);
    void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder dir, int cch);
    void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string dir);
    void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder args, int cch);
    void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string args);
    void GetHotkey(out short hotkey);
    void SetHotkey(short hotkey);
    void GetShowCmd(out int showCmd);
    void SetShowCmd(int showCmd);
    void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder iconPath, int cch, out int iconIndex);
    void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string iconPath, int iconIndex);
    void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path, uint reserved);
    void Resolve(IntPtr hwnd, uint flags);
    void SetPath([MarshalAs(UnmanagedType.LPWStr)] string file);
}

[StructLayout(LayoutKind.Sequential, Pack = 4)]
internal struct PROPERTYKEY {
    public Guid fmtid;
    public uint pid;
    public PROPERTYKEY(Guid fmtid, uint pid) { this.fmtid = fmtid; this.pid = pid; }
}

[StructLayout(LayoutKind.Explicit)]
internal struct PROPVARIANT {
    [FieldOffset(0)] public ushort vt;
    [FieldOffset(8)] public IntPtr pointerValue;
}

[ComImport]
[Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IPropertyStore {
    [PreserveSig] int GetCount(out uint count);
    [PreserveSig] int GetAt(uint index, out PROPERTYKEY key);
    [PreserveSig] int GetValue(ref PROPERTYKEY key, out PROPVARIANT value);
    [PreserveSig] int SetValue(ref PROPERTYKEY key, ref PROPVARIANT value);
    [PreserveSig] int Commit();
}

public static class ConduitShortcut {
    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);

    public static void Write(string shortcutPath, string exePath, string workingDir, string iconPath, string aumid) {
        var link = (IShellLinkW)new ShellLinkClass();
        link.SetPath(exePath);
        link.SetWorkingDirectory(workingDir);
        link.SetDescription("Conduit");
        link.SetIconLocation(iconPath, 0);
        link.SetShowCmd(1); // SW_SHOWNORMAL

        var store = (IPropertyStore)link;
        var key = new PROPERTYKEY(new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), 5); // PKEY_AppUserModel_ID
        var value = new PROPVARIANT { vt = 31, pointerValue = Marshal.StringToCoTaskMemUni(aumid) }; // VT_LPWSTR
        try {
            Marshal.ThrowExceptionForHR(store.SetValue(ref key, ref value));
            Marshal.ThrowExceptionForHR(store.Commit());
        } finally {
            Marshal.FreeCoTaskMem(value.pointerValue);
        }

        ((IPersistFile)link).Save(shortcutPath, true);
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero); // SHCNE_ASSOCCHANGED
    }
}
'@

if (-not ('ConduitShortcut' -as [type])) {
    Add-Type -TypeDefinition $shortcutSource -Language CSharp
}

$desktopExe = Join-Path $installDir 'conduit-desktop.exe'
if (-not (Test-Path -LiteralPath $desktopExe -PathType Leaf)) {
    throw 'Native Direct2D desktop missing; refusing an incomplete installation'
}
$controlExe = $desktopExe
if (Test-Path -LiteralPath (Join-Path $source 'conduit-desktop.exe') -PathType Leaf) {
    if ((Get-FileHash -LiteralPath (Join-Path $source 'conduit-desktop.exe') -Algorithm SHA256).Hash -ne
        (Get-FileHash -LiteralPath $desktopExe -Algorithm SHA256).Hash) {
        throw 'Desktop payload hash mismatch after installation'
    }
}
# Keep explicit cleanup for legacy overlays that predate the runtime allowlist.
foreach ($retiredName in @('conduit-nova.exe', 'conduit-tauri-preview.exe', 'conduit-rune.exe')) {
    $retired = Join-Path $installDir $retiredName
    if (Test-Path -LiteralPath $retired -PathType Leaf) {
        Remove-Item -LiteralPath $retired -Force
    }
}
$daemonExe = Join-Path $installDir 'conduit-daemon.exe'
$systemUsesLightTheme = (Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' -Name SystemUsesLightTheme -ErrorAction SilentlyContinue).SystemUsesLightTheme
$lightShell = $null -eq $systemUsesLightTheme -or $systemUsesLightTheme -ne 0
$iconIco = Join-Path $installDir $(if ($lightShell) { 'conduit-icon-light.ico' } else { 'conduit-icon-dark.ico' })
$iconAumid = $iconIco
[ConduitShortcut]::Write($shortcut, $controlExe, $installDir, $iconIco, 'Conduit.Desktop')

New-Item -Force -Path $aumidKey | Out-Null
Set-ItemProperty -Path $aumidKey -Name DisplayName -Value 'Conduit'
Set-ItemProperty -Path $aumidKey -Name IconUri -Value $iconAumid
Set-ItemProperty -Path $aumidKey -Name IconBackgroundColor -Value '00000000'
Set-ItemProperty -Path $aumidKey -Name ShowInActionCenter -Type DWord -Value 1

if ($hadAutostart) {
    # Registry-provider `New-Item -Force` recreates an existing key and drops its values.
    # Only create Run when it is genuinely absent so other applications keep their autostarts.
    if (-not (Test-Path -LiteralPath $runKey)) {
        New-Item -Path $runKey | Out-Null
    }
    Set-ItemProperty -Path $runKey -Name Conduit -Value ('"{0}"' -f $daemonExe)
}

if ($hadExplorerIntegration) {
    $registration = Start-Process -FilePath $daemonExe -ArgumentList @('explorer', 'install') -Wait -PassThru -WindowStyle Hidden
    if ($registration.ExitCode -ne 0) {
        throw "Could not refresh Conduit Explorer integration (exit $($registration.ExitCode))"
    }
}

# Firewall grants created by Windows for a prior Scoop version do not follow the next
# versioned binary, and Private-only grants exclude many hotspot/Public interfaces.
# Refresh only Conduit's two named rules, restricted to this executable and LocalSubnet.
$lanFirewallConfigured = $false
$firewallHelper = Join-Path $PSScriptRoot 'configure-lan-firewall.ps1'
if (Test-Path -LiteralPath $firewallHelper -PathType Leaf) {
    $helperLiteral = "'" + $firewallHelper.Replace("'", "''") + "'"
    $daemonLiteral = "'" + $daemonExe.Replace("'", "''") + "'"
    $checkFirewall = "& $helperLiteral -DaemonPath $daemonLiteral -CheckOnly"
    try {
        $probe = @(Invoke-WindowsPowerShell $checkFirewall) -join "`n"
        if ($probe -notmatch 'CONDUIT_LAN_FIREWALL_READY') {
            $applyFirewall = "`$ErrorActionPreference = 'Stop'; & $helperLiteral -DaemonPath $daemonLiteral"
            $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
            if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
                Invoke-WindowsPowerShell $applyFirewall | Out-Null
            } else {
                Write-Host 'Conduit needs administrator approval to allow LAN TCP 41112 and mDNS UDP 5353 from the local subnet.'
                $encodedFirewall = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($applyFirewall))
                $ps5 = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
                $elevated = Start-Process -FilePath $ps5 -Verb RunAs -Wait -PassThru -ArgumentList @(
                    '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $encodedFirewall)
                if ($elevated.ExitCode -ne 0) { throw "LAN firewall setup failed with exit $($elevated.ExitCode)" }
            }
            $probe = @(Invoke-WindowsPowerShell $checkFirewall) -join "`n"
        }
        $lanFirewallConfigured = $probe -match 'CONDUIT_LAN_FIREWALL_READY'
        if (-not $lanFirewallConfigured) { throw 'The scoped LAN rules could not be verified.' }
    } catch {
        Write-Warning "Conduit LAN firewall is not ready: $_. Run tools\configure-lan-firewall.ps1 -DaemonPath '$daemonExe' as administrator. Relay can still be used."
    }
}

if (-not $NoStart) {
    Start-Process -FilePath $daemonExe -WorkingDirectory $installDir
}

[pscustomobject]@{
    InstallDir = $installDir
    Shortcut = $shortcut
    AppUserModelId = 'Conduit.Desktop'
    DefaultDesktop = 'Direct2D'
    ShareTargetRegistered = $shareTargetRegistered
    LanFirewallConfigured = $lanFirewallConfigured
    AutostartPreserved = $hadAutostart
    ExplorerIntegrationPreserved = $hadExplorerIntegration
    DaemonStarted = -not $NoStart
}
