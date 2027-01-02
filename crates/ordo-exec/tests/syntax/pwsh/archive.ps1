$env:ORDO_RUN_ID = 'r-1'
$env:ORDO_STEP_ID = 'block'
$env:ORDO_NONCE = '0123456789abcdef0123456789abcdef'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
function ordo__emit([string]$Kind, [string]$Name, [string]$Value) {
  if ($Name -cnotmatch '^[a-z][a-z0-9_.]*$') { throw "ordo: bad name $Name" }
  if ($Value.Contains("`n")) { throw "ordo: newline in value of $Name" }
  [Console]::Out.WriteLine("::$Kind $env:ORDO_NONCE $Name=$Value")
}
function ordo_gate([string]$Name, [string]$Value) { ordo__emit gate $Name $Value }
function ordo_info([string]$Name, [string]$Value) { ordo__emit info $Name $Value }
function ordo_set([string]$Name, [string]$Value) { ordo__emit set $Name $Value }
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
# --- step script ---
$base = "$env:USERPROFILE\AppData\Local\planrun"; $main = "$env:USERPROFILE\Documents\GitHub\ordo"
$archive = "$base\ordo-archive"; $mark = "$archive\complete.json"
$scratches = 'ordo-p3-1-repairs', 'ordo-p3-2-line-mode', 'ordo-p3-3-console', 'ordo-p4-1-repairs', 'ordo-p4-2-claude-integration', 'ordo-p5-1-release',
    'ordo-2026-12-28-p5-2-pull-requests', 'ordo-2026-12-28-p5-3-closing', 'ordo-2026-12-29-p6-daily-use', 'ordo-2026-12-29-p6-gate',
    'ordo-2026-12-29-p6-draft-rc2', 'ordo-2026-12-29-p6-closing'
# Not copied: made clones and unpacked releases, binaries, release archives. The three clones are handled on their own.
$not = '^drafts\\(try|public\\mirror|p5\\x)\\|^(win|linux|draft\\[lw])\\|(^|\\)__pycache__\\|\.(exe|pkl)$|(^|\\)ordo-v[^\\]*\.(zip|tar\.gz)$'
$clones = 'clone', 'retro', 'drafts\closing'
if (Test-Path $mark) { throw 'the archive is complete already; nothing was changed' }
foreach ($s in $scratches) { if (-not (Test-Path "$base\scratch\$s")) { throw "$s is not there; nothing was copied" } }
$inMain = [Collections.Generic.HashSet[string]]@(git -C $main rev-list origin/main)
$all = foreach ($s in $scratches) {
    $from = "$base\scratch\$s"; $to = "$archive\$s"; $bundles = @()
    $null = New-Item -ItemType Directory -Force $to
    $files = @(Get-ChildItem -LiteralPath $from -Force | Where-Object Name -NotIn 'clone', 'r', 'retro' |
            ForEach-Object { if ($_.PSIsContainer) { Get-ChildItem -LiteralPath $_.FullName -File -Recurse -Force } else { $_ } } |
            ForEach-Object { $_.FullName.Substring($from.Length + 1) } | Where-Object { $_ -notlike 'drafts\closing\*' })
    $names = @($files | Where-Object { $_ -notmatch $not })
    $files | Where-Object { $_ -match $not } | ForEach-Object { ($_ -split '\\' | Select-Object -First 3) -join '\' } | Group-Object |
        ForEach-Object { Write-Host "left out: $s\$($_.Name) ($($_.Count))" }
    foreach ($c in $clones | Where-Object { Test-Path "$from\$_\.git" }) {
        $names += @(git --no-optional-locks -c core.quotePath=false -C "$from\$c" status --porcelain --no-renames -uall |
                ForEach-Object { "$c\" + $_.Substring(3).Trim('"').Replace('/', '\') })
        if (Test-Path "$from\$c\target\dev") { $names += @(Get-ChildItem "$from\$c\target\dev" -File -Recurse -Force | ForEach-Object { $_.FullName.Substring($from.Length + 1) }) }
        $refs = @(git -C "$from\$c" for-each-ref '--format=%(objectname) %(refname)' refs/heads | Where-Object { -not $inMain.Contains($_.Split(' ')[0]) } | ForEach-Object { $_.Split(' ')[1] })
        if (-not $refs) { continue }
        $since = @(git -C "$from\$c" rev-list @refs).Where({ $inMain.Contains($_) }, 'First')
        if (-not $since) { throw "$s\${c}: no commit of main below its branches" }
        $bundle = "$($c.Replace('\', '-')).bundle"; $bundles += $bundle
        $null = git -C "$from\$c" bundle create -q "$to\$bundle" @refs --not $since[0]
        $null = git -C $main bundle verify -q "$to\$bundle"
        Write-Host "bundle: $s\$bundle has $($refs -join ', ')"
    }
    foreach ($name in $names) {
        $null = New-Item -ItemType Directory -Force (Split-Path "$to\$name")
        Copy-Item -LiteralPath "$from\$name" -Destination "$to\$name" -Force
        if ((Get-FileHash -LiteralPath "$from\$name").Hash -ne (Get-FileHash -LiteralPath "$to\$name").Hash) { throw "the copy differs: $s\$name" }
    }
    $there = @(Get-ChildItem -LiteralPath $to -File -Recurse -Force)
    if (-not $there -or $there.Count -ne $names.Count + $bundles.Count) { throw "$to has $($there.Count) files, expected $($names.Count + $bundles.Count)" }
    ordo_info ('s_' + ($s -replace '[^a-z0-9]', '_')) ('{0} files, {1:n2} MB, {2} bundles' -f $there.Count, (($there | Measure-Object Length -Sum).Sum / 1MB), $bundles.Count)
    $there | ForEach-Object { [pscustomobject]@{ scratch = $s; name = $_.FullName.Substring($to.Length + 1); sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash } }
}
$bad = @($all | Where-Object { (Get-FileHash -LiteralPath "$archive\$($_.scratch)\$($_.name)").Hash -ne $_.sha256 })
$extra = @(Get-ChildItem $archive -File -Recurse -Force).Count - @($all).Count
if ($bad -or $extra) { throw "the archive is not whole: $($bad.Count) files differ, $extra are not listed" }
ConvertTo-Json @($all) | Set-Content $mark
$read = @(Get-Content $mark -Raw | ConvertFrom-Json)
ordo_gate scratches @($read.scratch | Sort-Object -Unique).Count
ordo_gate bad_hashes $bad.Count
ordo_gate not_listed (@(Get-ChildItem $archive -File -Recurse -Force).Count - 1 - $read.Count)
ordo_gate sources_there @($scratches | Where-Object { Test-Path "$base\scratch\$_" }).Count
ordo_info files $read.Count
