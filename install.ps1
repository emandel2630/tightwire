# Installs (or with -Uninstall removes) the driver for 64-bit and 32-bit hosts. Asks for admin rights.
param([switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
$src = $PSScriptRoot
if (-not $admin) {
    # Copy to a local folder first: an elevated process may not see \\wsl$ paths.
    $tmp = Join-Path $env:TEMP 'fast-audio-driver-setup'
    New-Item -ItemType Directory -Force $tmp | Out-Null
    Copy-Item "$src\install.ps1" $tmp -Force
    if (-not $Uninstall) {
        Copy-Item "$src\target\x86_64-pc-windows-msvc\release\fastaudio.dll" "$tmp\fastaudio64.dll" -Force
        Copy-Item "$src\target\i686-pc-windows-msvc\release\fastaudio.dll" "$tmp\fastaudio32.dll" -Force
    }
    $a = "-NoProfile -ExecutionPolicy Bypass -File `"$tmp\install.ps1`""
    if ($Uninstall) { $a += ' -Uninstall' }
    $p = Start-Process powershell -Verb RunAs -ArgumentList $a -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Setup failed with exit code $($p.ExitCode)" }
    Write-Host 'Done.'; exit 0
}
$dst = Join-Path $env:ProgramFiles 'Fast Audio Driver'
$pairs = @(@("$env:windir\System32\regsvr32.exe", 'fastaudio64.dll'), @("$env:windir\SysWOW64\regsvr32.exe", 'fastaudio32.dll'))
if (-not $Uninstall) { New-Item -ItemType Directory -Force $dst | Out-Null }
foreach ($x in $pairs) {
    $dll = Join-Path $dst $x[1]
    if ($Uninstall) {
        if (Test-Path $dll) { (Start-Process $x[0] "/s /u `"$dll`"" -Wait -PassThru).ExitCode | Out-Null; Remove-Item $dll }
    } else {
        Copy-Item (Join-Path $src $x[1]) $dll -Force
        $p = Start-Process $x[0] "/s `"$dll`"" -Wait -PassThru
        if ($p.ExitCode -ne 0) { exit $p.ExitCode }
    }
}
exit 0
