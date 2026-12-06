# BreakGuard Windows 11+ Installer
# Usage (PowerShell):
#   irm https://github.com/theta-mynd/breakguard/releases/latest/download/install.ps1 | iex
#
# Optional environment variables (set before piping to iex):
#   $env:BREAKGUARD_VERSION         = "v0.1.0"        # Default: latest GitHub release
#   $env:BREAKGUARD_USER            = "<child-user>"  # If set (in Admin PowerShell), runs `breakguard install --user`
#   $env:BREAKGUARD_ACTIVE_MINUTES  = "20"
#   $env:BREAKGUARD_BREAK_MINUTES   = "10"
#   $env:BREAKGUARD_OVERLAY_SECONDS = "7"
#   $env:BREAKGUARD_WARN_MINUTES    = "3,1"
#   $env:BREAKGUARD_LANG            = "auto"          # auto | en | ja
#   $env:BREAKGUARD_FORCE_ADMIN     = "1"             # Optional: pass --force-admin

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'theta-mynd/breakguard'
$ArchTarget = 'x86_64-pc-windows-msvc'

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Add-ToPathIfMissing {
    param(
        [Parameter(Mandatory = $true)][string]$Directory,
        [Parameter(Mandatory = $true)][ValidateSet('Machine', 'User')][string]$Scope
    )
    $current = [Environment]::GetEnvironmentVariable('Path', $Scope)
    if ($null -eq $current) { $current = '' }
    $entries = $current -split ';' | Where-Object { $_ -ne '' }
    $normalizedTarget = $Directory.TrimEnd('\')
    foreach ($entry in $entries) {
        if ($entry.TrimEnd('\').Equals($normalizedTarget, [StringComparison]::OrdinalIgnoreCase)) {
            return
        }
    }
    $updated = if ($current -eq '') { $Directory } else { "$($current.TrimEnd(';'));$Directory" }
    [Environment]::SetEnvironmentVariable('Path', $updated, $Scope)
    if (-not (($env:Path -split ';') | Where-Object { $_.TrimEnd('\').Equals($normalizedTarget, [StringComparison]::OrdinalIgnoreCase) })) {
        $env:Path = "$($env:Path.TrimEnd(';'));$Directory"
    }
}

$version = $env:BREAKGUARD_VERSION
if ([string]::IsNullOrWhiteSpace($version)) {
    Write-Host "Resolving latest breakguard release from GitHub..."
    $releaseInfo = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{
        'User-Agent' = 'breakguard-installer'
        'Accept'     = 'application/vnd.github+json'
    }
    $version = $releaseInfo.tag_name
}
if ([string]::IsNullOrWhiteSpace($version)) {
    throw "Could not determine release tag."
}
if (-not $version.StartsWith('v')) {
    $version = "v$version"
}

$zipName = "breakguard-$version-$ArchTarget.zip"
$baseUrl = "https://github.com/theta-mynd/breakguard/releases/download/$version"
$zipUrl = "$baseUrl/$zipName"
$shaUrl = "$zipUrl.sha256"

$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("breakguard-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tempRoot | Out-Null

try {
    $zipPath = Join-Path $tempRoot $zipName
    $shaPath = Join-Path $tempRoot "$zipName.sha256"
    $extractDir = Join-Path $tempRoot 'extracted'

    Write-Host "Downloading $zipName ($version)..."
    Invoke-WebRequest -Uri $zipUrl -OutFile $zipPath -UseBasicParsing
    Invoke-WebRequest -Uri $shaUrl -OutFile $shaPath -UseBasicParsing

    $shaContent = (Get-Content -Path $shaPath -Raw).Trim()
    $expectedHash = ($shaContent -split '\s+')[0].ToLowerInvariant()
    $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expectedHash -ne $actualHash) {
        throw "SHA-256 verification failed for $zipName (expected $expectedHash, got $actualHash)."
    }
    Write-Host "Verified SHA-256: $actualHash"

    Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force
    $extractedExe = Join-Path $extractDir 'breakguard.exe'
    if (-not (Test-Path $extractedExe)) {
        throw "breakguard.exe was not found inside $zipName."
    }

    $isAdmin = Test-IsAdministrator
    $targetUser = $env:BREAKGUARD_USER

    if (-not [string]::IsNullOrWhiteSpace($targetUser)) {
        if (-not $isAdmin) {
            throw "BREAKGUARD_USER is set, which requires an elevated Administrator PowerShell session. Please reopen PowerShell as Administrator and re-run."
        }

        $cliArgs = @('install', '--user', $targetUser)
        if (-not [string]::IsNullOrWhiteSpace($env:BREAKGUARD_ACTIVE_MINUTES)) {
            $cliArgs += @('--active-minutes', $env:BREAKGUARD_ACTIVE_MINUTES)
        }
        if (-not [string]::IsNullOrWhiteSpace($env:BREAKGUARD_BREAK_MINUTES)) {
            $cliArgs += @('--break-minutes', $env:BREAKGUARD_BREAK_MINUTES)
        }
        if (-not [string]::IsNullOrWhiteSpace($env:BREAKGUARD_OVERLAY_SECONDS)) {
            $cliArgs += @('--overlay-seconds', $env:BREAKGUARD_OVERLAY_SECONDS)
        }
        if (-not [string]::IsNullOrWhiteSpace($env:BREAKGUARD_WARN_MINUTES)) {
            $cliArgs += @('--warn-minutes', $env:BREAKGUARD_WARN_MINUTES)
        }
        if (-not [string]::IsNullOrWhiteSpace($env:BREAKGUARD_LANG)) {
            $cliArgs += @('--lang', $env:BREAKGUARD_LANG)
        }
        if ($env:BREAKGUARD_FORCE_ADMIN -eq '1' -or $env:BREAKGUARD_FORCE_ADMIN -eq 'true') {
            $cliArgs += '--force-admin'
        }

        Write-Host "Installing BreakGuard service for '$targetUser'..."
        & $extractedExe @cliArgs
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }

        Add-ToPathIfMissing -Directory 'C:\Program Files\breakguard' -Scope 'Machine'
        Write-Host ""
        Write-Host "Installation complete. Run 'breakguard status' in a new terminal to check status."
    }
    else {
        if ($isAdmin) {
            $installDir = 'C:\Program Files\breakguard'
            $scope = 'Machine'
        }
        else {
            $installDir = Join-Path $env:LOCALAPPDATA 'Programs\breakguard'
            $scope = 'User'
        }

        New-Item -ItemType Directory -Force -Path $installDir | Out-Null
        $destExe = Join-Path $installDir 'breakguard.exe'
        Copy-Item -Path $extractedExe -Destination $destExe -Force
        Add-ToPathIfMissing -Directory $installDir -Scope $scope

        Write-Host ""
        Write-Host "Installed breakguard $version to: $destExe"
        Write-Host ""
        Write-Host "Next steps:"
        Write-Host "  1. Preview the break overlay safely (no lock, press Esc to close):"
        Write-Host '     breakguard overlay --until-epoch ([DateTimeOffset]::UtcNow.AddMinutes(10).ToUnixTimeSeconds()) --seconds 7 --preview'
        Write-Host "  2. Install the tamper-resistant Windows Service for a child account (in Administrator PowerShell):"
        Write-Host '     breakguard install --user "<child-username>"'
    }
}
finally {
    if (Test-Path $tempRoot) {
        Remove-Item -Path $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
