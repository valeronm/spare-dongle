# Usage: check.ps1 -Dir <folder with screens.exe> -Zip <the app's archive>
#        -Out <folder for the pictures>
# Runs every check whatever the ones before it did, and fails at the end if any of them failed.
param(
  [Parameter(Mandatory)][string]$Dir,
  [Parameter(Mandatory)][string]$Zip,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Native -Name Window -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct Rect { public int Left; public int Top; public int Right; public int Bottom; }
[StructLayout(LayoutKind.Sequential)]
public struct Point { public int X; public int Y; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool SetWindowPos(
    IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
[DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint which);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern void keybd_event(
    byte key, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern IntPtr GetSystemMenu(IntPtr window, bool revert);
[DllImport("user32.dll")] public static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
[DllImport("user32.dll")] public static extern IntPtr SendMessage(
    IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetDlgItemTextW(
    IntPtr window, int item, System.Text.StringBuilder text, int size);
[DllImport("dwmapi.dll", PreserveSig = false)] public static extern void DwmFlush();
'@

$screens = Join-Path $Dir 'screens.exe'
$archive = @(Get-Item $Zip)
if ($archive.Count -ne 1) { throw "$($archive.Count) files match $Zip, not one" }
# The program's own checks run it unpacked, to catch a file the archive lacks.
$unpacked = Join-Path ([System.IO.Path]::GetTempPath()) ([System.IO.Path]::GetRandomFileName())
Expand-Archive -LiteralPath $archive[0].FullName -DestinationPath $unpacked
$program = Join-Path $unpacked $archive[0].BaseName 'SpareDongle.exe'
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
  $null = Wait-Until {
    -not ($apps | Where-Object {
      $_.Refresh()
      -not $_.HasExited -and $_.MainWindowHandle -eq 0
    })
  } 30
}

function Exit-Code($app) {
  'exit code 0x{0:X8}' -f $app.ExitCode
}

function Assert-Shown($app) {
  $app.Refresh()
  if ($app.HasExited) { throw "ended by itself, $(Exit-Code $app)" }
  if ($app.MainWindowHandle -eq 0) { throw 'no window after 30 seconds' }
}

function Wait-Shown($app) {
  Wait-Windows $app
  Assert-Shown $app
}

function Wait-Ready($app) {
  Wait-Shown $app
  # The window shows before the program can hold it open.
  Start-Sleep 1
}

function Request-Close($app) {
  if (-not $app.CloseMainWindow()) { throw 'the window did not take the request to close' }
}

function Assert-Closes($app) {
  $app.Refresh()
  Request-Close $app
  if (-not $app.WaitForExit(8000)) { throw 'still running 8 seconds after it was asked to close' }
  if ($app.ExitCode -ne 0) { throw "closed with $(Exit-Code $app)" }
}

function Assert-StaysOpen($app, [int]$milliseconds) {
  if ($app.WaitForExit($milliseconds)) { throw "closed during the write, $(Exit-Code $app)" }
}

function Wait-Until([scriptblock]$holds, [double]$seconds = 5) {
  $clock = [System.Diagnostics.Stopwatch]::StartNew()
  while ($true) {
    try {
      if (& $holds) { return $true }
    } catch {
      # A control can go between being found and being read.
      $gone = [System.Windows.Automation.ElementNotAvailableException]
      if ($_.Exception.GetBaseException() -isnot $gone) { throw }
    }
    if ($clock.Elapsed.TotalSeconds -gt $seconds) { return $false }
    Start-Sleep -Milliseconds 50
  }
}

function Press-Key([byte]$key) {
  $released = 2
  [Native.Window]::keybd_event($key, 0, 0, [UIntPtr]::Zero)
  [Native.Window]::keybd_event($key, 0, $released, [UIntPtr]::Zero)
}

function Set-Foreground($app) {
  $window = $app.MainWindowHandle
  $front = Wait-Until {
    if ([Native.Window]::GetForegroundWindow() -eq $window) { return $true }
    # Windows lets a program change the foreground only after input, and no program knows this key.
    Press-Key 0xFC
    $null = [Native.Window]::SetForegroundWindow($window)
    [Native.Window]::GetForegroundWindow() -eq $window
  }
  if (-not $front) { throw 'the window did not come to the front' }
}

function Test-Uncovered([IntPtr]$window, $rect) {
  # Windows cuts the corners off.
  $inset = 12
  $root = 2
  $point = New-Object 'Native.Window+Point'
  foreach ($across in 0..4) {
    foreach ($down in 0..6) {
      $point.X = $rect.Left + $inset + ($rect.Right - $rect.Left - 2 * $inset) * $across / 4
      $point.Y = $rect.Top + $inset + ($rect.Bottom - $rect.Top - 2 * $inset) * $down / 6
      $at = [Native.Window]::GetAncestor([Native.Window]::WindowFromPoint($point), $root)
      if ($at -ne $window) { return $false }
    }
  }
  $true
}

# Taken from the screen, so that it shows what the user sees.
function Save-Picture($app, [string]$file) {
  $window = $app.MainWindowHandle
  $topmost = [IntPtr]::new(-1)
  $keepSize = 0x0001
  $rect = New-Object 'Native.Window+Rect'
  foreach ($try in 1..10) {
    Set-Foreground $app
    $null = [Native.Window]::SetWindowPos($window, $topmost, 0, 0, 0, 0, $keepSize)
    # What covered it the last time may need a moment to go.
    if ($try -gt 1) { Start-Sleep -Milliseconds 200 }
    # The screen may not show the window on top yet, and each call waits for Windows to draw once.
    [Native.Window]::DwmFlush()
    [Native.Window]::DwmFlush()
    if (-not [Native.Window]::GetWindowRect($window, [ref]$rect)) {
      throw 'the window has no place on the screen'
    }
    if (-not (Test-Uncovered $window $rect)) { continue }
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    $picture = New-Object System.Drawing.Bitmap $width, $height
    $draw = [System.Drawing.Graphics]::FromImage($picture)
    try {
      $draw.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $picture.Size)
      if (Test-Uncovered $window $rect) {
        $picture.Save($file)
        return
      }
    } finally {
      $draw.Dispose()
      $picture.Dispose()
    }
  }
  throw 'another window covered it each time'
}

$automation = [System.Windows.Automation.AutomationElement]
$types = [System.Windows.Automation.ControlType]

function Get-Condition($property, $value) {
  New-Object System.Windows.Automation.PropertyCondition $property, $value
}

# A menu opens in a window of its own.
function Find-Controls($app, $type) {
  $ofApp = Get-Condition $automation::ProcessIdProperty $app.Id
  $ofType = Get-Condition $automation::ControlTypeProperty $type
  $children = [System.Windows.Automation.TreeScope]::Children
  $descendants = [System.Windows.Automation.TreeScope]::Descendants
  $seen = @{}
  foreach ($window in $automation::RootElement.FindAll($children, $ofApp)) {
    foreach ($control in $window.FindAll($descendants, $ofType)) {
      $id = $control.GetRuntimeId() -join '.'
      if (-not $seen[$id]) {
        $seen[$id] = $true
        $control
      }
    }
  }
}

function Find-Named($app, $type, [string]$like) {
  Find-Controls $app $type | Where-Object { $_.Current.Name -like $like }
}

function Assert-Found($app, $type, [string]$like) {
  if (-not (Wait-Until { Find-Named $app $type $like })) { throw "no '$like' shows" }
}

function Assert-Gone($app, $type, [string]$like) {
  if (-not (Wait-Until { -not (Find-Named $app $type $like) })) { throw "'$like' still shows" }
}

# A return shorter than one search of the tree goes unseen.
function Assert-StaysGone($app, $type, [string]$like) {
  Assert-Gone $app $type $like
  if (Wait-Until { Find-Named $app $type $like } 2) { throw "'$like' came back" }
}

function Press-Control($app, $type, [string]$like) {
  Assert-Found $app $type $like
  $control = @(Find-Named $app $type $like)[0]
  $control.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Assert-Rows($app, [int]$count) {
  $shown = Wait-Until { @(Find-Named $app $types::Button 'Menu of *').Count -eq $count }
  if (-not $shown) { throw "Home does not show $count devices" }
}

# What has the focus on each drawing, by the first pattern that matches its name.
$connections = 'Bluetooth', 'Logitech Unifying', 'NuPhy 2.4G'
$focuses = @(
  @('plug-in', 'My board is plugged in but not found'),
  @('not-found', 'Try these in order'),
  @('starting', 'Getting ready'),
  @('boards*', 'Pro Micro'),
  @('access*', 'Download'),
  @('set-up-which', 'Pro Micro. *'),
  @('set-up-chosen', 'Pro Micro. *'),
  @('set-up-*', 'Set Up'),
  @('update-app', 'Download'),
  @('update*', 'Update'),
  @('writing-update', 'Updating the dongle'),
  @('writing-*', 'Setting up the board'),
  @('failed-update-unplugged', 'Back'),
  @('failed-setup-not-back', 'Back'),
  @('failed-*', 'Try Again'),
  @('cant-use*', 'Download'),
  @('cant-list', 'Can?t look for boards'),
  @('ended*', 'Close'),
  @('connection-in-use-bluetooth', 'Bluetooth'),
  @('connection-in-use-unifying', 'Logitech Unifying'),
  @('connection-in-use-nuphy', 'NuPhy 2.4G'),
  @('connection-stops-six', 'Bluetooth'),
  # A connection's focus stays on the one chosen as the page opened, or goes to the one chosen
  # right after.
  @('connection-*', $connections),
  @('switching-*', 'Changing the connection'),
  @('switch-*-missing', 'Back'),
  @('switch-*', 'Try Again'),
  @('pair-code*', 'Type 4, 8, 2, 9, 1, 3 on *'),
  @('pair-clicks*', 'Click right, left, left, *'),
  @('pair-connecting-*', 'Connecting to *'),
  @('pair-replaces*', 'Continue'),
  @('pair-help-bluetooth', 'Listen Again'),
  @('pair-help-*', 'Try Again'),
  @('pair-full-*', 'Back'),
  @('pair-ran-out-*', 'Try Again'),
  @('pair-failed-*', 'Try Again'),
  @('pair-refused-*', 'Try Again'),
  @('pair-found*', 'Pair your device'),
  @('pair-*-bluetooth', 'Pair your device'),
  @('pair-*-unifying', 'Pair your Logitech device'),
  @('pair-*-nuphy', 'Pair your NuPhy keyboard'),
  @('try-mouse*', 'Done'),
  @('try-*', 'Type here'),
  @('home-empty*', 'Add Device'),
  @('home-forgetting', 'MX Keys. Forgetting*'),
  @('home-forget', 'Cancel'),
  @('home-forget-*', @('Hide details', 'Try Again', 'Cancel')),
  @('home-no-name', 'Mouse. Connected.'),
  @('home-long-name', 'Ergonomic Keyboard K860X. Connected, charging.'),
  @('home-radio', 'MX Keys. Not connected.'),
  @('home-*', 'MX Keys. Connected.')
)

function Get-Expected([string]$drawing) {
  foreach ($focus in $focuses) {
    if ($drawing -like $focus[0]) { return $focus }
  }
}

function Test-Like([string]$name, [string[]]$patterns) {
  @($patterns | Where-Object { $name -like $_ }).Count -gt 0
}

# Windows gives the focus to the first control by itself, which may be another of the same name in
# the row above the page.
function Assert-Focused($app, [string[]]$expected) {
  $topRow = 60
  $rect = New-Object 'Native.Window+Rect'
  $null = [Native.Window]::GetWindowRect($app.MainWindowHandle, [ref]$rect)
  $seen = @{ Name = 'nothing in the window' }
  $found = Wait-Until {
    $focused = $automation::FocusedElement
    if (-not $focused -or $focused.Current.ProcessId -ne $app.Id) { return $false }
    $name = $focused.Current.Name
    $inPage = $focused.Current.BoundingRectangle.Top - $rect.Top -gt $topRow
    $seen.Name = if ($inPage) { "'$name'" } else { "'$name' above the page" }
    $inPage -and (Test-Like $name $expected)
  } 3
  if (-not $found) { throw "the focus is on $($seen.Name), not on '$($expected -join "' or '")'" }
  "        focus: $($seen.Name)"
}

function Find-Cached($root, $condition) {
  $request = New-Object System.Windows.Automation.CacheRequest
  $read = $automation::NameProperty, $automation::ControlTypeProperty,
    $automation::ClassNameProperty, $automation::BoundingRectangleProperty
  $read | ForEach-Object { $request.Add($_) }
  $active = $request.Activate()
  try {
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
  } finally {
    $active.Dispose()
  }
}

function Assert-Named($app) {
  $window = $automation::FromHandle($app.MainWindowHandle)
  $wanted = $types::Button, $types::RadioButton, $types::Hyperlink, $types::Edit, $types::Group
  $each = $wanted | ForEach-Object { Get-Condition $automation::ControlTypeProperty $_ }
  $any = [System.Windows.Automation.OrCondition]::new(
    [System.Windows.Automation.Condition[]]$each)
  $titleBar = $window.FindFirst([System.Windows.Automation.TreeScope]::Children,
    (Get-Condition $automation::ControlTypeProperty $types::TitleBar))
  $notOfPage = @{}
  if ($titleBar) {
    foreach ($control in Find-Cached $titleBar $any) {
      $notOfPage[$control.GetRuntimeId() -join '.'] = $true
    }
  }
  $named = 0
  foreach ($control in Find-Cached $window $any) {
    if ($notOfPage[$control.GetRuntimeId() -join '.']) { continue }
    $about = $control.Cached
    if ($about.Name) {
      $named++
    } elseif ($about.ControlType -ne $types::Group -and $about.ClassName -ne 'RepeatButton') {
      # Repeat buttons are the parts of a scroll bar.
      throw "a $($about.ControlType.ProgrammaticName) at $($about.BoundingRectangle) has no name"
    }
  }
  if (-not $named) { throw 'the page has no control with a name' }
}

function Test-CloseGray($app) {
  $close = 0xF060
  $grayed = 0x1
  $menu = [Native.Window]::GetSystemMenu($app.MainWindowHandle, $false)
  $state = [Native.Window]::GetMenuState($menu, $close, 0)
  if ($state -eq [uint32]::MaxValue) { throw 'the window menu has no Close' }
  ($state -band $grayed) -ne 0
}

# Most of the time a window takes goes on starting it.
$atOnce = 16
$list = Join-Path $Out 'names.txt'
$listing = Start-Program $screens @('--names', "`"$list`"")
if (-not $listing.WaitForExit(30000) -or $listing.ExitCode -ne 0) {
  throw 'screens.exe did not list its drawings'
}
$names = Get-Content $list
Check 'Each drawing has an expected focus, and each expectation a drawing' {
  $used = foreach ($name in $names) {
    $expected = Get-Expected $name
    if (-not $expected) { throw "none for $name" }
    $expected[0]
  }
  foreach ($focus in $focuses) {
    if ($focus[0] -notin $used) { throw "no drawing for $($focus[0])" }
  }
}
$clock = [System.Diagnostics.Stopwatch]::StartNew()
$drawings = foreach ($name in $names) {
  foreach ($look in 'light', 'dark') { [pscustomobject]@{ Name = $name; Look = $look; App = $null } }
}
Remove-Item $list
for ($first = 0; $first -lt $drawings.Count; $first += $atOnce) {
  $batch = $drawings[$first..([Math]::Min($first + $atOnce, $drawings.Count) - 1)]
  foreach ($drawing in $batch) {
    $drawing.App = Start-Program $screens @($drawing.Name, $drawing.Look)
  }
  Wait-Windows $batch.App
  Start-Sleep -Milliseconds 700
  foreach ($drawing in $batch) {
    Check "Picture of $($drawing.Name) in $($drawing.Look)" {
      Assert-Shown $drawing.App
      Save-Picture $drawing.App (Join-Path $Out "$($drawing.Name)-$($drawing.Look).png")
      Assert-Shown $drawing.App
    }
    # Both looks have the same controls.
    if ($drawing.Look -eq 'light') {
      Check "Focus and names of $($drawing.Name)" {
        Assert-Shown $drawing.App
        Set-Foreground $drawing.App
        $expected = Get-Expected $drawing.Name
        Assert-Focused $drawing.App $expected[1]
        Assert-Named $drawing.App
      }
    }
  }
  # Together, since a window that closes fades out over the ones still to be taken.
  $batch.App | ForEach-Object { Stop-Program $_ }
}
"The pictures took $([int]$clock.Elapsed.TotalSeconds) seconds"
$clock.Restart()

$escape = 0x1B

function Check-Screen([string]$name, [string[]]$arguments, [scriptblock]$closing) {
  $app = Start-Program $screens $arguments
  Check $name {
    Wait-Ready $app
    & $closing $app
  }
  Stop-Program $app
}

Check-Screen 'Home closes' @('home-three', 'light') ${function:Assert-Closes}
Check-Screen 'Home with a question closes' @('home-forget', 'light') ${function:Assert-Closes}
Check-Screen 'A menu stays open while the levels change, and Escape closes only it' @(
  'home-three', 'light', '--live') {
  param($app)
  Set-Foreground $app
  Assert-Rows $app 3
  Press-Control $app $types::Button 'Menu of *'
  Assert-Found $app $types::MenuItem 'Forget*'
  Start-Sleep 3
  if (-not (Find-Named $app $types::MenuItem 'Forget*')) { throw 'the menu closed by itself' }
  Press-Key $escape
  Assert-Gone $app $types::MenuItem 'Forget*'
  Start-Sleep 1
  Assert-Rows $app 3
}
Check-Screen 'A question stays closed once answered' @('home-forget', 'light') {
  param($app)
  Set-Foreground $app
  Press-Control $app $types::Button 'Cancel'
  Assert-StaysGone $app $types::Button 'Cancel'
  Assert-Rows $app 2
  Press-Control $app $types::Button 'Menu of *'
  Press-Control $app $types::MenuItem 'Forget*'
  Press-Control $app $types::Button 'Forget'
  Assert-StaysGone $app $types::Button 'Cancel'
  Assert-Rows $app 1
}
Check-Screen 'A forgotten device gives the focus to the first' @('home-three', 'light') {
  param($app)
  Set-Foreground $app
  Assert-Rows $app 3
  $menu = @(Find-Named $app $types::Button 'Menu of *')[-1]
  $menu.SetFocus()
  Press-Control $app $types::Button $menu.Current.Name
  Press-Control $app $types::MenuItem 'Forget*'
  Press-Control $app $types::Button 'Forget'
  Assert-Rows $app 2
  Assert-Focused $app 'MX Keys. Connected.'
}
Check-Screen 'Escape goes back from a page that just opened' @('home-one', 'light') {
  param($app)
  Set-Foreground $app
  Press-Control $app $types::Button 'Add Device'
  Assert-Found $app $types::Button 'Back'
  Assert-Focused $app 'Pair your device'
  Press-Key $escape
  Assert-Gone $app $types::Button 'Back'
  Assert-Rows $app 1
}
$writing = Start-Program $screens @('writing-setup', 'light')
$asked = [System.Diagnostics.Stopwatch]::new()
Check 'Writing takes a request to close' {
  Wait-Ready $writing
  Request-Close $writing
  $asked.Start()
}
# Runs while the first is watched, as it needs neither the keyboard nor the foreground.
$writes = 5
Check-Screen 'Writing closes once it ends' @('writing-setup', 'light', '--writing-ends', $writes) {
  param($app)
  if (-not (Test-CloseGray $app)) { throw 'Close is not gray during the write' }
  Request-Close $app
  Assert-StaysOpen $app (1000 * ($writes + 1))
  if (Test-CloseGray $app) { throw 'Close is still gray after the write' }
  Assert-Closes $app
}
Check 'Writing refuses to close' {
  if (-not $asked.IsRunning) { throw 'it was not asked to close' }
  Assert-StaysOpen $writing ([Math]::Max(0, 8000 - $asked.ElapsedMilliseconds))
}
Stop-Program $writing

Check 'The program has its name and version' {
  $about = (Get-Item $program).VersionInfo
  $version = $archive[0].BaseName -replace '^spare-dongle-app-(.+)-x86_64-windows$', '$1'
  $expected = [ordered]@{
    ProductName = 'SpareDongle'; FileDescription = 'SpareDongle'; ProductVersion = $version
  }
  foreach ($field in $expected.Keys) {
    if ($about.$field -ne $expected[$field]) {
      throw "its $field is '$($about.$field)', not '$($expected[$field])'"
    }
  }
}
$running = Start-Program $program
Check 'The window has its icon' {
  Wait-Shown $running
  $getIcon = 0x7F
  foreach ($size in @{ Name = 'small'; Id = 0 }, @{ Name = 'big'; Id = 1 }) {
    $set = Wait-Until {
      [Native.Window]::SendMessage(
        $running.MainWindowHandle, $getIcon, [IntPtr]$size.Id, [IntPtr]::Zero) -ne [IntPtr]::Zero
    }
    if (-not $set) { throw "the window has no $($size.Name) icon" }
  }
}
Check 'A second start brings the window back' {
  Wait-Shown $running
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
  if (-not (Wait-Until { -not [Native.Window]::IsIconic($window) })) {
    throw 'the first is still minimized'
  }
}
Check 'The app closes' {
  Assert-Closes $running
}
Stop-Program $running
Check 'The program alone says to unzip the whole folder' {
  $lone = Join-Path (New-Item -ItemType Directory (Join-Path $unpacked 'alone')) 'SpareDongle.exe'
  Copy-Item $program $lone
  $app = Start-Program $lone
  try {
    Wait-Shown $app
    $messageBoxText = 0xFFFF
    $says = New-Object System.Text.StringBuilder 1024
    $null = [Native.Window]::GetDlgItemTextW(
      $app.MainWindowHandle, $messageBoxText, $says, $says.Capacity)
    if ("$says" -notlike '*unzip the whole folder*') {
      throw "'$($app.MainWindowTitle)' says '$says'"
    }
    $whole = Start-Program $program
    try {
      Wait-Shown $whole
      Assert-Closes $whole
    } finally {
      Stop-Program $whole
    }
    Assert-Closes $app
  } finally {
    Stop-Program $app
  }
}
Remove-Item -Recurse $unpacked -ErrorAction SilentlyContinue
"The rest took $([int]$clock.Elapsed.TotalSeconds) seconds"

if ($failed.Count) {
  "$($failed.Count) failed: $($failed -join ', ')"
  exit 1
}
