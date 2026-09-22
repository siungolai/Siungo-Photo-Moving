# Build SiungoPhotoMoving.exe
#
#   powershell -ExecutionPolicy Bypass -File build.ps1
#   powershell -ExecutionPolicy Bypass -File build.ps1 -Clean
#   powershell -ExecutionPolicy Bypass -File build.ps1 -SkipTests
#
# Output: dist\SiungoPhotoMoving.exe  (single file, double-click to run)
#
# Steps: pytest -> ruff -> icon -> PyInstaller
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

$python = Join-Path $root ".venv\Scripts\python.exe"
if (-not (Test-Path -LiteralPath $python)) {
    throw "Virtualenv not found. Run: python -m venv .venv; .\.venv\Scripts\python.exe -m pip install -e .[dev]"
}

if ($Clean) {
    foreach ($dir in @("build", "dist", "release")) {
        if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    }
}

if (-not $SkipTests) {
    Write-Host "== Running tests ==" -ForegroundColor Cyan
    & $python -m pytest -q
    if ($LASTEXITCODE -ne 0) { throw "Tests failed; build aborted." }
}

Write-Host "== Linting ==" -ForegroundColor Cyan
& $python -m ruff check src tests tools
if ($LASTEXITCODE -ne 0) {
    Write-Host "  (ruff missing? run: .\.venv\Scripts\python.exe -m pip install -e .[dev])" -ForegroundColor Yellow
    throw "Lint failed; build aborted."
}

Write-Host "== Generating icon ==" -ForegroundColor Cyan
& $python tools\make_icon.py

Write-Host "== Packaging with PyInstaller ==" -ForegroundColor Cyan
# PyInstaller resolves relative --add-data / --icon paths against the spec
# directory (build\), so pass absolute paths here.
$icon = Join-Path $root "src\siungo_photo_moving\assets\icon.ico"
$srcDir = Join-Path $root "src"
$launcher = Join-Path $root "tools\launcher.py"

& $python -m PyInstaller `
    --noconfirm `
    --clean `
    --onefile `
    --windowed `
    --name SiungoPhotoMoving `
    --icon "$icon" `
    --add-data "$icon;siungo_photo_moving\assets" `
    --collect-data customtkinter `
    --paths "$srcDir" `
    --distpath "$root\dist" `
    --workpath "$root\build" `
    --specpath "$root\build" `
    "$launcher"

if ($LASTEXITCODE -ne 0) { throw "PyInstaller failed." }

$exe = Join-Path $root "dist\SiungoPhotoMoving.exe"
if (-not (Test-Path -LiteralPath $exe)) { throw "Artefact not found: $exe" }

$size = [math]::Round((Get-Item -LiteralPath $exe).Length / 1MB, 1)
Write-Host ""
Write-Host "Build OK: $exe ($size MB)" -ForegroundColor Green
