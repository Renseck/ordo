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
Set-Location (Join-Path $env:USERPROFILE 'Documents\GitHub\ordo')
ordo_gate branch (git branch --show-current)
ordo_gate changed_files (@(git status --porcelain).Count)
ordo_gate main (git rev-parse main)
ordo_gate main_by_git ((git ls-remote origin refs/heads/main) -split '\s')[0]
ordo_gate main_by_gh (gh api repos/owner/repo/branches/main --jq .commit.sha)
