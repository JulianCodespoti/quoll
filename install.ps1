<#
.SYNOPSIS
  Installs, updates or removes Graphite for this user. Needs no administrator.
.EXAMPLE
  irm https://raw.githubusercontent.com/JulianCodespoti/graphite-shell/main/install.ps1 | iex
.EXAMPLE
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/JulianCodespoti/graphite-shell/main/install.ps1))) -Uninstall
#>
param(
    [string]$Version = 'latest',
    [string]$Folder = "$env:LOCALAPPDATA\Programs\Graphite",
    # A zip that is here already, instead of the one on GitHub.
    [string]$Zip = '',
    [switch]$Uninstall
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repo = 'JulianCodespoti/graphite-shell'
$exe = Join-Path $Folder 'graphite.exe'

# Asks a running shell to go, which gives taskbar and windows back to Windows. True when there was one.
function Stop-Shell {
    if (-not (Test-Path $exe)) { return $false }
    & $exe send quit 2>$null
    $was = $LASTEXITCODE -eq 0
    for ($i = 0; $i -lt 50; $i++) {
        if (-not (Get-Process graphite, graphitew -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$Folder\*" })) { return $was }
        Start-Sleep -Milliseconds 100
    }
    throw 'Graphite is still running. Close it and try again.'
}

if ($Uninstall) {
    if (-not (Test-Path $exe)) { Write-Host "There is no Graphite in $Folder."; return }
    Stop-Shell | Out-Null
    & $exe autostart off
    & $exe restore
    Remove-Item $Folder -Recurse -Force
    Write-Host "Graphite is gone. Your settings in $env:APPDATA\Graphite and the cache in $env:LOCALAPPDATA\Graphite are still there; delete them if you like."
    return
}

if ([Environment]::OSVersion.Version.Build -lt 22000) { throw 'Graphite needs Windows 11.' }
if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw 'There is a build for x64 only. On other machines it has to be built from source.' }

$temp = Join-Path ([IO.Path]::GetTempPath()) "graphite-$([guid]::NewGuid().ToString('n'))"
New-Item -ItemType Directory $temp | Out-Null
try {
    if (-not $Zip) {
        $release = if ($Version -eq 'latest') { 'latest' } else { "tags/v$($Version.TrimStart('v'))" }
        $files = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/$release").assets
        $asset = $files | Where-Object name -like 'graphite-*-windows-x64.zip' | Select-Object -First 1
        $sums = $files | Where-Object name -eq 'SHA256SUMS'
        if (-not $asset -or -not $sums) { throw 'That release has no program for Windows.' }
        Write-Host "Getting $($asset.name)"
        $Zip = Join-Path $temp $asset.name
        Invoke-WebRequest $asset.browser_download_url -OutFile $Zip -UseBasicParsing
        $list = Join-Path $temp 'SHA256SUMS'
        Invoke-WebRequest $sums.browser_download_url -OutFile $list -UseBasicParsing
        $want = (Get-Content $list | Where-Object { $_ -like "*$($asset.name)" }) -split ' ' | Select-Object -First 1
        if (-not $want -or $want -ne (Get-FileHash $Zip -Algorithm SHA256).Hash) { throw 'The download is damaged: its checksum does not match.' }
    }
    Expand-Archive $Zip $temp
    $new = Get-ChildItem $temp -Directory | Select-Object -First 1
    if (-not (Test-Path (Join-Path $new.FullName 'graphitew.exe'))) { throw 'Something has taken the program out of the download, most likely Windows Defender. See the README.' }

    $ran = Stop-Shell
    if (Test-Path $Folder) { Remove-Item $Folder -Recurse -Force }
    New-Item -ItemType Directory -Force (Split-Path $Folder) | Out-Null
    Move-Item $new.FullName $Folder
}
finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }

if ($ran) {
    Start-Process (Join-Path $Folder 'graphitew.exe') live
    Write-Host 'Graphite is up to date and running again.'
    return
}
Write-Host @"

Graphite is in $Folder. Nothing runs yet.

  Start it       & "$Folder\graphitew.exe" live
  End it         search for "quit graphite"
  If stuck       & "$exe" restore
  At every start & "$exe" autostart on
"@
