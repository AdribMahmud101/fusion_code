param(
    [Parameter(Mandatory = $true)][string]$ArtifactExePath,
    [string]$Version
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$resolvedArtifact = (Resolve-Path -LiteralPath $ArtifactExePath).Path
$originalUserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$originalEnvironment = @{
    LOCALAPPDATA = $env:LOCALAPPDATA
    APPDATA = $env:APPDATA
    USERPROFILE = $env:USERPROFILE
    FUSION_CODE_HOME = $env:FUSION_CODE_HOME
    FUSION_CODE_WINDOWS_SETUP_SKIP_PROCESS_LIFECYCLE = $env:FUSION_CODE_WINDOWS_SETUP_SKIP_PROCESS_LIFECYCLE
}

if (-not $Version) {
    $artifactVersionOutput = & $resolvedArtifact --version
    if ($LASTEXITCODE -ne 0) {
        throw "Local Windows artifact failed to run --version"
    }

    $artifactVersionText = ($artifactVersionOutput -join "`n")
    if ($artifactVersionText -notmatch '(?i)\bfusion_code\s+v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\b') {
        throw "Could not parse fusion_code version from local artifact output: $artifactVersionText"
    }
    $Version = 'v' + $Matches[1]
} else {
    $Version = 'v' + (($Version.Trim()) -replace '^[vV]', '')
}

$tempBase = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
$tempRoot = Join-Path $tempBase ("fusion-code-windows-install-verify-" + [guid]::NewGuid().ToString('N'))
$localAppData = Join-Path $tempRoot 'localappdata'
$appData = Join-Path $tempRoot 'appdata'
$userProfile = Join-Path $tempRoot 'userprofile'
$fusion_codeHome = Join-Path $tempRoot '.fusion_code'
$installDir = Join-Path $localAppData 'fusion_code\bin'

try {
New-Item -ItemType Directory -Force -Path $localAppData, $appData, $userProfile, $fusion_codeHome | Out-Null

$env:LOCALAPPDATA = $localAppData
$env:APPDATA = $appData
$env:USERPROFILE = $userProfile
$env:FUSION_CODE_HOME = $fusion_codeHome
$env:FUSION_CODE_WINDOWS_SETUP_SKIP_PROCESS_LIFECYCLE = '1'

$installScript = Join-Path $repoRoot 'scripts\install.ps1'

& $installScript `
    -InstallDir $installDir `
    -Version $Version `
    -ArtifactExePath $resolvedArtifact

$launcherPath = Join-Path $installDir 'fusion_code.exe'
$versionDir = Join-Path $localAppData ('fusion_code\builds\versions\' + $Version.TrimStart('v') + '\fusion_code.exe')
$stablePath = Join-Path $localAppData 'fusion_code\builds\stable\fusion_code.exe'

foreach ($path in @($launcherPath, $versionDir, $stablePath)) {
    if (-not (Test-Path -LiteralPath $path)) {
        throw "Expected installed file missing: $path"
    }
}

$hotkeyDir = Join-Path $fusion_codeHome 'hotkey'
$startupShortcut = Join-Path $appData 'Microsoft\Windows\Start Menu\Programs\Startup\fusion-code-hotkey.lnk'
if (Test-Path -LiteralPath $hotkeyDir) {
    throw "Default install unexpectedly created optional hotkey files: $hotkeyDir"
}
if (Test-Path -LiteralPath $startupShortcut) {
    throw "Default install unexpectedly created an optional startup shortcut: $startupShortcut"
}

$versionOutput = & $launcherPath --version
if ($LASTEXITCODE -ne 0) {
    throw "Installed launcher failed to run --version"
}

if ($versionOutput -notmatch 'fusion_code') {
    throw "Installed launcher returned unexpected version output: $versionOutput"
}

& $installScript `
    -InstallDir $installDir `
    -Version $Version `
    -ArtifactExePath $resolvedArtifact

if (-not (Test-Path -LiteralPath $launcherPath)) {
    throw "Launcher missing after reinstall: $launcherPath"
}

# Exercise the explicitly requested hotkey path as well. A fake Alacritty
# executable is sufficient because setup only records its path; the hotkey is
# not pressed during this verification.
$fakeAlacritty = Join-Path $localAppData 'Microsoft\WinGet\Links\alacritty.exe'
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $fakeAlacritty) | Out-Null
New-Item -ItemType File -Force -Path $fakeAlacritty | Out-Null

& $installScript `
    -InstallDir $installDir `
    -Version $Version `
    -ArtifactExePath $resolvedArtifact `
    -ConfigureHotkey

if (-not (Test-Path -LiteralPath $startupShortcut)) {
    throw "Explicit hotkey setup did not create the Startup shortcut: $startupShortcut"
}

$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($startupShortcut)
if ($shortcut.TargetPath -notmatch '(?i)powershell\.exe$') {
    throw "Hotkey shortcut has an unexpected target: $($shortcut.TargetPath)"
}
if ($shortcut.Arguments -notmatch '(?i)-ExecutionPolicy\s+RemoteSigned') {
    throw "Hotkey shortcut does not use RemoteSigned: $($shortcut.Arguments)"
}
if ($shortcut.Arguments -match '(?i)\bBypass\b') {
    throw "Hotkey shortcut unexpectedly bypasses PowerShell execution policy"
}

$legacyVbs = Join-Path $hotkeyDir 'fusion-code-hotkey-launcher.vbs'
if (Test-Path -LiteralPath $legacyVbs) {
    throw "Legacy VBScript hotkey launcher still exists: $legacyVbs"
}

Write-Host "Windows install verification passed for $Version" -ForegroundColor Green
} finally {
    # The installer intentionally persists PATH in HKCU. This verifier uses an
    # isolated filesystem profile, so always restore the caller's actual user
    # PATH and environment even if one of the lifecycle assertions fails.
    [Environment]::SetEnvironmentVariable('Path', $originalUserPath, 'User')
    foreach ($name in $originalEnvironment.Keys) {
        $value = $originalEnvironment[$name]
        if ($null -eq $value) {
            Remove-Item -Path "Env:$name" -ErrorAction SilentlyContinue
        } else {
            Set-Item -Path "Env:$name" -Value $value
        }
    }
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}
