# Builds Halcyon Dev: an installer for a second copy of the app that shares nothing with the first.
#
#   powershell -ExecutionPolicy Bypass -File tools/build-dev-app.ps1
#
# Its own name, violet icon, mail store, Credential Manager entries and window position, so it can
# be installed beside the Microsoft Store's copy and both can run. It does not take mailto: links or
# .eml files from it. What makes it one is `--features dev-app` (src-tauri/src/identity.rs) and
# tauri.devapp.conf.json.
#
# An optimised build, not a debug one: it is for using. Built in a target folder of its own, because
# the bundler renames the binary, and target/release is where the Store package is made.

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'src-tauri\target\dev-app'

Push-Location $root
$before = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = $target
    & npm run tauri -- build --config src-tauri/tauri.devapp.conf.json -- --no-default-features --features dev-app
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
} finally {
    $env:CARGO_TARGET_DIR = $before
    Pop-Location
}

$installer = Get-ChildItem (Join-Path $target 'release\bundle\nsis') -Filter '*.exe' |
    Sort-Object LastWriteTime | Select-Object -Last 1
"installer: $($installer.FullName)"
