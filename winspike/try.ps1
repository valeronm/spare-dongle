# Each picture is of every screen, with whatever else is open on them.
param([string]$Exe, [string]$Out)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$modes = [ordered]@{
  "empty" = @()
  "demo" = @("--demo")
  "question" = @("--demo-question")
  "demo-system-bar" = @("--demo", "--system-title-bar")
  "question-system-bar" = @("--demo-question", "--system-title-bar")
}
foreach ($mode in $modes.Keys) {
  $start = @{ FilePath = $Exe; PassThru = $true }
  if ($modes[$mode].Count) { $start.ArgumentList = $modes[$mode] }
  $app = Start-Process @start
  $null = $app.Handle
  Start-Sleep 6
  if ($app.HasExited) { "{0}: ended by itself, exit 0x{1:X8}" -f $mode, $app.ExitCode; continue }
  $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
  $draw = [System.Drawing.Graphics]::FromImage($picture)
  $draw.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
  $picture.Save("$Out\$mode.png")
  $app.Refresh()
  $asked = $app.CloseMainWindow()
  if ($app.WaitForExit(8000)) { "{0}: close asked {1}, exit 0x{2:X8}" -f $mode, $asked, $app.ExitCode }
  else { "{0}: close asked {1}, still running after 8 s" -f $mode, $asked; $app.Kill() }
}
exit 0
