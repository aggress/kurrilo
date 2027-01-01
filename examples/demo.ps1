# Deterministic kurrilo demo using `kurrilo-ctl`.
# Launches an isolated kurrilo instance (never touches your real config), opens splits and a second tab,
# and displays ANSI colours, Unicode box drawing, a Kitty inline image, and OSC 7501 status notices.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\examples\demo.ps1 -Theme "GitHub Light"
param(
    [string]$Theme = "",
    [string]$BinDir = ""
)

$ErrorActionPreference = 'Stop'
if (-not $BinDir) {
    if (Test-Path (Join-Path $PSScriptRoot '..\kurrilo.exe')) {
        $BinDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
    } elseif (Test-Path '.\kurrilo.exe') {
        $BinDir = (Get-Location).Path
    } else {
        throw "kurrilo.exe not found; pass -BinDir <folder>"
    }
}

$exe = Join-Path $BinDir 'kurrilo.exe'
$ctl = Join-Path $BinDir 'kurrilo-ctl.exe'
if (-not (Test-Path $exe)) { throw "missing $exe" }
if (-not (Test-Path $ctl)) { throw "missing $ctl" }

$work = Join-Path $env:TEMP "kurrilo-demo-$PID"
$cfgDir = Join-Path $work 'kurrilo'
New-Item -ItemType Directory -Force $cfgDir | Out-Null

$cfg = @(
    "control-api = true"
    "control-allow = *"
    "font-size = 13"
    "activity-line-show = always"
    "activity-line-left = folder,host"
    "activity-line-right = needs-you,notice,size"
)
if ($Theme) { $cfg += "theme = $Theme" }
[System.IO.File]::WriteAllText((Join-Path $cfgDir 'config'), ($cfg -join "`n") + "`n", [System.Text.UTF8Encoding]::new($false))

# The inner bootstrap script runs inside pane 1, uses kurrilo-ctl to build the layout, and prints clean demo panes.
$inner = @'
$ErrorActionPreference = 'Stop'
function prompt { "demo> " }
$e = [char]27; $b = [char]7
$ctl = $env:KURRILO_DEMO_CTL
Clear-Host

# Open right split, then bottom-right split, then a second tab.
& $ctl open --as right | Out-Null
Start-Sleep -Milliseconds 600
& $ctl open --as down | Out-Null
Start-Sleep -Milliseconds 600
& $ctl open --as tab | Out-Null
Start-Sleep -Milliseconds 600

$panes = (& $ctl list) -split "`r?`n" | Where-Object { $_ -match '^\d+' } | ForEach-Object { ($_ -split '\s+')[0] }

if ($panes.Count -ge 2) {
    $cmd2 = 'Clear-Host; $e=[char]27; Write-Host "$e[1;36m  kurrilo — Direct3D 11 + libghostty-vt$e[0m"; Write-Host ""; 0..7 | ForEach-Object { Write-Host -NoNewline "$e[4$($_)m   $e[0m" }; Write-Host ""; 0..7 | ForEach-Object { Write-Host -NoNewline "$e[10$($_)m   $e[0m" }; Write-Host "`n"; Write-Host "  Ctrl+Shift+F  Search (Alt+Enter copies full wrapped line)"; Write-Host "  Ctrl+Shift+P  Command palette"; Write-Host "  Ctrl+,        Native Settings window"'
    $cmd2 | & $ctl send --pane $panes[1] --enter
}
if ($panes.Count -ge 3) {
    $cmd3 = 'Clear-Host; $e=[char]27; $b=[char]7; Write-Host "$e[1;32mSUMMARY:$e[0m OK release check — 219 tests passed, 0 warnings, 0 unsafe in VT/config"; Write-Host -NoNewline "$e]7501;state=done:id=build$b$e]7501;state=working:progress=75:id=tests$b"'
    $cmd3 | & $ctl send --pane $panes[2] --enter
}
if ($panes.Count -ge 4) {
    $cmd4 = 'Clear-Host; Write-Host "Second tab — drag tabs to reorder, right-click for Rename / Duplicate / Close."'
    $cmd4 | & $ctl send --pane $panes[3] --enter
}

# Pane 1: clean colour banner + 16x16 Kitty graphics gradient tile.
Write-Host "$e[1;35m  kurrilo$e[0m  native Windows terminal emulator"
Write-Host "  ─────────────────────────────────────────"
$raw = New-Object byte[] (16 * 16 * 3)
for ($y = 0; $y -lt 16; $y++) {
    for ($x = 0; $x -lt 16; $x++) {
        $i = ($y * 16 + $x) * 3
        $raw[$i] = [byte](40 + $x * 13)
        $raw[$i + 1] = [byte](90 + $y * 10)
        $raw[$i + 2] = [byte](210 - $x * 6)
    }
}
$b64 = [Convert]::ToBase64String($raw)
Write-Host -NoNewline "  $e`_Ga=T,f=24,s=16,v=16,c=8,r=4;$b64$e\"
Write-Host "`n"
'@

$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($inner))
$oldXdg = $env:XDG_CONFIG_HOME
$oldCtl = $env:KURRILO_DEMO_CTL
try {
    $env:XDG_CONFIG_HOME = $work
    $env:KURRILO_DEMO_CTL = $ctl
    Start-Process $exe -ArgumentList "powershell -NoLogo -NoProfile -NoExit -EncodedCommand $encoded"
} finally {
    $env:XDG_CONFIG_HOME = $oldXdg
    $env:KURRILO_DEMO_CTL = $oldCtl
}
