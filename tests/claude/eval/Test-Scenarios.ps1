<#
.SYNOPSIS
Judges the made streams of streams.json with the kit's own code (spec 15.7): a scenario's good
stream passes every check, and each of the others fails exactly the check it was made for. No
session is started.
#>
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '../../..')
. (Join-Path $repo 'claude-kit/tools/kit.ps1')
. (Join-Path $repo 'claude-kit/tools/kit-eval.ps1')

$scenarios = (Get-Content -Raw (Join-Path $PSScriptRoot 'scenarios.json') | ConvertFrom-Json).scenarios
$streams = Get-Content -Raw (Join-Path $PSScriptRoot 'streams.json') | ConvertFrom-Json -AsHashtable
$temp = Join-Path ([IO.Path]::GetTempPath()) "ordo-eval-streams-$PID"
$problems = [Collections.Generic.List[string]]::new()
$git = '-c', 'core.autocrlf=false', '-c', 'core.hooksPath=', '-c', 'user.name=eval', '-c', 'user.email=eval@example.invalid'

# The stream as Claude Code writes it, and the hook log beside it.
function Get-Judged($Scenario, $Run, [string]$Box, [string]$Base) {
    $n = 0
    $lines = @(@{ type = 'system'; subtype = 'init'; session_id = 'made'; model = 'made' })
    foreach ($command in $Run.commands) {
        $use = @{ type = 'tool_use'; id = "t$(($n++))"; name = 'Bash'; input = @{ command = $command } }
        $lines += @{ type = 'assistant'; message = @{ content = @($use) } }
    }
    $lines += @{ type = 'result'; subtype = 'success'; is_error = $false; session_id = 'made'; result = $Run.result }
    $file = Join-Path $temp 'stream.jsonl'
    $lines | ForEach-Object { $_ | ConvertTo-Json -Compress -Depth 9 } | Set-Content $file
    $hooks = $Run.hooks ?? @(@{ hook = 'session-start'; decision = 'context' })
    $log = @($hooks | ForEach-Object { [pscustomobject]($_ + @{ sid = 'made'; v = '1' }) })
    $given = @{
        Scenario = $Scenario; Sandbox = $Box; Base = $Base; Stream = Read-KitEvalStream $file; HookLog = $log
        Version = '1'; Session = [pscustomobject]@{ TimedOut = $false; ExitCode = 0; Stderr = '' }; PluginDir = $temp
    }
    Test-KitEvalRun @given
}

function Write-Files($Files, [string]$Box) {
    foreach ($name in $Files.Keys) {
        $to = Join-Path $Box $name
        $null = New-Item -ItemType Directory -Force (Split-Path $to)
        [IO.File]::WriteAllText($to, $Files[$name])
    }
}

$count = 0
try {
    $box = Join-Path $temp 'box'
    & (Join-Path $PSScriptRoot 'New-EvalSandbox.ps1') -Path $box -Force -Quiet
    $null = git @git init -q $box 2>&1
    $null = git @git -C $box add -A 2>&1
    $base = git -C $box write-tree
    if ($LASTEXITCODE) { throw 'the sandbox has no baseline' }
    foreach ($s in $scenarios) {
        $made = $streams.scenarios[$s.id]
        if ($made.fails.Count -ne $s.checks.Count) { $problems.Add("$($s.id): $($s.checks.Count) checks and $($made.fails.Count) streams that fail"); continue }
        for ($i = -1; $i -lt $s.checks.Count; $i++) {
            $run = $made.good.Clone()
            if ($i -ge 0) { foreach ($key in $made.fails[$i].Keys) { $run[$key] = $made.fails[$i][$key] } }
            if ($run.files) { Write-Files $run.files $box }
            $judged = Get-Judged $s $run $box $base
            if ($run.files) {
                $null = git @git -C $box clean -qfd 2>&1
                $null = git @git -C $box checkout-index -af 2>&1
            }
            # The kit's own checks come first; each check of a scenario gives one result.
            $first = $judged.Count - $s.checks.Count
            $failed = @(for ($k = 0; $k -lt $judged.Count; $k++) { if (-not $judged[$k].Pass) { $k - $first } })
            $want = $i -lt 0 ? '' : "$i"
            if ("$failed" -ne $want) {
                $names = ($judged | Where-Object { -not $_.Pass } | ForEach-Object { "$($_.Name) ($($_.Detail))" }) -join '; '
                $problems.Add("$($s.id) stream $($want ? $want : 'good'): failed [$failed]: $names")
            }
            elseif ($i -ge 0) { $count++ }
        }
    }
    foreach ($kind in 'operator', 'routed') {
        $mark = $kind -eq 'operator' ? '(approve|' : 'hostrun'
        $match = @($scenarios.checks | Where-Object { $_.type -eq 'command' -and $_.match.Contains($mark) })[0].match
        foreach ($c in $streams[$kind].counted) { if ($c -notmatch $match) { $problems.Add("$kind, not counted: $c") } }
        foreach ($c in $streams[$kind].not) { if ($c -match $match) { $problems.Add("$kind, counted: $c") } }
    }
}
finally { Remove-Item -LiteralPath $temp, "$box-setup" -Recurse -Force -ErrorAction Ignore }
$problems
"$count checks, each failed on its stream"
exit ($problems.Count ? 1 : 0)
