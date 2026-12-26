# Usage: check.ps1 -Dir <folder with the built programs> -Out <folder for the pictures>
# Runs every check whatever the ones before it did, and fails at the end if any of them failed.
param([Parameter(Mandatory)][string]$Dir, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Native -Name Window -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct Rect { public int Left; public int Top; public int Right; public int Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool SetWindowPos(
    IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
'@

$screens = Join-Path $Dir 'screens.exe'
$program = Join-Path $Dir 'spare-dongle-app-windows.exe'
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$failed = [System.Collections.Generic.List[string]]::new()

function Check([string]$name, [scriptblock]$body) {
  try {
    & $body
    "ok      $name"
  } catch {
    $failed.Add($name)
    "FAILED  ${name}: $_"
  }
}

function Start-Program([string]$exe, [string[]]$arguments) {
  $start = @{ FilePath = $exe; PassThru = $true }
  if ($arguments) { $start.ArgumentList = $arguments }
  $app = Start-Process @start
  # Without its handle taken while it runs, an ended program has no exit code.
  $null = $app.Handle
  $app
}

function Stop-Program($app) {
  if (-not $app.HasExited) {
    $app.Kill()
    $app.WaitForExit()
  }
}

function Wait-Windows([object[]]$apps) {
  $clock = [System.Diagnostics.Stopwatch]::StartNew()
  do {
    Start-Sleep -Milliseconds 100
    $starting = $apps | Where-Object {
      $_.Refresh()
      -not $_.HasExited -and $_.MainWindowHandle -eq 0
    }
  } while ($starting -and $clock.Elapsed.TotalSeconds -lt 30)
}

function Exit-Code($app) {
  'exit code 0x{0:X8}' -f $app.ExitCode
}

function Assert-Shown($app) {
  $app.Refresh()
  if ($app.HasExited) { throw "ended by itself, $(Exit-Code $app)" }
  if ($app.MainWindowHandle -eq 0) { throw 'no window after 30 seconds' }
}

function Assert-Closes($app) {
  $app.Refresh()
  if (-not $app.CloseMainWindow()) { throw 'the window did not take the request to close' }
  if (-not $app.WaitForExit(8000)) { throw 'still running 8 seconds after it was asked to close' }
  if ($app.ExitCode -ne 0) { throw "closed with $(Exit-Code $app)" }
}

function Assert-Refuses($app, [int]$milliseconds) {
  if (-not $app.CloseMainWindow()) { throw 'the window did not take the request to close' }
  if ($app.WaitForExit($milliseconds)) { throw "closed during the write, $(Exit-Code $app)" }
}

function Save-Picture($app, [string]$file) {
  $topmost = [IntPtr]::new(-1)
  $keepSize = 0x0001
  $null = [Native.Window]::SetWindowPos($app.MainWindowHandle, $topmost, 0, 0, 0, 0, $keepSize)
  Start-Sleep -Milliseconds 300
  $rect = New-Object 'Native.Window+Rect'
  if (-not [Native.Window]::GetWindowRect($app.MainWindowHandle, [ref]$rect)) {
    throw 'the window has no place on the screen'
  }
  $width = $rect.Right - $rect.Left
  $height = $rect.Bottom - $rect.Top
  $picture = New-Object System.Drawing.Bitmap $width, $height
  $draw = [System.Drawing.Graphics]::FromImage($picture)
  try {
    $draw.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $picture.Size)
    $picture.Save($file)
  } finally {
    $draw.Dispose()
    $picture.Dispose()
  }
}

# Most of the time a window takes goes on starting it.
$atOnce = 8
$list = Join-Path $Out 'names.txt'
$listing = Start-Program $screens @('--names', "`"$list`"")
if (-not $listing.WaitForExit(30000) -or $listing.ExitCode -ne 0) {
  throw 'screens.exe did not list its drawings'
}
$drawings = foreach ($name in Get-Content $list) {
  foreach ($look in 'light', 'dark') { [pscustomobject]@{ Name = $name; Look = $look; App = $null } }
}
Remove-Item $list
for ($first = 0; $first -lt $drawings.Count; $first += $atOnce) {
  $batch = $drawings[$first..([Math]::Min($first + $atOnce, $drawings.Count) - 1)]
  foreach ($drawing in $batch) {
    $drawing.App = Start-Program $screens @($drawing.Name, $drawing.Look)
  }
  Wait-Windows $batch.App
  Start-Sleep -Milliseconds 1500
  foreach ($drawing in $batch) {
    Check "Picture of $($drawing.Name) in $($drawing.Look)" {
      Assert-Shown $drawing.App
      Save-Picture $drawing.App (Join-Path $Out "$($drawing.Name)-$($drawing.Look).png")
      Assert-Shown $drawing.App
    }
    Stop-Program $drawing.App
  }
}

function Check-Screen([string]$name, [string[]]$arguments, [scriptblock]$closing) {
  $app = Start-Program $screens $arguments
  Check $name {
    Wait-Windows $app
    Assert-Shown $app
    # The window shows before the program can hold it open.
    Start-Sleep 1
    & $closing $app
  }
  Stop-Program $app
}

Check-Screen 'Home closes' @('home-three', 'light') ${function:Assert-Closes}
Check-Screen 'Home with a question closes' @('home-forget', 'light') ${function:Assert-Closes}
Check-Screen 'Writing refuses to close' @('writing-setup', 'light') {
  param($app)
  Assert-Refuses $app 8000
}
$writes = 5
Check-Screen 'Writing closes once it ends' @('writing-setup', 'light', '--writing-ends', $writes) {
  param($app)
  Assert-Refuses $app (1000 * ($writes + 1))
  Assert-Closes $app
}

$running = Start-Program $program
Check 'A second start brings the window back' {
  Wait-Windows $running
  Assert-Shown $running
  $window = $running.MainWindowHandle
  $minimize = 6
  $null = [Native.Window]::ShowWindow($window, $minimize)
  if (-not [Native.Window]::IsIconic($window)) { throw 'the window was not minimized' }
  $second = Start-Program $program
  try {
    if (-not $second.WaitForExit(5000)) { throw 'the second is still running after 5 seconds' }
    if ($second.ExitCode -ne 0) { throw "the second ended with $(Exit-Code $second)" }
  } finally {
    Stop-Program $second
  }
  $clock = [System.Diagnostics.Stopwatch]::StartNew()
  while ([Native.Window]::IsIconic($window)) {
    if ($clock.Elapsed.TotalSeconds -gt 5) { throw 'the first is still minimized' }
    Start-Sleep -Milliseconds 100
  }
}
Check 'The app closes' {
  Assert-Closes $running
}
Stop-Program $running

if ($failed.Count) {
  "$($failed.Count) failed: $($failed -join ', ')"
  exit 1
}
