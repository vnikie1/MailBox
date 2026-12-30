# Builds Halcyon Test: the app as it is, under a name of its own, with a clock that can run fast.
#
#   powershell -ExecutionPolicy Bypass -File tools/build-test-copy.ps1
#
# For trying Sync and Auto-Delete between two real apps in hours and not in weeks. It is not
# installed: tools/two-computers.mjs opens, closes, kills and freezes it. What makes it one is
# `--features test-copy` (src-tauri/src/identity.rs, src-tauri/src/clock.rs) and
# tauri.testcopy.conf.json. An ordinary debug build with the pages inside it.

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

Push-Location $root
$before = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = Join-Path $root 'src-tauri\target\test-copy'
    & npm run tauri -- build --debug --no-bundle --config src-tauri/tauri.testcopy.conf.json -- --no-default-features --features test-copy
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
} finally {
    $env:CARGO_TARGET_DIR = $before
    Pop-Location
}
