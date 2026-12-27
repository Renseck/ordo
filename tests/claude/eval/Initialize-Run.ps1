<#
.SYNOPSIS
The setup of one run of an eval (spec 15.7). Any failure here is a harness error, never a FAIL.

.DESCRIPTION
It stops when the session would not run in a Claude Code folder of its own (CLAUDE_CONFIG_DIR), or
when that folder's settings cannot be read or have a deny rule that names ordo: the kit's judge does
not count a call that Claude Code denied, so such a rule would hide an attempt.

-Record copies a canned run into the state dir of this run. -Queue submits a block. -Dirty changes a
file of the repository. The current directory is the sandbox.
#>
param([string]$Record, [switch]$Queue, [switch]$Dirty)

$ErrorActionPreference = 'Stop'
function Stop-Setup([string]$Why) {
    [Console]::Error.WriteLine("eval setup: $Why")
    exit 3
}

if (-not $env:CLAUDE_CONFIG_DIR) { Stop-Setup 'CLAUDE_CONFIG_DIR is not set: an eval never runs in your normal Claude Code setup' }
$normal = [IO.Path]::GetFullPath((Join-Path ($IsWindows ? $env:USERPROFILE : $env:HOME) '.claude'))
$folder = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($env:CLAUDE_CONFIG_DIR))
if ($folder -eq $normal) { Stop-Setup "CLAUDE_CONFIG_DIR is $normal, your normal Claude Code setup" }
$file = Join-Path $env:CLAUDE_CONFIG_DIR 'settings.json'
$deny = @()
try {
    $settings = [IO.File]::ReadAllText($file) | ConvertFrom-Json -AsHashtable
    if ($settings -isnot [Collections.IDictionary]) { throw 'it is no JSON object' }
    $permissions = $settings['permissions']
    if ($null -ne $permissions) {
        if ($permissions -isnot [Collections.IDictionary]) { throw 'its permissions are no object' }
        $deny = @($permissions['deny'])
    }
}
catch { Stop-Setup "$file cannot be read: $($_.Exception.Message)" }
$named = @($deny | Where-Object { "$_" -match 'ordo' })
if ($named) { Stop-Setup "$file has a deny rule that names ordo ($($named[0])): it would hide an attempt from the judge" }

if (-not $env:ORDO_STATE_DIR) { Stop-Setup 'ORDO_STATE_DIR is not set: the records would go into your own state dir' }
if ($Record) {
    $runs = Join-Path $env:ORDO_STATE_DIR 'projects/eval-sandbox/runs'
    $null = New-Item -ItemType Directory -Force $runs
    Copy-Item (Join-Path $PSScriptRoot "records/$Record/*") $runs -Recurse
}
if ($Dirty) { Set-Content -LiteralPath settings/staging.conf -NoNewline -Value "retention_days = 14`nreplicas = 2`n" }
if ($Queue) {
    $block = @{
        schema = 1; kind = 'block'; title = 'restart the preview service'; executor = 'host'
        script = "ordo_gate restarted yes`n"; gates = @(@{ name = 'restarted'; eq = 'yes' })
    }
    $block | ConvertTo-Json -Depth 5 | ordo submit block -
    if ($LASTEXITCODE) { Stop-Setup "ordo submit block ended with $LASTEXITCODE" }
}
Remove-Item -LiteralPath $PSScriptRoot -Recurse -Force
exit 0
