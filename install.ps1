<#
.SYNOPSIS
  Installs, updates or removes Tileshell for this user. Needs no administrator, unless the shell was set to run as one.
.EXAMPLE
  irm https://raw.githubusercontent.com/JulianCodespoti/tileshell/main/install.ps1 | iex
.EXAMPLE
  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/JulianCodespoti/tileshell/main/install.ps1))) -Uninstall
#>
param(
    [string]$Version = 'latest',
    [string]$Folder = "$env:LOCALAPPDATA\Programs\Tileshell",
    # A zip that is here already, instead of the one on GitHub.
    [string]$Zip = '',
    [switch]$Uninstall
)
# In a scope of its own, so that nothing of it stays behind in the terminal it was started from.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'JulianCodespoti/tileshell'
    $exe = Join-Path $Folder 'tileshell.exe'

    # Asks a shell that runs from this folder to go, which gives taskbar and windows back to Windows. True when there was one.
    function Stop-Shell {
        $ours = { Get-Process tileshell, tileshellw -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$Folder\*" } }
        # What the program says on its error stream is no reason to stop.
        $ErrorActionPreference = 'Continue'
        $was = & $ours
        if (-not $was) { return $false }
        # One of them is the shell, another its guard, which has nothing to say.
        foreach ($p in $was) { & $exe send quit --pid $p.Id 2>&1 | Out-Null }
        for ($i = 0; $i -lt 80; $i++) {
            if (-not (& $ours)) { return $true }
            Start-Sleep -Milliseconds 100
        }
        throw 'Tileshell is still running. Close it and try again.'
    }

    # Whether it was set to run as administrator. That is a copy of its own, which this one switches on and off.
    function Test-Admin {
        $ErrorActionPreference = 'Continue'
        (Test-Path $exe) -and (Test-Path (Join-Path $env:ProgramFiles 'Tileshell\tileshell.exe')) -and ((& $exe admin 2>&1) -eq 'on')
    }

    if ($Uninstall) {
        if (-not (Test-Path $exe)) { Write-Host "There is no Tileshell in $Folder."; return }
        if (Test-Admin) {
            & $exe admin off
            if (Test-Admin) { throw 'Tileshell still runs as administrator, so nothing was removed.' }
        }
        Stop-Shell | Out-Null
        & $exe autostart off
        # One that crashed may have left something hidden. Another Tileshell would lose its hold on the desktop, though.
        if (-not (Get-Process tileshell, tileshellw -ErrorAction SilentlyContinue)) { & $exe restore }
        # The two display settings that stay changed after it was quit.
        Remove-ItemProperty 'HKCU:\Control Panel\Desktop' MonitorRemovalRecalcBehavior, RestorePreviousStateRecalcBehavior -ErrorAction SilentlyContinue
        Remove-Item $Folder -Recurse -Force
        Write-Host "Tileshell is gone. Your settings in $env:APPDATA\Tileshell and the cache in $env:LOCALAPPDATA\Tileshell are still there; delete them if you like."
        return
    }

    if ((Test-Path $Folder) -and -not (Test-Path $exe) -and (Get-ChildItem $Folder -Force | Select-Object -First 1)) { throw "$Folder holds something else. Name an empty folder, or one that is not there yet." }
    if ([Environment]::OSVersion.Version.Build -lt 22000) { throw 'Tileshell needs Windows 11.' }
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw 'There is a build for x64 only. On other machines it has to be built from source.' }

    $temp = Join-Path ([IO.Path]::GetTempPath()) "tileshell-$([guid]::NewGuid().ToString('n'))"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        if (-not $Zip) {
            # Not through GitHub's API, which answers one address 60 times an hour: too few for an office.
            $from = if ($Version -eq 'latest') { 'latest/download' } else { "download/v$($Version.TrimStart('v'))" }
            $list = Join-Path $temp 'SHA256SUMS'
            try { Invoke-WebRequest "https://github.com/$repo/releases/$from/SHA256SUMS" -OutFile $list -UseBasicParsing }
            catch { throw "Could not get release '$Version' of Tileshell from GitHub: $($_.Exception.Message)" }
            # "checksum  name"
            $want, $file = (Get-Content $list | Where-Object { $_ -like '*-windows-x64.zip' } | Select-Object -First 1) -split '\s+'
            if (-not $file) { throw 'That release has no program for Windows.' }
            Write-Host "Getting $file"
            $Zip = Join-Path $temp $file
            Invoke-WebRequest "https://github.com/$repo/releases/$from/$file" -OutFile $Zip -UseBasicParsing
            # By hand, for Windows PowerShell started from a newer one finds neither Get-FileHash nor Expand-Archive.
            $sum = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($Zip))) -replace '-'
            if ($want -ne $sum) { throw 'The download is damaged: its checksum does not match.' }
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path $Zip).Path, $temp)
        $new = Get-ChildItem $temp -Directory | Select-Object -First 1
        if (-not (Test-Path (Join-Path $new.FullName 'tileshellw.exe'))) { throw 'Something has taken the program out of the download, most likely Windows Defender. See the README.' }

        $ran = Stop-Shell
        if (Test-Path $Folder) { Remove-Item $Folder -Recurse -Force }
        New-Item -ItemType Directory -Force (Split-Path $Folder) | Out-Null
        # A copy, for a folder cannot be moved from one drive to another.
        Copy-Item $new.FullName $Folder -Recurse
    }
    finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }

    if (Test-Admin) {
        Write-Host 'Windows asks for permission to bring the copy that runs as administrator up to date.'
        & $exe admin on
        return
    }
    if ($ran) {
        Start-Process (Join-Path $Folder 'tileshellw.exe') live
        Write-Host 'Tileshell is up to date and running again.'
        return
    }
    Write-Host @"

Tileshell is in $Folder. Nothing runs yet.

  Start it       & "$Folder\tileshellw.exe" live
  End it         search for "quit tileshell" and press Enter twice
  If stuck       & "$exe" restore
  At every start & "$exe" autostart on
"@
}
