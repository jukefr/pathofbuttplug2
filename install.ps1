$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

# Ensure TLS 1.2 on Windows PowerShell 5.1 (GitHub rejects TLS 1.0/1.1).
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = "jukefr/pathofbuttplug2"
$App = "pathofbuttplug2"
$Target = "x86_64-pc-windows-msvc.zip"
$InstallDir = if ($env:PATHOFBUTTPLUG2_INSTALL_DIR) {
    $env:PATHOFBUTTPLUG2_INSTALL_DIR.TrimEnd('\', '/')
} elseif ($env:POE2_BUTTPLUG_INSTALL_DIR) {
    $env:POE2_BUTTPLUG_INSTALL_DIR.TrimEnd('\', '/')
} else {
    Join-Path $env:LOCALAPPDATA "pathofbuttplug2\bin"
}

Write-Host "Finding latest $App release for Windows..."

$ApiHeaders = @{ "Accept" = "application/vnd.github+json"; "User-Agent" = "$App-installer" }
$DownloadHeaders = @{ "User-Agent" = "$App-installer" }

function Find-WindowsRelease($Candidate) {
    if (-not $Candidate -or $Candidate.draft) { return $null }
    $asset = $Candidate.assets | Where-Object { $_.name -like "$App-*$Target" } | Select-Object -First 1
    if (-not $asset) {
        $asset = $Candidate.assets | Where-Object { $_.name -like "*$Target" } | Select-Object -First 1
    }
    $sums = $Candidate.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1
    if ($asset -and $sums) {
        return @{ Release = $Candidate; Asset = $asset; Sums = $sums }
    }
    return $null
}

$Selected = $null
try {
    $Latest = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $ApiHeaders
    $Selected = Find-WindowsRelease $Latest
} catch {
    $Selected = $null
}

if (-not $Selected) {
    $All = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases" -Headers $ApiHeaders
    foreach ($Rel in $All) {
        if ($Rel.prerelease) { continue }
        $Selected = Find-WindowsRelease $Rel
        if ($Selected) { break }
    }
    if (-not $Selected) {
        foreach ($Rel in $All) {
            $Selected = Find-WindowsRelease $Rel
            if ($Selected) { break }
        }
    }
}

if (-not $Selected) {
    throw "Could not find a published Windows release asset (*$Target + SHA256SUMS.txt) for $Repo."
}

$Release = $Selected.Release
$Asset = $Selected.Asset
$SumsAsset = $Selected.Sums

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("$App-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Asset.name
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "Downloading $App $($Release.tag_name)..."
    Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipPath -Headers $DownloadHeaders -UseBasicParsing
    Invoke-WebRequest -Uri $SumsAsset.browser_download_url -OutFile $SumsPath -Headers $DownloadHeaders -UseBasicParsing

    $Expected = $null
    foreach ($Line in (Get-Content -Path $SumsPath)) {
        $Parts = ($Line.Trim() -split '\s+')
        if ($Parts.Length -ge 2) {
            $FileName = ($Parts[1] -replace '^\*', '') -replace '^\./', ''
            if ($FileName -eq $Asset.name) {
                $Expected = $Parts[0].ToLowerInvariant()
                break
            }
        }
    }

    if (-not $Expected -or $Expected -notmatch '^[0-9a-f]{64}$') {
        throw "Failed to find a valid SHA-256 entry for $($Asset.name) in SHA256SUMS.txt."
    }

    $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
        throw "SHA-256 checksum mismatch for $($Asset.name). Expected $Expected, got $Actual."
    }

    $ExtractDir = Join-Path $TmpDir "extract"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $ExeSrc = Get-ChildItem -Path $ExtractDir -Recurse -File -Filter "$App.exe" | Select-Object -First 1
    if (-not $ExeSrc) {
        throw "$App.exe not found inside archive."
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $ExeDst = Join-Path $InstallDir "$App.exe"
    $BackupDst = Join-Path $InstallDir (".$App.old." + $PID)
    if (Test-Path $ExeDst) {
        Remove-Item -Path $BackupDst -Force -ErrorAction SilentlyContinue
        Move-Item -Path $ExeDst -Destination $BackupDst -Force
    }
    try {
        Copy-Item -Path $ExeSrc.FullName -Destination $ExeDst -Force
        Remove-Item -Path $BackupDst -Force -ErrorAction SilentlyContinue
    } catch {
        if (Test-Path $BackupDst) {
            Move-Item -Path $BackupDst -Destination $ExeDst -Force -ErrorAction SilentlyContinue
        }
        throw
    }

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathEntries = if ($UserPath) {
        $UserPath -split ';' | Where-Object { $_ -and $_.Trim() -ne "" }
    } else {
        @()
    }
    $AlreadyInPath = $false
    foreach ($Entry in $PathEntries) {
        if ($Entry.Trim().TrimEnd('\', '/').Equals($InstallDir, [System.StringComparison]::OrdinalIgnoreCase)) {
            $AlreadyInPath = $true
            break
        }
    }
    if (-not $AlreadyInPath) {
        $NewPath = ($PathEntries + $InstallDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Added $InstallDir to your User PATH (and current session)."
    }

    $Ver = & $ExeDst --version
    Write-Host "Installed $Ver to $ExeDst"

    if ($env:PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY -ne "1") {
        try {
            & $ExeDst desktop-entry install | Out-Null
            if ($LASTEXITCODE -eq 0) {
                Write-Host "Created Start Menu shortcut & icon: Path of Buttplug 2"
            } else {
                Write-Host "Note: Start Menu shortcut creation exited with code $LASTEXITCODE (retry with: $App desktop-entry install)"
            }
        } catch {
            Write-Host "Note: Start Menu shortcut creation skipped ($($_.Exception.Message))"
        }
    }
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
