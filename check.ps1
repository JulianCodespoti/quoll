#requires -Version 7
<#
.SYNOPSIS
  Builds Graphite and proves that it works. Run this before every commit.
.EXAMPLE
  pwsh check.ps1            # format, lints, build, tests, every widget and every search (a few minutes the first time)
.EXAMPLE
  pwsh check.ps1 -Quick     # without the optimised build: format, lints and tests
.EXAMPLE
  pwsh check.ps1 -Bench     # also measures speed and memory and holds them to bench/budgets.json (six minutes more; close games first)
.EXAMPLE
  pwsh check.ps1 -Desktop   # also measures windows and games on the desktop in use (five minutes; nobody may touch the PC)
#>
param([switch]$Quick, [switch]$Bench, [switch]$Desktop)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
function Run { & $args[0] $args[1..99]; if ($LASTEXITCODE) { throw "$($args -join ' ') failed" } }

Run cargo fmt --all --check
Run cargo clippy --workspace --all-targets --locked '--' -D warnings
if ($Quick) { Run cargo test --workspace --locked; return }

Run cargo build --release --locked
Run cargo test --release --workspace --locked

# graphite.exe talks to the terminal; graphitew.exe is the same program without one, for everyday use.
# A shell that is running keeps its file: that is moved aside, and the new one starts next time.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
New-Item -ItemType Directory -Force .runtime | Out-Null
Remove-Item .runtime/old-*.exe -ErrorAction SilentlyContinue
foreach ($exe in 'graphite.exe', 'graphitew.exe') { if (Test-Path $exe) { Move-Item $exe ".runtime/old-$(Get-Random).exe" } }
Copy-Item "$target/release/graphite.exe" graphite.exe
Run "$target/release/bench.exe" windowless graphite.exe graphitew.exe

Run ./graphite.exe check --config shell
# The list has to hold on every PC, so the apps and habits of this one stay out of it.
$cache, $env:GRAPHITE_CACHE = $env:GRAPHITE_CACHE, "$PSScriptRoot/.runtime/no-apps"
try { Run ./graphite.exe find --all bench/searches.tsv --config shell } finally { $env:GRAPHITE_CACHE = $cache }

if ($Desktop) {
    Run "$target/release/bench.exe" windows --rounds 10
    # In a folder called games, the shell takes it for one.
    New-Item -ItemType Directory -Force .runtime/games | Out-Null
    Copy-Item "$target/release/bench.exe" .runtime/games/bench-game.exe -Force
    Run ./.runtime/games/bench-game.exe game --blocks 4 --seconds 12
}
if ($Bench) {
    Run "$target/release/bench.exe" live --runs 2 --idle 20
    Run "$target/release/bench.exe" run --runs 3 --idle 30 --check
}
Write-Host 'All good.' -ForegroundColor Green
