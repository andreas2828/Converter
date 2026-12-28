[CmdletBinding()]
param(
    [ValidateSet('patch', 'minor', 'major', 'none')]
    [string]$Bump = 'patch',
    [string]$Version = '',
    [string]$Destination = 'C:\portable\converter',
    [switch]$SkipTests,
    [switch]$NoStage
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoTomlPath = Join-Path $repoRoot 'Cargo.toml'
$cargoLockPath = Join-Path $repoRoot 'Cargo.lock'

if (-not (Test-Path $cargoTomlPath) -or -not (Test-Path $cargoLockPath)) {
    throw "Cargo.toml or Cargo.lock not found under $repoRoot"
}

function Test-FileLocked {
    param([string]$Path)
    if (-not (Test-Path $Path)) { return $false }
    try {
        $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None)
        $stream.Close()
        return $false
    } catch {
        return $true
    }
}

if (-not $NoStage) {
    $destExe = Join-Path $Destination 'Converter.exe'
    if (Test-FileLocked -Path $destExe) {
        throw "Cannot stage because '$destExe' is currently running. Close Converter and re-run."
    }
}

$tomlText = [System.IO.File]::ReadAllText($cargoTomlPath)
$versionPattern = '(?ms)(\[package\].*?^\s*version\s*=\s*")(\d+)\.(\d+)\.(\d+)(")'
$match = [regex]::Match($tomlText, $versionPattern)
if (-not $match.Success) {
    throw "Could not locate [package] semver version in $cargoTomlPath"
}

$major = [int]$match.Groups[2].Value
$minor = [int]$match.Groups[3].Value
$patch = [int]$match.Groups[4].Value
$oldVersion = "$major.$minor.$patch"

if ($Version -ne '') {
    if ($Version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Explicit -Version must be X.Y.Z (got '$Version')"
    }
    $newVersion = $Version
} else {
    switch ($Bump) {
        'major' { $newVersion = "$($major + 1).0.0" }
        'minor' { $newVersion = "$major.$($minor + 1).0" }
        'patch' { $newVersion = "$major.$minor.$($patch + 1)" }
        'none'  { $newVersion = $oldVersion }
    }
}

if ($newVersion -ne $oldVersion) {
    Write-Host "Bumping version: $oldVersion -> $newVersion" -ForegroundColor Cyan
    $updatedToml = [regex]::Replace(
        $tomlText,
        $versionPattern,
        { param($m) $m.Groups[1].Value + $newVersion + $m.Groups[5].Value },
        1
    )
    [System.IO.File]::WriteAllText($cargoTomlPath, $updatedToml, [System.Text.UTF8Encoding]::new($false))

    $lockText = [System.IO.File]::ReadAllText($cargoLockPath)
    $lockPattern = '(?ms)(\[\[package\]\]\r?\nname\s*=\s*"converter"\r?\nversion\s*=\s*")([^"]+)(")'
    if (-not [regex]::IsMatch($lockText, $lockPattern)) {
        throw "Could not locate converter package entry in $cargoLockPath"
    }
    $updatedLock = [regex]::Replace(
        $lockText,
        $lockPattern,
        { param($m) $m.Groups[1].Value + $newVersion + $m.Groups[3].Value },
        1
    )
    [System.IO.File]::WriteAllText($cargoLockPath, $updatedLock, [System.Text.UTF8Encoding]::new($false))
} else {
    Write-Host "Keeping version: $oldVersion" -ForegroundColor Cyan
}

Push-Location $repoRoot
try {
    if (-not $SkipTests) {
        Write-Host "Running binary and UI/settings unit tests..." -ForegroundColor Cyan
        & cargo test --offline --locked --bin converter
        if ($LASTEXITCODE -ne 0) { throw "Binary unit tests failed (exit $LASTEXITCODE)" }

        & cargo test --offline --locked --lib -- app:: settings:: settings_store:: gpu_service:: ui_style:: ffmpeg_encoders:: encoding:: conversion_profiles:: repair::tests::deshake_final_targets_use_precrop_dimensions_and_even_rounding_without_padding
        if ($LASTEXITCODE -ne 0) { throw "Library unit tests failed (exit $LASTEXITCODE)" }
    }

    Write-Host "Building ThinLTO release and preparing portable bundle..." -ForegroundColor Cyan
    $prepOutput = & cargo run --offline --profile thin-release --locked -- --prepare-portable 2>&1
    $prepOutput | ForEach-Object { Write-Host $_ }
    if ($LASTEXITCODE -ne 0) { throw "Portable build failed (exit $LASTEXITCODE)" }

    $preparedLine = $prepOutput | Where-Object { $_ -match '^Prepared portable Converter folder:\s*(.+)$' } | Select-Object -Last 1
    if (-not $preparedLine) {
        throw "Could not parse prepared portable folder from build output"
    }
    $portableDir = ([regex]::Match($preparedLine, '^Prepared portable Converter folder:\s*(.+)$')).Groups[1].Value.Trim()
    if (-not (Test-Path $portableDir)) {
        throw "Prepared portable folder does not exist: $portableDir"
    }

    if (-not $NoStage) {
        $destExe = Join-Path $Destination 'Converter.exe'
        if (Test-FileLocked -Path $destExe) {
            throw "Build succeeded ($portableDir), but '$destExe' is currently running. Close Converter and re-run: .\scripts\stage.ps1 -Bump none -SkipTests"
        }
        if (-not (Test-Path $Destination)) {
            New-Item -ItemType Directory -Path $Destination -Force | Out-Null
        }
        Write-Host "Staging Converter v$newVersion -> $Destination" -ForegroundColor Cyan
        foreach ($name in @('Converter.exe', 'README.md', 'ACCEPTANCE.md', 'MANIFEST.txt')) {
            $src = Join-Path $portableDir $name
            $dst = Join-Path $Destination $name
            Copy-Item -Path $src -Destination $dst -Force
        }
        $stagedExe = Get-Item (Join-Path $Destination 'Converter.exe')
        Write-Host "Staged Converter v$newVersion ($($stagedExe.Length) bytes) to $Destination" -ForegroundColor Green
    } else {
        Write-Host "Prepared portable Converter v$newVersion in $portableDir (staging skipped)" -ForegroundColor Green
    }
} finally {
    Pop-Location
}
