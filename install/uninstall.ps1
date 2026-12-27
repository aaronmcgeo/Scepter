# Removes everything that install.ps1 added: the programs, the entry in PATH and in Settings > Apps, the C compiler that Scepter
# fetched, and the cache of finished builds. Your own programs stay where they are, and so does every file that is not in the list
# of the package (files.txt).
#
#   -KeepData   leave the C compiler, the cache and the measurements of `scepter tune`
param([switch]$KeepData)

$ErrorActionPreference = 'Stop'
$dir = $PSScriptRoot
$list = Join-Path $dir 'files.txt'
$lines = if (Test-Path -LiteralPath $list) { @(Get-Content -LiteralPath $list) } else { @() }
if ($lines.Count -lt 2 -or $lines[0] -notlike 'Scepter *') {
    Write-Host "There is no Scepter in $dir, so nothing was deleted."
    exit 1
}
$files = @($lines | Select-Object -Skip 1 | Where-Object { $_ -match '^[\w.-]+(/[\w.-]+)*$' -and $_ -notmatch '(^|/)\.\.(/|$)' })

# A file of the package, and what is left of older ones that were in use during an update.
function Find-File([string]$one) {
    $path = Join-Path $dir $one
    $name = '^' + [regex]::Escape((Split-Path $path -Leaf)) + '(\.old-[0-9a-f]{8})?$'
    if (Test-Path -LiteralPath (Split-Path $path)) {
        Get-ChildItem -LiteralPath (Split-Path $path) -File -Force | Where-Object { $_.Name -match $name }
    }
}

# First a look whether a program is in use: half of an uninstallation helps nobody.
$busy = @($files | Where-Object { $_ -like '*.exe' } | ForEach-Object { Find-File $_ } | Where-Object {
        try { [IO.File]::Open($_.FullName, 'Open', 'ReadWrite', 'None').Close(); $false } catch { $true }
    } | ForEach-Object { $_.FullName })
if ($busy) {
    Write-Host 'These programs are in use (by an open editor?). Nothing was deleted. Close it and run this again:'
    $busy | ForEach-Object { Write-Host "    $_" }
    exit 1
}

if (-not $KeepData) {
    # Only what Scepter puts there, by name.
    $data = Join-Path $env:LOCALAPPDATA 'Scepter'
    foreach ($part in 'cache', 'toolchain', 'tune.json') {
        $path = Join-Path $data $part
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath $path) { Write-Host "$path could not be deleted completely." }
    }
    if ((Test-Path -LiteralPath $data) -and -not (Get-ChildItem -LiteralPath $data -Force)) { Remove-Item -LiteralPath $data }
}

# The folder under every name that the installer has used for it
$note = Join-Path $dir 'path.txt'
$dirs = @($dir) + @(if (Test-Path -LiteralPath $note) { Get-Content -LiteralPath $note -Encoding UTF8 })
$bins = @($dirs | ForEach-Object { $_.TrimEnd('\') + '\bin' })
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$path = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
$all = @($path -split ';')
$rest = @($all | Where-Object { $_.TrimEnd('\') -notin $bins })
if ($rest.Count -lt $all.Count) {
    $key.SetValue('Path', ($rest -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
    [Environment]::SetEnvironmentVariable('SCEPTER_INSTALLING', $null, 'User')
}
$key.Close()
$apps = 'Software\Microsoft\Windows\CurrentVersion\Uninstall'
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$apps\Scepter")
if ($key) {
    # There may be another installation.
    $where = [string]$key.GetValue('InstallLocation')
    $key.Close()
    if ($where -in $dirs) { [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree("$apps\Scepter", $false) }
}

# This script and the list are the last ones, so that everything can be done again until then.
foreach ($one in @($files | Where-Object { $_ -notin 'files.txt', 'uninstall.ps1' }) + 'path.txt' + 'uninstall.ps1' + 'files.txt') {
    Find-File $one | Remove-Item -Force
}
# Nobody can delete the folder in which they stand.
if ((Get-Location).ProviderPath -like "$dir*") { Set-Location -LiteralPath (Split-Path $dir) }
[Environment]::CurrentDirectory = Split-Path $dir
# Folders that are empty now, the deepest ones first.
$folders = @($files | Where-Object { $_ -like '*/*' } | ForEach-Object {
        $parts = $_ -split '/'
        for ($i = $parts.Count - 2; $i -ge 0; $i--) { $parts[0..$i] -join '\' }
    } | Select-Object -Unique | Sort-Object Length -Descending)
foreach ($folder in @($folders | ForEach-Object { Join-Path $dir $_ }) + $dir) {
    if ((Test-Path -LiteralPath $folder) -and -not (Get-ChildItem -LiteralPath $folder -Force)) { Remove-Item -LiteralPath $folder -ErrorAction SilentlyContinue }
}
if (-not (Test-Path -LiteralPath $dir)) {
    Write-Host 'Scepter is removed.'
} elseif (Get-ChildItem -LiteralPath $dir -Force) {
    Write-Host "Scepter is removed. There are other files in $dir, and they are still there."
} else {
    Write-Host "Scepter is removed. The empty folder $dir is open in another window, so it is still there."
}
exit 0
