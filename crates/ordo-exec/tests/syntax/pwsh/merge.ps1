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
$repo = 'owner/repo'; $n = 40; $commit = '0123456789abcdef0123456789abcdef01234567'
Set-Location (Join-Path $env:USERPROFILE 'Documents\GitHub\ordo')
function Get-Pr { gh pr view $n --repo $repo --json state,isDraft,baseRefName,headRefOid,mergeStateStatus,mergeCommit,statusCheckRollup | ConvertFrom-Json }
if ((git branch --show-current) -cne 'main') { throw 'nothing was merged: the clone is not on main' }
if (git status --porcelain) { throw 'nothing was merged: the clone has changes that are not committed' }
if ([int](git rev-list --count origin/main..main)) { throw 'nothing was merged: main has commits that GitHub does not have' }
$pr = Get-Pr
if ($pr.headRefOid -cne $commit) { throw "nothing was merged: the pull request is at $($pr.headRefOid)" }
if ($pr.state -ne 'MERGED') {
    if ($pr.state -ne 'OPEN' -or $pr.isDraft -or $pr.baseRefName -ne 'main') { throw "nothing was merged: $($pr.state), draft $($pr.isDraft), for $($pr.baseRefName)" }
    foreach ($job in 'check (windows-latest)', 'check (ubuntu-latest)', 'musl') {
        $is = @($pr.statusCheckRollup | Where-Object name -eq $job)
        if ($is.Count -lt 1 -or @($is | Where-Object conclusion -ne 'SUCCESS')) { throw "nothing was merged: $job is '$($is.conclusion -join ', ')'" }
    }
    if ($pr.mergeStateStatus -ne 'CLEAN') { throw "nothing was merged: GitHub says $($pr.mergeStateStatus)" }
    gh pr merge $n --repo $repo --merge --match-head-commit $commit
    $pr = Get-Pr
}
ordo_gate pr_state $pr.state
ordo_gate pr_head $pr.headRefOid
git pull --ff-only --quiet origin main
ordo_gate main_is_the_merge ((git rev-parse main) -ceq $pr.mergeCommit.oid)
ordo_gate main_tree (git rev-parse 'main^{tree}')
ordo_gate first_parent (git rev-parse 'main^1')
ordo_gate second_parent (git rev-parse 'main^2')
ordo_gate changed_files (@(git status --porcelain).Count)
ordo_info merge_commit $pr.mergeCommit.oid
