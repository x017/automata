<#
.SYNOPSIS
Installs Oberon, the AUTOMATA editor and command line, on Windows.

.DESCRIPTION
  irm https://github.com/x017/automata/releases/download/oberon/install.ps1 | iex

With options (a version, an offline archive, uninstall):

  & ([scriptblock]::Create((irm https://github.com/x017/automata/releases/download/oberon/install.ps1))) -Version 0.1.0
  .\install.ps1 -Archive .\oberon-windows-x86_64.zip     # offline, from a downloaded zip
  .\install.ps1 -Uninstall                               # or: oberon self uninstall

What it makes (nothing needs administrator rights):

  %LOCALAPPDATA%\Oberon\
    versions\<version>\     the unpacked download (oberon.exe, python\, wheels\)
    current\                a junction to the version in use (on your PATH)
    install.json            what this script did, for `oberon self`
  Start menu\Programs\Oberon.lnk (and Oberon Studio.lnk, the UI designer),
  and an entry in Settings > Apps.

Updating installs the new version next to the old one and switches
`current`; the two newest are kept. Your projects are never touched;
-Uninstall -Purge also removes the settings (%APPDATA%\oberon).

Works in Windows PowerShell 5.1 and PowerShell 7. Linux: install.sh.

.PARAMETER Version
The Oberon version (default: the newest). Also $env:OBERON_VERSION.
.PARAMETER Dir
The install folder (default: %LOCALAPPDATA%\Oberon). Also $env:OBERON_HOME.
.PARAMETER BinDir
The folder put on PATH (default: <Dir>\current). Another folder gets an
oberon.cmd that starts the current version.
.PARAMETER Archive
Install from this oberon-windows-x86_64.zip instead of downloading.
.PARAMETER BaseUrl
Where releases are downloaded from. Also $env:OBERON_BASE_URL.
#>
param(
    [string]$Version = $env:OBERON_VERSION,
    [string]$Dir = $env:OBERON_HOME,
    [string]$BinDir = $env:OBERON_BIN_DIR,
    [string]$Archive = '',
    [string]$BaseUrl = $env:OBERON_BASE_URL,
    [switch]$NoModifyPath,
    [switch]$NoShortcut,
    [switch]$NoDoctor,
    [switch]$Uninstall,
    [switch]$Purge,
    [switch]$Yes,
    [switch]$Quiet
)

# Everything runs in a child scope, so `irm … | iex` doesn't leave this
# script's settings (error handling, progress bars) in your session.
& {
    Set-StrictMode -Version 2
    $ErrorActionPreference = 'Stop'
    # Invoke-WebRequest's progress bar makes it many times slower in 5.1.
    $ProgressPreference = 'SilentlyContinue'

    $Repo = 'x017/automata'
    $ChannelTag = 'oberon'
    $DefaultBase = "https://github.com/$Repo/releases/download"
    $Asset = 'oberon-windows-x86_64.zip'
    $KeepVersions = 2
    $AppsKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Oberon'

    function Say([string]$Text) { if (-not $Quiet) { Write-Host $Text } }
    function Warn([string]$Text) { Write-Warning "oberon installer: $Text" }
    function Fail([string]$Text) { throw "oberon installer: $Text" }

    # Answers yes with -Yes, or when there's nobody to ask.
    function Confirm-Step([string]$Question) {
        if ($Yes) { return $true }
        if (-not [Environment]::UserInteractive -or [Console]::IsInputRedirected) { return $true }
        $answer = Read-Host "$Question [y/N]"
        return $answer -match '^(y|yes)$'
    }

    function Get-JsonString([string]$Text) {
        $escaped = $Text.Replace('\', '\\').Replace('"', '\"')
        return '"' + $escaped + '"'
    }

    function Get-NormalPath([string]$Path) {
        return $Path.Trim().TrimEnd('\').ToLowerInvariant()
    }

    function Test-ReparsePoint([string]$Path) {
        $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
        if ($null -eq $item) { return $false }
        return [bool]($item.Attributes -band [IO.FileAttributes]::ReparsePoint)
    }

    # Removes a junction without touching what it points at.
    function Remove-Junction([string]$Path) {
        if (Test-ReparsePoint $Path) {
            [IO.Directory]::Delete($Path)
        } elseif (Test-Path -LiteralPath $Path) {
            Remove-Item -LiteralPath $Path -Recurse -Force
        }
    }

    # The user PATH, read without expanding %VARIABLES% so they survive.
    function Get-UserPath {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
        if ($null -eq $key) { return '' }
        try {
            $value = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            if ($null -eq $value) { return '' }
            return [string]$value
        } finally { $key.Close() }
    }

    function Set-UserPath([string]$Value) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
        try {
            $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
            if ($key.GetValueNames() -contains 'Path') {
                $existing = $key.GetValueKind('Path')
                if ($existing -eq [Microsoft.Win32.RegistryValueKind]::String) { $kind = $existing }
            }
            $key.SetValue('Path', $Value, $kind)
        } finally { $key.Close() }
        # Tell Explorer (and new terminals) that the environment changed:
        # setting any user variable through .NET broadcasts WM_SETTINGCHANGE.
        [Environment]::SetEnvironmentVariable('OBERON_INSTALLER_REFRESH', '1', 'User')
        [Environment]::SetEnvironmentVariable('OBERON_INSTALLER_REFRESH', $null, 'User')
    }

    function Test-OnUserPath([string]$Folder) {
        $want = Get-NormalPath $Folder
        foreach ($part in (Get-UserPath).Split(';')) {
            if ($part -and (Get-NormalPath ([Environment]::ExpandEnvironmentVariables($part))) -eq $want) { return $true }
        }
        return $false
    }

    function Add-UserPath([string]$Folder) {
        if (Test-OnUserPath $Folder) { return }
        $old = (Get-UserPath).TrimEnd(';')
        if ($old) { Set-UserPath "$Folder;$old" } else { Set-UserPath $Folder }
    }

    function Remove-UserPath([string]$Folder) {
        $want = Get-NormalPath $Folder
        $parts = @((Get-UserPath).Split(';') | Where-Object {
                $_ -and (Get-NormalPath ([Environment]::ExpandEnvironmentVariables($_))) -ne $want
            })
        $new = $parts -join ';'
        if ($new -ne (Get-UserPath)) { Set-UserPath $new }
    }

    function Get-StartMenuShortcut {
        return Join-Path ([Environment]::GetFolderPath('Programs')) 'Oberon.lnk'
    }
    function Get-StudioShortcut {
        return Join-Path ([Environment]::GetFolderPath('Programs')) 'Oberon Studio.lnk'
    }

    # --- where ------------------------------------------------------------

    if ($PSVersionTable.PSVersion.Major -ge 6 -and -not $IsWindows) {
        Fail "this is the Windows installer; on Linux use install.sh: curl -fsSL $DefaultBase/$ChannelTag/install.sh | sh"
    }
    $installDir = $Dir
    if (-not $installDir) { $installDir = Join-Path $env:LOCALAPPDATA 'Oberon' }
    # Relative folders are relative to PowerShell's location, not the process's.
    function Get-FullPath([string]$Path) {
        return $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path).TrimEnd('\')
    }
    $installDir = Get-FullPath $installDir
    $currentDir = Join-Path $installDir 'current'
    $versionsDir = Join-Path $installDir 'versions'
    $receiptFile = Join-Path $installDir 'install.json'
    $pathDir = $BinDir
    if (-not $pathDir) { $pathDir = $currentDir }
    $pathDir = Get-FullPath $pathDir
    $customBin = (Get-NormalPath $pathDir) -ne (Get-NormalPath $currentDir)
    $base = $BaseUrl
    if (-not $base) { $base = $DefaultBase }
    $base = $base.TrimEnd('/')

    # --- uninstall --------------------------------------------------------

    if ($Uninstall) {
        if (-not (Test-Path -LiteralPath $receiptFile) -and -not (Test-Path -LiteralPath $versionsDir)) {
            Fail "no Oberon installed in $installDir (pass -Dir if it's elsewhere)"
        }
        if (-not (Confirm-Step "Remove Oberon from ${installDir}? Projects are kept.")) { Fail 'cancelled' }
        # `oberon self uninstall` starts this and exits; wait for it, since
        # a running program can't be deleted.
        if ($env:OBERON_WAIT_PID) {
            try { Wait-Process -Id ([int]$env:OBERON_WAIT_PID) -Timeout 30 -ErrorAction Stop } catch { }
        }
        Remove-UserPath $pathDir
        Remove-UserPath $currentDir
        if ($customBin) {
            foreach ($name in @('oberon.cmd', 'oberon-studio.cmd')) {
                $shim = Join-Path $pathDir $name
                if ((Test-Path -LiteralPath $shim) -and (Select-String -LiteralPath $shim -Pattern $installDir -SimpleMatch -Quiet)) {
                    Remove-Item -LiteralPath $shim -Force
                }
            }
        }
        foreach ($lnk in @((Get-StartMenuShortcut), (Get-StudioShortcut))) {
            if (Test-Path -LiteralPath $lnk) { Remove-Item -LiteralPath $lnk -Force }
        }
        if (Test-Path $AppsKey) { Remove-Item $AppsKey -Recurse -Force }
        Remove-Junction $currentDir
        try {
            Remove-Item -LiteralPath $installDir -Recurse -Force
        } catch {
            Fail "couldn't remove everything in ${installDir}: $($_.Exception.Message) (close Oberon and run this again)"
        }
        $settings = Join-Path $env:APPDATA 'oberon'
        if ($Purge) {
            if (Test-Path -LiteralPath $settings) { Remove-Item -LiteralPath $settings -Recurse -Force }
            $dotConfig = Join-Path $env:USERPROFILE '.config\oberon'
            if (Test-Path -LiteralPath $dotConfig) { Remove-Item -LiteralPath $dotConfig -Recurse -Force }
            Say 'removed Oberon and its settings'
        } else {
            Say "removed Oberon (settings are in $settings; -Purge removes them)"
        }
        Say 'your projects are untouched'
        # `oberon self uninstall` ran a copy of this script from a temporary
        # folder it can't remove itself (it has exited): tidy it up.
        if ($env:OBERON_WAIT_PID -and $PSCommandPath) {
            $copyDir = Split-Path -Parent $PSCommandPath
            if ((Split-Path -Leaf $copyDir) -like 'oberon-self-*') {
                Remove-Item -LiteralPath $copyDir -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        return
    }

    # --- platform ---------------------------------------------------------

    $arch = $env:PROCESSOR_ARCHITEW6432
    if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
    if ($arch -eq 'ARM64') {
        Warn 'there is no ARM64 Oberon yet; installing the x64 one, which Windows runs emulated'
    } elseif ($arch -ne 'AMD64') {
        Fail "there's no Oberon for $arch Windows (only 64-bit x64)"
    }
    # GitHub needs TLS 1.2, which Windows PowerShell 5.1 doesn't always offer by default.
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    } catch { }

    # --- what to install --------------------------------------------------

    $work = Join-Path ([IO.Path]::GetTempPath()) ("oberon-install-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $work -Force | Out-Null
    try {
        $wanted = $Version
        # The folder in versions\ (the version, or beside a running one).
        $folder = ''
        $zip = ''
        if ($Archive) {
            if (-not (Test-Path -LiteralPath $Archive -PathType Leaf)) { Fail "no such archive: $Archive" }
            $zip = (Resolve-Path -LiteralPath $Archive).Path
        } elseif ($wanted -and (Test-Path -LiteralPath (Join-Path $versionsDir "$wanted\oberon.exe"))) {
            # Going back to a version that's still installed needs no download.
            Say "Oberon $wanted is already in $versionsDir; switching to it"
        } else {
            $tag = $ChannelTag
            if ($wanted) { $tag = "oberon-v$wanted" }
            $shown = 'newest'
            if ($wanted) { $shown = $wanted }
            Say "downloading Oberon ($shown) from $base/$tag/"
            $zip = Join-Path $work $Asset
            try {
                Invoke-WebRequest -UseBasicParsing -Uri "$base/$tag/$Asset" -OutFile $zip
            } catch {
                $hint = ''
                if ($wanted) { $hint = " (is $wanted a released version?)" }
                Fail "could not download $base/$tag/$Asset$hint`: $($_.Exception.Message)"
            }
            $sums = Join-Path $work 'SHA256SUMS'
            $haveSums = $true
            try {
                Invoke-WebRequest -UseBasicParsing -Uri "$base/$tag/SHA256SUMS" -OutFile $sums
            } catch { $haveSums = $false }
            if ($haveSums) {
                $expected = ''
                foreach ($line in [IO.File]::ReadAllLines($sums)) {
                    if ($line -match '^([0-9a-fA-F]{64})\s+\*?(.+?)\s*$' -and $Matches[2] -eq $Asset) {
                        $expected = $Matches[1].ToLowerInvariant()
                        break
                    }
                }
                if (-not $expected) { Fail "SHA256SUMS doesn't list $Asset" }
                $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
                if ($actual -ne $expected) { Fail "the download is damaged: its SHA-256 is $actual, expected $expected" }
                Say 'checksum OK'
            } else {
                Warn "the release has no SHA256SUMS: the download isn't verified"
            }
        }

        New-Item -ItemType Directory -Path $versionsDir -Force | Out-Null
        if ($zip) {
            Say 'unpacking'
            # Unpacked next to its final place, so moving it is a rename.
            $incoming = Join-Path $versionsDir ('.incoming-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            try {
                [IO.Compression.ZipFile]::ExtractToDirectory($zip, $incoming)
            } catch {
                if (Test-Path -LiteralPath $incoming) { Remove-Item -LiteralPath $incoming -Recurse -Force }
                Fail "could not unpack ${zip}: $($_.Exception.Message)"
            }
            try {
                # The zip holds oberon\ (or the files themselves).
                $src = $incoming
                if (Test-Path -LiteralPath (Join-Path $incoming 'oberon\oberon.exe')) { $src = Join-Path $incoming 'oberon' }
                $exe = Join-Path $src 'oberon.exe'
                if (-not (Test-Path -LiteralPath $exe)) { Fail "$zip has no oberon.exe" }
                $found = ''
                try {
                    $line = (& $exe --version | Select-Object -First 1)
                    if ($line -match '^oberon (\S+)') { $found = $Matches[1] }
                } catch { }
                if (-not $found) { Fail "the oberon.exe in $zip doesn't run here (try: & '$exe' --version)" }
                if ($wanted -and $wanted -ne $found) { Fail "asked for $wanted but the archive has Oberon $found" }
                $wanted = $found
                $folder = $wanted
                $dest = Join-Path $versionsDir $folder
                if (Test-Path -LiteralPath $dest) {
                    $old = "$dest.old-" + [Guid]::NewGuid().ToString('N').Substring(0, 8)
                    try {
                        Rename-Item -LiteralPath $dest -NewName (Split-Path $old -Leaf)
                        Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
                    } catch {
                        # A newer build of the same version while that one
                        # runs (`oberon self update` runs this from it), and
                        # Windows won't move a running program's folder: put
                        # this one beside it. The next update tidies up.
                        $folder = "$wanted-" + [Guid]::NewGuid().ToString('N').Substring(0, 8)
                        $dest = Join-Path $versionsDir $folder
                        Say "Oberon $wanted is running; installing this build beside it as versions\$folder"
                    }
                }
                # The same volume, so this is a rename.
                Move-Item -LiteralPath $src -Destination $dest
            } finally {
                if (Test-Path -LiteralPath $incoming) { Remove-Item -LiteralPath $incoming -Recurse -Force -ErrorAction SilentlyContinue }
            }
        }
        if (-not $wanted) { Fail 'no version to install' }
        if (-not $folder) { $folder = $wanted }
        $dest = Join-Path $versionsDir $folder
        if (-not (Test-Path -LiteralPath (Join-Path $dest 'oberon.exe'))) { Fail "$dest has no oberon.exe" }

        # Point `current` at it (a junction: no administrator rights needed).
        Remove-Junction $currentDir
        New-Item -ItemType Junction -Path $currentDir -Target $dest | Out-Null

        # --- the command, PATH and Start menu ---------------------------------

        $command = Join-Path $currentDir 'oberon.exe'
        if ($customBin) {
            New-Item -ItemType Directory -Path $pathDir -Force | Out-Null
            $command = Join-Path $pathDir 'oberon.cmd'
            [IO.File]::WriteAllText($command, "@echo off`r`n`"$currentDir\oberon.exe`" %*`r`n")
            if (Test-Path -LiteralPath (Join-Path $currentDir 'oberon-studio.exe')) {
                [IO.File]::WriteAllText((Join-Path $pathDir 'oberon-studio.cmd'), "@echo off`r`n`"$currentDir\oberon-studio.exe`" %*`r`n")
            }
        }
        $pathFiles = @()
        $wasOnPath = Test-OnUserPath $pathDir
        if (-not $NoModifyPath) {
            Add-UserPath $pathDir
            $pathFiles = @('PATH')
        }
        if (-not (($env:Path -split ';') | Where-Object { $_ -and (Get-NormalPath $_) -eq (Get-NormalPath $pathDir) })) {
            $env:Path = "$pathDir;$env:Path"
        }

        $shortcuts = @()
        if (-not $NoShortcut) {
            $lnk = Get-StartMenuShortcut
            $shell = New-Object -ComObject WScript.Shell
            $link = $shell.CreateShortcut($lnk)
            $link.TargetPath = Join-Path $currentDir 'oberon.exe'
            $link.Arguments = 'open'
            $link.WorkingDirectory = $env:USERPROFILE
            $link.Description = 'The AUTOMATA game editor'
            $icon = Join-Path $currentDir 'oberon.ico'
            if (Test-Path -LiteralPath $icon) { $link.IconLocation = "$icon,0" } else { $link.IconLocation = "$(Join-Path $currentDir 'oberon.exe'),0" }
            $link.Save()
            $shortcuts = @($lnk)
            # Oberon Studio, the UI designer, comes in the same download.
            $studioLnk = Get-StudioShortcut
            $studioExe = Join-Path $currentDir 'oberon-studio.exe'
            if (Test-Path -LiteralPath $studioExe) {
                $link = $shell.CreateShortcut($studioLnk)
                $link.TargetPath = $studioExe
                $link.WorkingDirectory = $env:USERPROFILE
                $link.Description = 'Design game menus and HUDs for AUTOMATA'
                $link.IconLocation = "$studioExe,0"
                $link.Save()
                $shortcuts += $studioLnk
            } elseif (Test-Path -LiteralPath $studioLnk) {
                Remove-Item -LiteralPath $studioLnk -Force
            }
        }

        # Settings > Apps lists it, with Uninstall.
        $installerScript = Join-Path $currentDir 'install.ps1'
        New-Item -Path $AppsKey -Force | Out-Null
        $apps = @{
            DisplayName     = 'Oberon'
            DisplayVersion  = $wanted
            Publisher       = 'AUTOMATA'
            InstallLocation = $installDir
            DisplayIcon     = (Join-Path $currentDir 'oberon.exe')
            URLInfoAbout    = "https://github.com/$Repo"
            UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$installerScript`" -Uninstall -Dir `"$installDir`" -BinDir `"$pathDir`""
        }
        foreach ($name in $apps.Keys) { New-ItemProperty -Path $AppsKey -Name $name -Value $apps[$name] -PropertyType String -Force | Out-Null }
        foreach ($name in 'NoModify', 'NoRepair') { New-ItemProperty -Path $AppsKey -Name $name -Value 1 -PropertyType DWord -Force | Out-Null }

        # --- receipt and old versions -------------------------------------------

        $json = @(
            '{'
            '  "protocol": 1,'
            "  `"version`": $(Get-JsonString $wanted),"
            "  `"root`": $(Get-JsonString $installDir),"
            "  `"bin`": $(Get-JsonString $command),"
            "  `"source`": $(Get-JsonString "$base/$ChannelTag"),"
            "  `"path_files`": [$(@($pathFiles | ForEach-Object { Get-JsonString $_ }) -join ', ')],"
            "  `"shortcuts`": [$(@($shortcuts | ForEach-Object { Get-JsonString $_ }) -join ', ')],"
            "  `"installed`": $(Get-JsonString ([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')))"
            '}'
        ) -join "`n"
        # UTF-8 without a byte-order mark.
        [IO.File]::WriteAllText($receiptFile, $json + "`n")

        # Keep the newest $KeepVersions (and always the current one).
        $kept = 0
        $all = @(Get-ChildItem -LiteralPath $versionsDir -Directory -Force)
        foreach ($leftover in ($all | Where-Object { $_.Name -like '*.old-*' -or $_.Name -like '.incoming-*' })) {
            Remove-Item -LiteralPath $leftover.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
        # Builds put beside a running one (`0.1.0-1a2b3c4d`): only the one
        # in use now stays.
        foreach ($beside in ($all | Where-Object { $_.Name -match '^\d+(\.\d+){1,3}-[0-9a-f]{8}$' -and $_.Name -ne $folder })) {
            Remove-Item -LiteralPath $beside.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
        $versions = @($all | Where-Object { $_.Name -match '^\d+(\.\d+){1,3}$' } | Sort-Object { [version]$_.Name } -Descending)
        foreach ($v in $versions) {
            if ($v.Name -eq $wanted) { continue }
            $kept++
            if ($kept -ge $KeepVersions) {
                try {
                    Remove-Item -LiteralPath $v.FullName -Recurse -Force
                } catch {
                    Warn "couldn't remove the old version $($v.Name) (still running?); it goes next time"
                }
            }
        }

        # --- done -------------------------------------------------------------

        Say ''
        Say "installed Oberon $wanted in $installDir"
        Say "  command: $command"
        if (-not $NoModifyPath -and -not $wasOnPath) {
            Say "  added $pathDir to your PATH; open a new terminal to use ``oberon``"
        } elseif ($NoModifyPath -and -not $wasOnPath) {
            Say "  $pathDir isn't on your PATH; add it, or run $command"
        }
        if (-not $NoDoctor) {
            Say ''
            & $command doctor
            if ($LASTEXITCODE -ne 0) { Warn '`oberon doctor` found problems (above); Oberon is installed anyway' }
        }
        Say ''
        Say 'next:'
        Say '  oberon new mygame      # a project with its own Python'
        Say '  oberon projects        # the projects you have'
        Say '  oberon pythons         # the Pythons Oberon can use'
        Say '  oberon self update     # a newer Oberon'
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
