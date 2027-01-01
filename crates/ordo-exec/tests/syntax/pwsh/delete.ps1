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
# A step of ordo does not get this variable, and planrun needs it too.
$env:LOCALAPPDATA = Join-Path $env:USERPROFILE 'AppData\Local'
$base = Join-Path $env:LOCALAPPDATA 'planrun'; $scratch = Join-Path $base 'scratch'; $archive = Join-Path $base 'ordo-archive'
$stems = '2026-12-29-p7-tty-reader', '2026-12-30-clear-terminal', '2026-12-30-p8-sensitive-artifacts', '2026-12-31-faster-ci',
    '2026-12-31-faster-loop', '2026-12-31-queue-sound', '2027-01-01-ci-windows'
$branches = [ordered]@{ 'review/trial-ci' = '0123456789abcdef0123456789abcdef01234567'; 'review/trial-pwsh' = '0123456789abcdef0123456789abcdef01234567' }
Set-Location (Join-Path $env:USERPROFILE 'Documents\GitHub\ordo')

# First the checks; nothing is deleted before all of them pass.
$list = Join-Path $archive 'complete-2027-01-01.json'
if ((Get-FileHash $list).Hash -cne '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef') { throw 'nothing was deleted: the list of the archive changed' }
foreach ($f in Get-Content -Raw $list | ConvertFrom-Json) {
    if ((Get-FileHash -LiteralPath (Join-Path $archive $f.scratch $f.name)).Hash -cne $f.sha256) { throw "nothing was deleted: the archive lacks $($f.scratch)/$($f.name)" }
}
foreach ($stem in $stems) {
    $clone = Join-Path $scratch "ordo-$stem\clone"
    if ((Test-Path $clone) -and (git -C $clone status --porcelain)) { throw "nothing was deleted: $stem has changes that are not committed" }
}

foreach ($stem in $stems) {
    if (-not (Test-Path (Join-Path $scratch "ordo-$stem"))) { continue }
    planrun scratch prune --plan $stem --apply
    if ($LASTEXITCODE) { throw "planrun could not delete $stem; the ones before it are gone" }
}
# A branch that moved meanwhile is not deleted.
foreach ($b in $branches.GetEnumerator()) {
    $at = (git ls-remote origin "refs/heads/$($b.Key)") -split '\s' | Select-Object -First 1
    if (-not $at) { continue }
    if ($at -cne $b.Value) { throw "$($b.Key) moved to $at and was not deleted; the scratches are gone" }
    gh api -X DELETE "repos/owner/repo/git/refs/heads/$($b.Key)"
}
git fetch --quiet --prune origin

ordo_gate scratches_left @($stems | Where-Object { Test-Path (Join-Path $scratch "ordo-$_") }).Count
ordo_gate branches_on_github ((git ls-remote --heads origin | ForEach-Object { ($_ -split '\s')[1] }) -join ' ')
ordo_gate archive_there (Test-Path $list)
ordo_gate changed_files @(git status --porcelain).Count
ordo_info free_gb ([Math]::Round((Get-PSDrive C).Free / 1GB))
