# Build SiungoPhotoMoving.exe
#
#   powershell -ExecutionPolicy Bypass -File build.ps1
#   powershell -ExecutionPolicy Bypass -File build.ps1 -Clean
#   powershell -ExecutionPolicy Bypass -File build.ps1 -SkipTests
#
# Output: dist\SiungoPhotoMoving.exe  (single exe, double-click to run)
#
# Steps: cargo clippy -> cargo test -> cargo build --release -> copy exe to dist
#
# NOTE: this script is intentionally ASCII-only. Windows PowerShell 5.1 reads
# .ps1 files using the ANSI code page (GBK on zh-CN systems), so any non-ASCII
# character here would break parsing unless the file carries a UTF-8 BOM.
# Keep it ASCII. Chinese documentation lives in README.md.

[CmdletBinding()]
param(
    [switch]$Clean,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

# Cargo target dir: honor CARGO_TARGET_DIR when set; otherwise use <root>\target.
# No target triple is hardcoded; the same script works on GNU and MSVC hosts.
if ($env:CARGO_TARGET_DIR) {
    $targetDir = $env:CARGO_TARGET_DIR
}
else {
    $targetDir = Join-Path $root "target"
}
$distDir = Join-Path $root "dist"

if ($Clean) {
    foreach ($dir in @($targetDir, $distDir)) {
        if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    }
}

if (-not $SkipTests) {
    Write-Host "== Cargo clippy ==" -ForegroundColor Cyan
    cargo clippy --workspace --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "Clippy failed; build aborted." }

    Write-Host "== Cargo test ==" -ForegroundColor Cyan
    cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw "Tests failed; build aborted." }
}

Write-Host "== Cargo build (release) ==" -ForegroundColor Cyan
cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw "cargo build failed; build aborted." }

$exe = Join-Path $targetDir "release\SiungoPhotoMoving.exe"
if (-not (Test-Path -LiteralPath $exe)) { throw "Artefact not found: $exe" }

if (-not (Test-Path -LiteralPath $distDir)) { New-Item -ItemType Directory -Path $distDir | Out-Null }
$dest = Join-Path $distDir "SiungoPhotoMoving.exe"
Copy-Item -LiteralPath $exe -Destination $dest -Force

$sizeBytes = (Get-Item -LiteralPath $dest).Length
$sizeMiB = [math]::Round($sizeBytes / 1048576, 2)

# Version comes from Cargo (workspace Cargo.toml [workspace.package], fallback to app crate).
$version = ""
$manifestCandidates = @(
    (Join-Path $root "Cargo.toml"),
    (Join-Path $root "crates\app\Cargo.toml")
)
foreach ($manifest in $manifestCandidates) {
    if (Test-Path -LiteralPath $manifest) {
        $hit = Select-String -Path $manifest -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
        if ($hit) { $version = $hit.Matches.Groups[1].Value; break }
    }
}

Write-Host ""
Write-Host "Build OK: $dest ($sizeBytes bytes, $sizeMiB MiB)" -ForegroundColor Green
if ($version) { Write-Host "Version: $version" }
