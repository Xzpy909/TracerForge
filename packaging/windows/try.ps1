# Installs an older TracerForge, lets it update itself, encodes a video with the new one, and
# uninstalls it. The workflow "Package" runs it next to its files, as a user who is not an
# administrator:
#   tracerforge-0.0.1-setup.exe   the older one, which also takes updates from this computer
#   update                        the new installer with a signed list, as in a release
#   public.txt                    the key that belongs to that signature

$ErrorActionPreference = "Stop"
# These are still the ones of the user who started this, and Windows finds other folders with them.
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$profiles = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList"
$env:USERPROFILE = (Get-ItemProperty "$profiles\$sid").ProfileImagePath
$env:APPDATA = "$env:USERPROFILE\AppData\Roaming"
$env:LOCALAPPDATA = "$env:USERPROFILE\AppData\Local"
$env:TEMP = $env:TMP = "$env:LOCALAPPDATA\Temp"
$null = mkdir $env:TEMP -Force

$folder = "$env:LOCALAPPDATA\Programs\TracerForge"
$exe = "$folder\TracerForge.exe"
$data = "$env:LOCALAPPDATA\TracerForge"
$config = "$env:APPDATA\tracer.forge"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\TracerForge.lnk"
$entry = "HKCU:\Software\Classes\TracerForge.Video"
$app = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\TracerForge"
$old = "$folder\versions\0.0.1"
$first = "$PSScriptRoot\tracerforge-0.0.1-setup.exe"
$second = (Get-Item "$PSScriptRoot\update\tracerforge-*-setup.exe").FullName
$version = (Get-Content "$PSScriptRoot\update\latest.json" -Raw | ConvertFrom-Json).version
$new = "$folder\versions\$version"

function Check($what, $isTrue) { if ($isTrue) { "ok: $what" } else { throw "Wrong: $what" } }
function Run($path, $arguments) {
  $p = Start-Process $path -ArgumentList $arguments -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(180000)) { throw "$path does not end" }
  $p.ExitCode
}
function Wait($seconds, $test) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    if (& $test) { return $true }
    Start-Sleep -Milliseconds 500
  }
  $false
}
function Installed { (Get-ItemProperty $app).DisplayVersion }

Check "it installs" ((Run $first "/S") -eq 0)
Check "the program is there" ((Test-Path $exe) -and (Test-Path "$old\tools\tracers.exe"))
Check "the notice is there" ((Test-Path "$old\NOTICE") -and (Test-Path "$old\THIRD-PARTY.md"))
Check "nothing unfinished is left" (-not (Test-Path "$folder\versions\new-*") -and -not (Test-Path "$folder\new.exe"))
Check "the shortcut is there" (Test-Path $shortcut)
Check "videos have the entry" ((Get-Item "HKCU:\Software\Classes\.mkv\OpenWithProgids").Property -contains "TracerForge.Video")
Check "videos have no new player" ($null -eq (Get-ItemProperty "HKCU:\Software\Classes\.mkv").'(default)')

# The update, found and installed by the program. A second window stays open.
$other = Start-Process $exe -PassThru
Check "it opens" (Wait 60 { $other.Refresh(); $other.MainWindowTitle -eq "TracerForge" })
Check "it keeps settings" (Wait 30 { Test-Path "$config\settings.json" })
Remove-Item $shortcut
$null = mkdir $data -Force
'{ "when": "close" }' > "$data\updates.json"
$server = Start-Process python "-m http.server 8765 --bind 127.0.0.1 --directory `"$PSScriptRoot\update`"" -PassThru
$env:TRACERFORGE_UPDATE_URL = "http://127.0.0.1:8765/"
$env:TRACERFORGE_UPDATE_KEY = Get-Content "$PSScriptRoot\public.txt" -Raw
$window = Start-Process $exe -PassThru
$null = $window.Handle
Check "it downloads the update" (Wait 90 { Test-Path "$data\updates\setup-*.exe" })
Start-Sleep 3
$window.Refresh()
$null = $window.CloseMainWindow()
Check "it closes" ($window.WaitForExit(30000))
Check "it updates" (Wait 180 { (Installed) -eq $version -and -not (Get-Process "setup-*") })
Check "the new version is there" (Test-Path "$new\tools\tracers.exe")
Check "the other window goes on" (-not $other.HasExited -and (Test-Path $old) -and (Test-Path "$folder\replaced-*.exe"))
Check "the shortcut stays deleted" (-not (Test-Path $shortcut))
Stop-Process $server
Stop-Process $other
Start-Sleep 2

# The same one again, with something to bring back
'{ "window": { "page": "jobs", "projects": [], "current": null, "jobSources": [] }, "jobs": [] }' > "$config\session.json"
Check "it updates with only the progress" ((Run $second "/UPDATE /RELAUNCH") -eq 0)
Check "it opens again" (Wait 60 { (Get-Process TracerForge -ErrorAction Ignore).MainWindowTitle -eq "TracerForge" })
Check "it takes what was open" (Wait 30 { -not (Test-Path "$config\session.json") })
Check "it deletes the old version" (Wait 60 { -not (Test-Path $old) -and -not (Test-Path "$folder\replaced-*") -and -not (Test-Path "$folder\versions\replaced-*") })
Check "it knows its version" ((Get-Content "$data\updates.json" -Raw | ConvertFrom-Json).seen -eq $version)

python "$PSScriptRoot\try_encode.py" "$PSScriptRoot\encode.exe" $new
Check "it encodes" ($LASTEXITCODE -eq 0)

# The uninstaller goes on as a copy of itself, so its end says nothing.
$null = Run "$folder\uninstall.exe" "/S"
Start-Sleep 5
Check "it stays while it is open" ((Test-Path $exe) -and (Test-Path $new) -and (Test-Path $app))
Get-Process TracerForge | Stop-Process
Start-Sleep 5
$null = Run "$folder\uninstall.exe" "/S"
Check "nothing is left" (Wait 60 { -not (Test-Path $folder) -and -not (Test-Path $app) })
Check "not in the menu of videos" (-not (Test-Path $entry) -and -not (Test-Path "HKCU:\Software\Classes\.mkv\OpenWithProgids"))
Check "no downloads either" (-not (Test-Path $data))
Check "the settings stay" (Test-Path "$config\settings.json")
