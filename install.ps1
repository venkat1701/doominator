# Installs doominator for the person who runs this, on Windows:
#
#   irm https://github.com/venkat1701/doominator/releases/latest/download/install.ps1 | iex
#
# It needs no administrator. Everything goes in .doominator\app in your own
# folder. Settings, as environment variables:
#   DOOM_VERSION   a version such as v0.1.0, instead of the latest
#   DOOM_FROM      another address to download from
#   DOOM_NO_PATH   set it to leave your PATH alone
#   DOOM_JOIN      a teammate's link, to also ask to join their team

function Install-Doominator {
    $ErrorActionPreference = 'Stop'
    # Its progress bar makes downloads many times slower in Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'
    $repo = 'https://github.com/venkat1701/doominator'
    $join = $env:DOOM_JOIN
    # Used once, not again by a later update in this window.
    $env:DOOM_JOIN = $null
    if ($join -and $join -notmatch '^doom1-[0-9a-f]+$') {
        throw "doominator was not installed: '$join' is not a teammate's link"
    }

    if ($PSVersionTable.PSVersion.Major -ge 6 -and -not $IsWindows) {
        sh -c "curl -fsSL $repo/releases/latest/download/install.sh | sh -s -- $join"
        return
    }
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $from = if ($env:DOOM_FROM) { $env:DOOM_FROM }
        elseif ($env:DOOM_VERSION) { "$repo/releases/download/$env:DOOM_VERSION" }
        else { "$repo/releases/latest/download" }
    # The second is set in a 32-bit PowerShell on a 64-bit computer.
    $chip = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 }
        else { $env:PROCESSOR_ARCHITECTURE }
    $chip = switch ($chip) {
        'AMD64' { 'x86_64' }
        'ARM64' { 'aarch64' }
        default { throw "doominator was not installed: there is no version for $chip processors" }
    }
    $file = "doom-$chip-pc-windows-msvc.zip"
    $folder = Join-Path $env:USERPROFILE '.doominator'
    $app = Join-Path $folder 'app'
    $new = Join-Path $folder ('new.' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force $new | Out-Null
    try {
        Write-Host "Downloading doominator for $chip Windows"
        Invoke-WebRequest -UseBasicParsing "$from/$file" -OutFile "$new\$file"
        Invoke-WebRequest -UseBasicParsing "$from/$file.sha256" -OutFile "$new\sum"
        $want = ((Get-Content "$new\sum" -Raw).Trim() -split '\s+')[0]
        if ((Get-FileHash "$new\$file" -Algorithm SHA256).Hash -ne $want) {
            throw 'doominator was not installed: the download is damaged; try again'
        }
        Expand-Archive "$new\$file" "$new\app"
        & "$new\app\plugin\bin\doom.exe" --version | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw 'doominator was not installed: it does not run on this computer'
        }

        # Windows will not replace a program that is running, but it will
        # rename one. What is left of it goes at the next update.
        $bin = Join-Path $app 'plugin\bin'
        if (Test-Path $bin) {
            Get-ChildItem $bin -Filter '*.old' | Remove-Item -Force -ErrorAction SilentlyContinue
            if (Test-Path "$bin\doom.exe") {
                Rename-Item "$bin\doom.exe" ('doom.' + [Guid]::NewGuid().ToString('N') + '.old')
            }
        }
        New-Item -ItemType Directory -Force $app | Out-Null
        Copy-Item "$new\app\*" $app -Recurse -Force
    } finally {
        Remove-Item $new -Recurse -Force -ErrorAction SilentlyContinue
    }

    $doom = Join-Path $bin 'doom.exe'
    if (-not $env:DOOM_NO_PATH) {
        # Read as it was written, so entries such as %USERPROFILE%\bin survive.
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        if (($path -split ';') -notcontains $bin) {
            $key.SetValue('Path', (($path.TrimEnd(';'), $bin | Where-Object { $_ }) -join ';'), 'ExpandString')
            # Tells open programs that the settings changed.
            [Environment]::SetEnvironmentVariable('DOOM_INSTALL', $null, 'User')
        }
        $key.Close()
    }
    if (($env:Path -split ';') -notcontains $bin) { $env:Path += ";$bin" }
    Write-Host "Installed $(& $doom --version)"

    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Write-Host 'You also need Git: winget install Git.Git'
    }
    $claude = (Get-Command claude -ErrorAction SilentlyContinue) -or
        (Test-Path "$env:USERPROFILE\.local\bin\claude.exe")
    if ($claude) {
        & $doom setup
        if ($LASTEXITCODE -ne 0) { Write-Host 'Then run: doom setup' }
    } else {
        Write-Host 'Claude Code was not found. Once it is installed, run: doom setup'
    }
    if ($join) {
        & $doom join $join
        if ($LASTEXITCODE -ne 0) {
            Write-Host "You are not in the team yet. In a copy of the project, run: doom join $join"
        }
    }
    Write-Host 'Start claude in a project and type /doom. If something seems off: doom doctor'
}

Install-Doominator
