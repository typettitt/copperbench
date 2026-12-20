#Requires -Version 7.4
[CmdletBinding()]
param(
  [switch]$Run,
  [switch]$Native
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'This test targets Windows.' }
if ($Native -and !$Run) { throw 'Use -Run -Native to launch the hidden WebView2 simulation.' }
if ($Native -and ((Get-Process -Id $PID).SessionId -eq 0 -or ![Environment]::UserInteractive)) {
  throw 'WebView2 needs an interactive desktop. Run with -Run over SSH, or use -Run -Native in a signed-in desktop session.'
}

function Invoke-Check([string]$Tool, [string[]]$Arguments) {
  Write-Host "> $Tool $Arguments"
  & $Tool @Arguments
  if ($LASTEXITCODE -ne 0) { throw "$Tool exited with code $LASTEXITCODE" }
}

$root = Split-Path $PSScriptRoot -Parent
$tools = 'node.exe', 'npm.cmd', 'cargo.exe', 'rustc.exe'
foreach ($tool in $tools) {
  (Get-Command $tool -CommandType Application).Source
}
foreach ($fixture in 'tests/e2e/rates.json', 'tests/e2e/scoring.json') {
  if (!(Test-Path -LiteralPath (Join-Path $root $fixture) -PathType Leaf)) {
    throw "Missing $fixture. Use the complete source tree."
  }
}
if (!$Run) {
  Write-Host 'Tool paths found. Use -Run for Chromium and Rust tests. Add -Native for WebView2.'
  return
}

# Keep npm ci, test output and native binaries out of the working tree.
$work = [IO.Directory]::CreateTempSubdirectory('cb-').FullName
Write-Host "Temporary workspace: $work"
$process = Get-Process -Id $PID
$priority = $process.PriorityClass
$settings = @{
  CI = 'true'
  CARGO_BUILD_JOBS = '1'
  CARGO_PROFILE_DEV_DEBUG = '0'
  CARGO_PROFILE_TEST_DEBUG = '0'
  RUST_TEST_THREADS = '1'
  CARGO_TARGET_DIR = "$work\desktop\src-tauri\target"
  PLAYWRIGHT_BROWSERS_PATH = "$work\browsers"
  WEBVIEW2_USER_DATA_FOLDER = "$work\webview"
}
$previous = @{}
Push-Location -LiteralPath $work
try {
  $process.PriorityClass = 'BelowNormal'
  foreach ($key in $settings.Keys) {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key)
    [Environment]::SetEnvironmentVariable($key, $settings[$key])
  }
  foreach ($dir in 'scripts', 'desktop', 'desktop/src-tauri', 'tests', 'tests/e2e') {
    New-Item -ItemType Directory -Path $dir | Out-Null
  }
  $inputs = @(
    'LICENSE', 'NOTICE', 'scripts/cable_speed.py', 'scripts/cable_test.py', 'tests/e2e/rates.json', 'tests/e2e/scoring.json',
    'desktop/index.html', 'desktop/package.json', 'desktop/package-lock.json',
    'desktop/playwright.config.ts', 'desktop/tsconfig.json', 'desktop/src', 'desktop/tests',
    'desktop/src-tauri/Cargo.lock', 'desktop/src-tauri/Cargo.toml', 'desktop/src-tauri/build.rs',
    'desktop/src-tauri/tauri.conf.json', 'desktop/src-tauri/src', 'desktop/src-tauri/icons'
  )
  foreach ($inputPath in $inputs) {
    Copy-Item -LiteralPath (Join-Path $root $inputPath) -Destination $inputPath -Recurse
  }

  Set-Location desktop
  Invoke-Check npm.cmd @('ci', '--no-audit', '--no-fund')
  Invoke-Check npm.cmd @('run', 'build')
  Invoke-Check '.\node_modules\.bin\playwright.cmd' @('install', 'chromium')
  Invoke-Check npm.cmd @('test', '--', '--workers=1')
  Invoke-Check cargo.exe @('test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml')
  if ($Native) {
    Invoke-Check npm.cmd @('run', 'smoke')
  } else {
    Write-Host 'WebView2 smoke skipped.'
  }
} finally {
  Pop-Location
  foreach ($key in $previous.Keys) {
    [Environment]::SetEnvironmentVariable($key, $previous[$key])
  }
  $process.PriorityClass = $priority
  Remove-Item -LiteralPath $work -Recurse -Force
}
Write-Host 'Requested Windows checks passed.'
