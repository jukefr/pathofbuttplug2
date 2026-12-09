$ErrorActionPreference = "Stop"

$Repo = "jukefr/pathofbuttplug2"
$App = "poe2-buttplug"
$Target = "x86_64-pc-windows-msvc.zip"
$InstallDir = if ($env:POE2_BUTTPLUG_INSTALL_DIR) {
    $env:POE2_BUTTPLUG_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA "poe2-buttplug\bin"
}

Write-Host "Finding latest $App release for Windows..."

$Headers = @{ "Accept" = "application/vnd.github+json"; "User-Agent" = "$App-installer" }
$Release = $null
try {
    $Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $Headers
} catch {
    $All = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases" -Headers $Headers
    $Release = $All | Where-Object { -not $_.draft } | Select-Object -First 1
}

if (-not $Release) {
    throw "Could not find a published GitHub release for $Repo."
}

$Asset = $Release.assets | Where-Object { $_.name -like "*$Target" } | Select-Object -First 1
$SumsAsset = $Release.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1
if (-not $Asset -or -not $SumsAsset) {
    throw "Release $($Release.tag_name) is missing Windows archive or SHA256SUMS.txt."
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("$App-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Asset.name
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "Downloading $App $($Release.tag_name)..."
    Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipPath -Headers $Headers
    Invoke-WebRequest -Uri $SumsAsset.browser_download_url -OutFile $SumsPath -Headers $Headers

    $Expected = $null
    foreach ($Line in (Get-Content -Path $SumsPath)) {
        $Parts = ($Line.Trim() -split '\s+')
        if ($Parts.Length -ge 2) {
            $FileName = $Parts[1].TrimStart('*').TrimStart('./')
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
    $ExeSrc = Get-ChildItem -Path $ExtractDir -Recurse -Filter "$App.exe" | Select-Object -First 1
    if (-not $ExeSrc) {
        throw "$App.exe not found inside archive."
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $ExeDst = Join-Path $InstallDir "$App.exe"
    Copy-Item -Path $ExeSrc.FullName -Destination $ExeDst -Force

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathEntries = if ($UserPath) { $UserPath -split ';' } else { @() }
    if ($PathEntries -notcontains $InstallDir) {
        $NewPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "Added $InstallDir to your User PATH (open a new terminal to use '$App')."
    }

    $Ver = & $ExeDst --version
    Write-Host "Installed $Ver to $ExeDst"
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
