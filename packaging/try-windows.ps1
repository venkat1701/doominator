# Installs doominator from .\dist on a throwaway Windows, and uses it.
$ErrorActionPreference = 'Stop'
Copy-Item install.ps1 dist
$server = Start-Process python -PassThru -WindowStyle Hidden `
    -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '--directory', 'dist'
$env:DOOM_FROM = 'http://127.0.0.1:8765'
foreach ($try in 1..20) {
    try { Invoke-WebRequest -UseBasicParsing "$env:DOOM_FROM/install.ps1" | Out-Null; break }
    catch { Start-Sleep -Milliseconds 500 }
}
function Assert($what, $so) { if (-not $so) { throw "Failed: $what" } else { "ok: $what" } }

$before = [Environment]::GetEnvironmentVariable('Path', 'User')
Invoke-RestMethod "$env:DOOM_FROM/install.ps1" | Invoke-Expression
$doom = "$env:USERPROFILE\.doominator\app\plugin\bin\doom.exe"
Assert 'it is installed' (Test-Path $doom)

# The page keeps the program open, and an update has to work all the same.
$page = Start-Process $doom -ArgumentList 'ui', '--no-open' -PassThru -WindowStyle Hidden
Start-Sleep 2
Invoke-RestMethod "$env:DOOM_FROM/install.ps1" | Invoke-Expression
$url, $secret = (Get-Content "$env:USERPROFILE\.doominator\ui.url" -Raw).Trim() -split '/#'
$report = '{"id":"a","project":"shop","status":"idle"}'
Invoke-RestMethod "$url/report" -Method Post -Body $report -Headers @{ 'X-Doom' = $secret } | Out-Null
$state = Invoke-RestMethod "$url/api/state?since=0" -Headers @{ 'X-Doom' = $secret }
Assert 'a session shows on the page' ($state.agents[0].project -eq 'shop')
Stop-Process $page

$after = [Environment]::GetEnvironmentVariable('Path', 'User')
$bin = Split-Path $doom
Assert 'PATH has it once' (@($after -split ';' | Where-Object { $_ -eq $bin }).Count -eq 1)
Assert 'PATH kept the rest' (-not $before -or $after.StartsWith($before.TrimEnd(';')))

$shop = Join-Path $env:RUNNER_TEMP ([Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $shop | Out-Null
Set-Location $shop
# Git writes ordinary news where PowerShell sees errors.
$ErrorActionPreference = 'Continue'
git init -q -b main; git config user.name t; git config user.email t@t
Set-Content auth.py "def sign_in(user):`n    return user"
git add .; git commit -qm start; git switch -qc theirs
Set-Content auth.py "def log_in(user):`n    return user"
git commit -qam rename; git switch -q main
Set-Content admin.py "from auth import sign_in`n`ndef admin():`n    return sign_in(1)"
$said = doom clash theirs | Out-String
$said
Assert 'it finds the clash' ($LASTEXITCODE -eq 1 -and $said -like '*moved*sign_in*')

$said = doom invite --name Maya | Out-String
Assert 'it makes an invite' ($LASTEXITCODE -eq 0 -and $said -like '*doom1-*')
# The link in the background writes this once it runs.
foreach ($try in 1..30) { if (-not (Test-Path .git\doom\status)) { Start-Sleep 1 } }
Assert 'the background link runs' (Test-Path .git\doom\status)

# A teammate who pastes the one line, in a folder that is not the project.
$copy = "$shop-copy"
git clone -q $shop $copy
$known = @{ projects = @{ $copy = @{ hasTrustDialogAccepted = $true } } }
[IO.File]::WriteAllText("$env:USERPROFILE\.claude.json", ($known | ConvertTo-Json -Depth 5))
$env:DOOM_JOIN = [regex]::Match($said, 'doom1-[0-9a-f]+').Value
Set-Location $env:RUNNER_TEMP
Invoke-RestMethod "$env:DOOM_FROM/install.ps1" | Invoke-Expression
Assert 'it found the project' (Test-Path "$copy\.git\doom\key")
Set-Location $shop
foreach ($try in 1..30) {
    $asking = doom approve | Out-String
    if ($asking -like '*asks to join*') { break }
    Start-Sleep 1
}
Assert 'the teammate asks to join' ($asking -like '*asks to join*')
Set-Location $copy; doom leave | Out-Null; Set-Location $shop
doom leave | Out-Null
Assert 'it leaves' ($LASTEXITCODE -eq 0 -and -not (Test-Path .git\doom))
Stop-Process $server
exit 0
