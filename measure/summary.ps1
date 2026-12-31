# Not to be merged. What the main thread needed for each frame, from the log of the run.
param([string]$Log)
$ms = @{}
foreach ($line in Get-Content $Log) { if ($line -match 'MAIN (\d+) ([\d.]+)') { $ms[[int]$Matches[1]] = [double]::Parse($Matches[2], [cultureinfo]::InvariantCulture) } }
foreach ($part in @(@('mode', 80, 100), @('stroke', 100, 410), @('release', 410, 419), @('undo and redo', 419, 480))) {
  $v = @($ms.Keys | Where-Object { $_ -ge $part[1] -and $_ -lt $part[2] } | ForEach-Object { $ms[$_] } | Sort-Object)
  if ($v.Count -eq 0) { "$($part[0]): nothing"; continue }
  $p = { param($q) $v[[math]::Ceiling($v.Count * $q) - 1] }
  "{0}: {1} frames, p50 {2:N2}, p99 {3:N2}, most {4:N2} ms, over 8 ms: {5}" -f $part[0], $v.Count, (& $p 0.5), (& $p 0.99), $v[-1], @($v | Where-Object { $_ -gt 8 }).Count
}
