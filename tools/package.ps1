#requires -Version 7
# Packs what check.ps1 has built into dist/: the zip of a release, its checksum, and the notes from CHANGELOG.md.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
Remove-Item dist -Recurse -Force -ErrorAction SilentlyContinue
$name = "graphite-$version-windows-x64"
$in = New-Item -ItemType Directory -Force "dist/$name"
# With the documentation and the prompts, so that an agent can work with an installed Graphite as well.
Copy-Item graphite.exe, graphitew.exe, shell, docs, prompts, AGENTS.md, CLAUDE.md, README.md, LICENSE, THIRD_PARTY_NOTICES.md, install.ps1 $in -Recurse
Compress-Archive $in "dist/$name.zip"
Remove-Item $in -Recurse -Force
$hash = (Get-FileHash "dist/$name.zip" -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$root/dist/SHA256SUMS", "$hash  $name.zip`n")

$text = Get-Content CHANGELOG.md -Raw
if ($text -notmatch "(?ms)^## \[$([regex]::Escape($version))\][^\n]*\n(.*?)(?=^## \[|\z)") { throw "CHANGELOG.md says nothing about $version" }
New-Item -ItemType Directory -Force dist/notes | Out-Null
@"
$($Matches[1].Trim())

### Install

``````powershell
irm https://raw.githubusercontent.com/JulianCodespoti/graphite-shell/main/install.ps1 | iex
``````

The program is not signed, so Windows may warn. ``gh attestation verify $name.zip --repo JulianCodespoti/graphite-shell`` proves that GitHub built it from this source.
"@ | Set-Content dist/notes/notes.md
"dist/$name.zip  $([math]::Round((Get-Item "dist/$name.zip").Length / 1MB, 1)) MB"
