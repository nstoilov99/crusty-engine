# Not to be merged. For each step: the time since the one before it, median and most over the frames, wall and computing.
param([string]$Log, [int]$From = 0, [int]$To = 100000)
$cur = @(); $all = @{}; $order = @()
foreach ($line in Get-Content $Log) {
  if ($line -match 'STEP (.+) ([\d.]+) ([-\d.]+)$') { $cur += ,@($Matches[1], [double]$Matches[2], [double]$Matches[3]) }
  elseif ($line -match 'MAIN (\d+) ([\d.]+) ([-\d.]+)') {
    $n = [int]$Matches[1]; $cur += ,@('end', [double]$Matches[2], [double]$Matches[3])
    if ($n -ge $From -and $n -lt $To) {
      $w = 0; $c = 0
      foreach ($s in $cur) { if (-not $all.ContainsKey($s[0])) { $all[$s[0]] = @(); $order += $s[0] }
        $all[$s[0]] += ,@(($s[1] - $w), ($s[2] - $c)); $w = $s[1]; $c = $s[2] }
    }
    $cur = @()
  }
}
foreach ($name in $order) { $v = $all[$name]
  $wall = $v | ForEach-Object { $_[0] } | Sort-Object; $cpu = $v | ForEach-Object { $_[1] } | Sort-Object
  $wall = @($wall); $cpu = @($cpu); $m = [int][math]::Floor($wall.Count / 2)
  '{0,-22} {1,4} frames  wall p50 {2,7:n2} most {3,7:n2}   cpu p50 {4,7:n2} most {5,7:n2}' -f $name, $wall.Count, $wall[$m], $wall[-1], $cpu[$m], $cpu[-1]
}
