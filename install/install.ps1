# Installs Scepter for the current user, without administrator rights:
#
#     irm https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.ps1 | iex
#
# What it does: downloads the newest release from GitHub, compares its SHA-256 with the published one, unpacks it to
# %LOCALAPPDATA%\Programs\Scepter, adds the folder `bin` to PATH of this user, tells the Explorer what a .scep file is, and
# fetches a C compiler if there is none.
# Run it again to update. `uninstall.ps1` in the same folder removes all of it. docs/install.md has more.
#
# With options:  & ([scriptblock]::Create((irm <this address>))) -Version 0.6.1
#   -Version V    another release than the newest one (also: $env:SCEPTER_VERSION)
#   -Archive F    Scepter from a file that was downloaded already
#   -Toolchain F  the C compiler from a file (the zig archive named in docs/install.md)
#   -Dir D        another folder: a new one, an empty one, or one that has Scepter in it
#   -NoPath       change no settings of Windows: neither PATH, nor the list in Settings > Apps, nor the type of .scep files

# Everything is in one block, so that nothing stays in the session of whoever pastes the line above, and so that half a download
# of this script does nothing.
& {
    param(
        [string]$Version = $env:SCEPTER_VERSION,
        [string]$Archive = '',
        [string]$Toolchain = '',
        [string]$Dir = (Join-Path $env:LOCALAPPDATA 'Programs\Scepter'),
        [switch]$NoPath
    )
    $ErrorActionPreference = 'Stop'
    # Invoke-WebRequest is ten times slower while it draws its progress.
    $ProgressPreference = 'SilentlyContinue'
    $manifest = 'files.txt' # every file of the package; its first line says what it is

    # The newest release. The page leads to its own address, which has the version in it.
    function Get-Newest {
        $page = 'https://github.com/aaronmcgeo/Scepter/releases/latest'
        $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
        if (Test-Path -LiteralPath $curl) {
            $address = & $curl -fsSL --connect-timeout 20 -o NUL -w '%{url_effective}' $page
            if ($LASTEXITCODE -ne 0) { throw "Cannot reach GitHub (curl ended with $LASTEXITCODE). Behind a proxy, set HTTPS_PROXY first." }
        } else {
            $answer = [Net.WebRequest]::Create($page).GetResponse()
            $address = $answer.ResponseUri.AbsoluteUri
            $answer.Close()
        }
        if ("$address" -notmatch '/tag/v([0-9][0-9A-Za-z.\-]*)$') { throw "GitHub did not say which release is the newest one ($address)." }
        $Matches[1]
    }

    function Get-File([string]$address, [string]$to) {
        $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
        if (Test-Path -LiteralPath $curl) {
            # Knows HTTPS_PROXY and the certificates of Windows.
            & $curl -fsSL --retry 3 --connect-timeout 20 --speed-limit 1000 --speed-time 60 -o $to $address
            if ($LASTEXITCODE -eq 0) { return }
            throw "Cannot download $address (curl ended with $LASTEXITCODE). Is there internet? Behind a proxy, set HTTPS_PROXY first."
        }
        Invoke-WebRequest -Uri $address -OutFile $to -UseBasicParsing
    }

    function Get-Manifest([string]$folder) {
        $file = Join-Path $folder $manifest
        if (-not (Test-Path -LiteralPath $file)) { return $null }
        $lines = @(Get-Content -LiteralPath $file)
        if ($lines.Count -lt 2 -or $lines[0] -notlike 'Scepter *') { return $null }
        # Names in the folder, and nothing else.
        @($lines | Select-Object -Skip 1 | Where-Object { $_ -match '^[\w.-]+(/[\w.-]+)*$' -and $_ -notmatch '(^|/)\.\.(/|$)' })
    }

    # Only files of the package are touched, by name. A program that is running can be renamed, but not replaced: the language
    # server of an open editor, for example.
    function Remove-Old([string]$target) {
        $folder = Split-Path $target
        if (-not (Test-Path -LiteralPath $folder)) { return }
        Get-ChildItem -LiteralPath $folder -File | Where-Object { $_.Name -match ('^' + [regex]::Escape((Split-Path $target -Leaf)) + '\.old-[0-9a-f]{8}$') } |
            Remove-Item -Force -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $target) {
            try { Remove-Item -LiteralPath $target -Force } catch {
                Rename-Item -LiteralPath $target -NewName ((Split-Path $target -Leaf) + '.old-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
            }
        }
    }

    # `$names`: the same folder as older installations have written it.
    function Add-ToPath([string]$folder, [string[]]$names) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        # Not expanded: what somebody wrote as %USERPROFILE% stays like that.
        $path = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $all = @($path -split ';' | Where-Object { $_ })
        if (@($all | Where-Object { $_.TrimEnd('\') -in (@($names) + $folder) }).Count -eq 0) {
            $key.SetValue('Path', ((@($all) + $folder) -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
            # Windows tells other programs about it only when somebody sets a variable like this.
            [Environment]::SetEnvironmentVariable('SCEPTER_INSTALLING', $null, 'User')
            Write-Host "Added $folder to PATH of your user."
        }
        $key.Close()
        if (@($env:Path -split ';' | Where-Object { $_.TrimEnd('\') -ieq $folder }).Count -eq 0) { $env:Path = "$env:Path;$folder" }
    }

    # Settings > Apps
    function Add-ToApps([string]$folder, [string]$number) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Uninstall\Scepter')
        $key.SetValue('DisplayName', 'Scepter')
        $key.SetValue('DisplayVersion', $number)
        $key.SetValue('Publisher', 'Aaron McGeo B.J')
        $key.SetValue('InstallLocation', $folder)
        $key.SetValue('URLInfoAbout', 'https://github.com/aaronmcgeo/Scepter')
        $key.SetValue('UninstallString', "powershell -NoProfile -ExecutionPolicy Bypass -File `"$folder\uninstall.ps1`"")
        $key.SetValue('NoModify', 1, [Microsoft.Win32.RegistryValueKind]::DWord)
        $key.SetValue('NoRepair', 1, [Microsoft.Win32.RegistryValueKind]::DWord)
        $key.Close()
    }

    # The Explorer: a name and an icon for .scep files, and what the right mouse button offers. A double click opens the editor and
    # never runs anything: the file can come from anywhere.
    function Add-FileType([string]$folder) {
        $classes = $env:SCEPTER_CLASSES # another place, for tests
        if (-not $classes) { $classes = 'Software\Classes' }
        $user = [Microsoft.Win32.Registry]::CurrentUser
        function Get-Default([Microsoft.Win32.RegistryKey]$root, [string]$name) {
            $key = $root.OpenSubKey($name)
            if ($key) { [string]$key.GetValue(''); $key.Close() }
        }
        # Of this user, or of all users
        $type = Get-Default $user "$classes\.scep"
        if (-not $type -and -not $env:SCEPTER_CLASSES) { $type = Get-Default ([Microsoft.Win32.Registry]::ClassesRoot) '.scep' }
        # Windows makes `scep_auto_file` by itself when somebody chooses a program with "Open with". That program stays the editor,
        # and the uninstaller brings it back.
        $auto = if ($type -like '*_auto_file') { $type } else { '' }
        if ($type -and -not $auto -and $type -ne 'Scepter.SourceFile') {
            Write-Host "The files .scep belong to another program ($type), and that stays so."
            return
        }
        $key = $user.CreateSubKey("$classes\.scep")
        $key.SetValue('', 'Scepter.SourceFile')
        if ($auto) { $key.SetValue('Scepter.Before', $auto) }
        if (-not $key.GetValue('PerceivedType')) { $key.SetValue('PerceivedType', 'text') }
        if (-not $key.GetValue('Content Type')) { $key.SetValue('Content Type', 'text/x-scepter') }
        $key.Close()
        $places = @("$env:LOCALAPPDATA\Programs\Microsoft VS Code\Code.exe", "$env:ProgramFiles\Microsoft VS Code\Code.exe")
        $code = $places | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        $editor = if ($code) { @('Open with VS Code', "`"$code`" `"%1`"") } else { @('Open with Notepad', "`"$env:SystemRoot\System32\notepad.exe`" `"%1`"") }
        if ($auto) {
            $chosen = Get-Default $user "$classes\$auto\shell\open\command"
            if ($chosen -match '^"([^"]+)"' -and (Test-Path -LiteralPath $Matches[1])) { $editor = @('Open', $chosen) }
        }
        # --pause: the window stays open after the program has ended. This script can be newer than the program: up to 0.6.1 there is
        # no such option, and cmd.exe does it, which puts the value of a variable for `%OS%` in the name of a file.
        $scepter = "$folder\bin\scepter.exe"
        $run = if ((& $scepter --help | Out-String) -match '--pause') { "`"$scepter`" run --pause `"%1`"" } else {
            "`"$env:SystemRoot\System32\cmd.exe`" /d /v:off /c `"`"$scepter`" run `"%1`" & pause`""
        }
        $ours = @(@('', 'Scepter Source File'), @('\shell', 'open'), @('\shell\run', 'Run with Scepter'), @('\shell\run\command', $run))
        # The extension of VS Code may have set an editor and an icon before. They stay, as long as they are there.
        $icon = Get-Default $user "$classes\Scepter.SourceFile\DefaultIcon"
        if (-not $icon -or $icon -like '*\share\scep-file.ico' -or -not (Test-Path -LiteralPath $icon)) { $ours += , @('\DefaultIcon', "$folder\share\scep-file.ico") }
        $opens = Get-Default $user "$classes\Scepter.SourceFile\shell\open\command"
        $keep = $opens -match '^"([^"]+)"' -and (Test-Path -LiteralPath $Matches[1]) -and $opens -notlike '*\notepad.exe"*'
        if (-not $keep) { $ours += , @('\shell\open', $editor[0]); $ours += , @('\shell\open\command', $editor[1]) }
        foreach ($one in $ours) {
            $key = $user.CreateSubKey("$classes\Scepter.SourceFile$($one[0])")
            $key.SetValue('', $one[1])
            $key.Close()
        }
        # Otherwise the icon appears after the next sign-in.
        $show = Join-Path $env:SystemRoot 'System32\ie4uinit.exe'
        if (Test-Path -LiteralPath $show) { & $show -show }
    }

    $started = Get-Date
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Scepter needs a 64-bit Windows.' }
    $Dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Dir).TrimEnd('\')
    if ([IO.Path]::GetPathRoot($Dir).TrimEnd('\') -eq $Dir) { throw "$Dir is a whole drive. Choose a folder, for example $Dir\Scepter." }
    $before = Get-Manifest $Dir
    if ($null -eq $before -and (Test-Path -LiteralPath $Dir) -and (Get-ChildItem -LiteralPath $Dir -Force | Select-Object -First 1)) {
        throw "$Dir has other things in it. Nothing was installed. Choose a new folder, for example $(Join-Path $Dir 'Scepter')."
    }
    # Another place with the same files, for tests and for companies.
    $releases = $env:SCEPTER_RELEASES
    if (-not $releases) { $releases = 'https://github.com/aaronmcgeo/Scepter/releases/download' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $temp = Join-Path ([IO.Path]::GetTempPath()) ('scepter-install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temp | Out-Null
    try {
        if ($Archive) {
            $file = (Resolve-Path -LiteralPath $Archive).Path
            Write-Host "Installing from $file"
        } else {
            if (-not $Version) { $Version = Get-Newest }
            $Version = $Version.TrimStart('v')
            if ($Version -notmatch '^[0-9][0-9A-Za-z.\-]*$') { throw "$Version is no version." }
            $name = "scepter-$Version-windows-x64.zip"
            $file = Join-Path $temp $name
            Write-Host "Downloading Scepter $Version ..."
            Get-File "$releases/v$Version/$name" $file
            Get-File "$releases/v$Version/$name.sha256" "$file.sha256"
            $want = ((Get-Content -LiteralPath "$file.sha256" -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
            $have = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($want -notmatch '^[0-9a-f]{64}$' -or $have -ne $want) {
                throw "The download is not what was published (SHA-256 $have, and it should be $want). Nothing was installed. Try again; if it stays like this, a proxy may change files."
            }
        }
        $new = Join-Path $temp 'new'
        Expand-Archive -LiteralPath $file -DestinationPath $new
        $top = (Get-ChildItem -LiteralPath $new -Directory | Select-Object -First 1).FullName
        $files = if ($top) { Get-Manifest $top } else { $null }
        if (-not $files -or $files -notcontains 'bin/scepter.exe') { throw "$file is no package of Scepter." }

        New-Item -ItemType Directory -Path $Dir -Force | Out-Null
        # First the list, with the old names too: whatever happens now, the uninstaller knows all files.
        $all = @(@($before) + @($files) | Where-Object { $_ } | Select-Object -Unique)
        Set-Content -LiteralPath (Join-Path $Dir $manifest) -Value (@('Scepter (being installed)') + $all) -Encoding ASCII
        foreach ($old in @($before | Where-Object { $_ -and $files -notcontains $_ })) { Remove-Old (Join-Path $Dir $old) }
        foreach ($one in @($files | Where-Object { $_ -ne $manifest })) {
            $target = Join-Path $Dir $one
            New-Item -ItemType Directory -Path (Split-Path $target) -Force | Out-Null
            Remove-Old $target
            Copy-Item -LiteralPath (Join-Path $top $one) -Destination $target
            # The mark of the internet makes Windows ask before it starts a program. The checksum has said what this is.
            Unblock-File -LiteralPath $target -ErrorAction SilentlyContinue
        }
        Copy-Item -LiteralPath (Join-Path $top $manifest) -Destination (Join-Path $Dir $manifest) -Force
    } finally {
        Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $bin = Join-Path $Dir 'bin'
    $exe = Join-Path $bin 'scepter.exe'
    $said = & $exe --version
    if ($LASTEXITCODE -ne 0) { throw "$exe does not start." }
    # The uninstaller looks for exactly these names: Windows can also write C:\Users\RUNNER~1 for C:\Users\runneradmin.
    $note = Join-Path $Dir 'path.txt'
    $known = @(if (Test-Path -LiteralPath $note) { Get-Content -LiteralPath $note -Encoding UTF8 })
    Set-Content -LiteralPath $note -Value @($known + $Dir | Where-Object { $_ } | Select-Object -Unique) -Encoding UTF8
    if (-not $NoPath) {
        Add-ToPath $bin @($known | Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\') + '\bin' })
        Add-ToApps $Dir ($said -replace '^scepter ', '')
    }
    if (-not $NoPath -or $env:SCEPTER_CLASSES) {
        try { Add-FileType $Dir } catch { Write-Host "The type of .scep files could not be set: $_" }
    }

    # A C compiler, if there is none that works. Without internet that can wait until the first program.
    $what = @('toolchain', 'install')
    if ($Toolchain) { $what += @('--archive', (Resolve-Path -LiteralPath $Toolchain).Path) } else { $what += '--if-needed' }
    $ErrorActionPreference = 'Continue' # what a program writes to stderr is no error of this script
    & $exe @what
    if ($LASTEXITCODE -ne 0) { Write-Host 'The C compiler is fetched with the first program instead.' }
    $global:LASTEXITCODE = 0

    $seconds = [int]((Get-Date) - $started).TotalSeconds
    Write-Host ''
    Write-Host "$said is installed in $Dir ($seconds seconds)." -ForegroundColor Green
    Write-Host ''
    Write-Host 'Try it, in this window or in a new one:'
    Write-Host "    Set-Content hello.scep 'print(`"Hello, world!`")'"
    Write-Host '    scepter run hello.scep'
    Write-Host ''
    Write-Host 'How does it go on?        scepter guide'
    Write-Host 'Something does not work?  scepter doctor'
    Write-Host "Remove it again:         powershell -ExecutionPolicy Bypass -File `"$(Join-Path $Dir 'uninstall.ps1')`""
} @args
