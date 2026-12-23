<#
The one way an agent runs cargo, repeats, WSL and CI pushes (D144). Own options come before the subcommand:

  dev.ps1 [-Because "<new hypothesis>"] [-Crash] [-MainClone] <subcommand>

  gate                      fmt, clippy for Windows and musl, tests, all --locked
  cargo ...                 one cargo command
  repeat -Test <name> -Count <n> -Question <text> [cargo test options, such as -p <crate>]
  debian <sh command>       in WSL Debian, in a folder of its own under /tmp
  push-review review/<x>    HEAD as a new branch on origin
  report                    minutes per task and per failing test

Everything is in the ledger target/dev/ledger.jsonl, every output in target/dev/logs.
#>
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$PSStyle.OutputRendering = 'PlainText'

function Stop-Dev([string]$Why) { Write-Host "dev: refused: $Why"; exit 3 }

# By hand: PowerShell would take cargo's -p and -- for its own.
$words = [Collections.Generic.List[string]]$args
$because = ''; $crash = $false; $mainClone = $false
while ($words.Count -and $words[0] -in '-Because', '-Crash', '-MainClone') {
    $option = $words[0]; $words.RemoveAt(0)
    if ($option -eq '-Crash') { $crash = $true }
    elseif ($option -eq '-MainClone') { $mainClone = $true }
    elseif ($words.Count) { $because = $words[0]; $words.RemoveAt(0) }
}
$sub = $words.Count ? $words[0] : 'help'
$rest = @($words | Select-Object -Skip 1)

$env:PATH = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$env:ORDO_REQUIRE_SHELLS = '1'
$root = git rev-parse --show-toplevel 2>$null
if (-not $root) { Stop-Dev "$PWD is in no git repository" }
$root = (Resolve-Path $root).Path
Write-Host "dev: $PWD at $(git rev-parse --short HEAD); registry PATH; ORDO_REQUIRE_SHELLS=1"

$dir = Join-Path $root 'target\dev'
$ledger = Join-Path $dir 'ledger.jsonl'

# The tree of HEAD with every uncommitted change, as git would write it.
function Get-Tree {
    $index = Join-Path ([IO.Path]::GetTempPath()) "ordo-dev-$PID.index"
    try {
        Copy-Item (git rev-parse --path-format=absolute --git-path index) $index
        $env:GIT_INDEX_FILE = $index
        git -C $root add -A 2>$null
        git write-tree
    }
    finally { $env:GIT_INDEX_FILE = $null; Remove-Item $index -ErrorAction Ignore }
}

function Read-Ledger { if (Test-Path $ledger) { Get-Content $ledger | ConvertFrom-Json } }

function Add-Ledger([hashtable]$Entry) {
    $subject = git log -1 --format=%s
    $task = $subject -match 'P\d+-T\d+' ? $Matches[0] : 'none'
    $Entry.at = Get-Date -Format o; $Entry.task = $task; $Entry.tree = $tree; $Entry.toolchain = $toolchain
    $Entry.because = $because; $Entry.crash = $crash
    $Entry | ConvertTo-Json -Compress -Depth 4 | Add-Content $ledger
}

# The failures that still count, per test. A later green gate on another tree settles one; on the same tree it is luck.
function Get-Failing {
    $all = @(Read-Ledger)
    $green = @($all | Where-Object { $_.command -eq 'gate' -and $_.exit -eq 0 })
    $open = foreach ($e in $all) {
        if ($green | Where-Object { $_.at -gt $e.at -and $_.tree -ne $e.tree }) { continue }
        foreach ($t in $e.failed) { [pscustomobject]@{ Test = $t; At = $e.at } }
    }
    $open | Group-Object Test | ForEach-Object {
        $first = ($_.Group.At | Measure-Object -Minimum).Minimum
        $aside = $_.Count -ge 3 -or ((Get-Date) - $first).TotalMinutes -ge 30
        [pscustomobject]@{ Test = $_.Name; Times = $_.Count; Aside = $aside }
    }
}

function Assert-Clone {
    $scratch = Join-Path $env:LOCALAPPDATA 'planrun\scratch\'
    if (-not $mainClone -and -not $root.StartsWith($scratch, 'OrdinalIgnoreCase')) { Stop-Dev "$root is no planrun scratch clone" }
}

# A command that failed on this tree does not run again without a new reason.
function Assert-Fresh([string]$Command, [string[]]$Filters) {
    foreach ($f in @(Get-Failing) | Where-Object Aside) {
        if (-not ($Filters | Where-Object { $_ -and $f.Test.Contains($_) })) { continue }
        Stop-Dev "SET ASIDE: $($f.Test). Report the evidence, the hypotheses and what is missing."
    }
    $before = @(Read-Ledger | Where-Object { $_.command -eq $Command -and $_.tree -eq $tree })
    if (-not $before -or $before[-1].exit -eq 0) { return }
    if ($crash) {
        if (-not $before[-1].toolCrash) { Stop-Dev 'the last run was no crash of rustc, clippy-driver or the linker' }
        if (@($before | Where-Object crash).Count -ge 2) { Stop-Dev 'two reruns after a crash are used up' }
        return
    }
    $last = $before[-1].log
    if (-not $because) { Stop-Dev "this failed on this tree ($last); change something, or give -Because `"<new hypothesis>`"" }
    if ($before.because -contains $because) { Stop-Dev 'that hypothesis had its run' }
}

# A new log; it exists even when the command says nothing.
function New-Log([string]$Name) {
    (New-Item (Join-Path $dir "logs\$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-$Name.log")).FullName
}

function Invoke-Cargo([string]$Name, [string[]]$Words) {
    $log = New-Log $Name
    & cargo @Words 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log | Write-Host
    [pscustomobject]@{ Name = $Name; Exit = $LASTEXITCODE; Log = $log }
}

function Complete-Run([string]$Command, [object[]]$Runs, [double]$Seconds) {
    $lines = @($Runs.Log | ForEach-Object { Get-Content $_ })
    $failed = @($lines | ForEach-Object { if ($_ -match '^test (.+?) \.\.\. FAILED') { $Matches[1] } } | Sort-Object -Unique)
    $broken = [bool]($Runs | Where-Object Exit -ne 0)
    $died = '(rustc|clippy-driver|link(er)?|rust-lld)\S*.*(0xc0000005|0xc000001d|0xc0000374|STATUS_[A-Z_]+)|LNK1103'
    $toolCrash = $broken -and -not $failed -and [bool]($lines -match $died)
    if ($toolCrash) { "$(Get-Date -Format s) $tree $Command" | Add-Content (Join-Path $dir 'crashes.txt') }
    $exit = $broken ? 1 : 0
    $logs = $Runs.Log -join ' '; $took = [Math]::Round($Seconds)
    Add-Ledger @{ command = $Command; exit = $exit; seconds = $took; failed = $failed; toolCrash = $toolCrash; log = $logs }
    $passed = 0; $lost = 0
    foreach ($line in $lines) {
        if ($line -match '^test result: \w+\. (\d+) passed; (\d+) failed') { $passed += $Matches[1]; $lost += $Matches[2] }
    }
    Write-Host "dev: exit $exit in $took s; $passed passed, $lost failed; log $logs"
    foreach ($f in @(Get-Failing) | Where-Object { $_.Aside -and $_.Test -in $failed }) {
        Write-Host "dev: SET ASIDE: $($f.Test) failed $($f.Times) times"
    }
    exit $exit
}

function Invoke-Gate {
    $done = Read-Ledger | Where-Object { $_.command -eq 'gate' -and $_.exit -eq 0 } |
        Where-Object { $_.tree -eq $tree -and $_.toolchain -eq $toolchain } | Select-Object -Last 1
    if ($done) { Write-Host "dev: gate passed for this tree at $($done.at); log $($done.log)"; exit 0 }
    Assert-Fresh 'gate' @()
    # Each in a target folder of its own: they need not wait for each other, nor fail on a program the human has open.
    $warnings = '--', '-D', 'warnings'
    $own = '--locked', '--target-dir', 'target/gate-test'
    $clippy = 'clippy', '--locked', '--all-targets'
    $check = @(
        , @('fmt', 'fmt', '--check')
        , (@('clippy-windows') + $clippy + @('--target-dir', 'target/gate-win') + $warnings)
        , (@('clippy-musl') + $clippy + @('--target', 'x86_64-unknown-linux-musl', '--target-dir', 'target/gate-musl') + $warnings)
        , (@('build', 'test') + $own + '--no-run')
    )
    $test = @(
        , (@('test-cli', 'test') + $own + @('--no-fail-fast', '-p', 'ordo-cli'))
        , (@('test-rest', 'test') + $own + @('--no-fail-fast', '--workspace', '--exclude', 'ordo-cli'))
    )
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $runs = @()
    foreach ($phase in $check, $test) {
        $runs += $phase | ForEach-Object -ThrottleLimit 4 -Parallel {
            $name, $words = $_
            $log = Join-Path $using:dir "logs\$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-gate-$name.log"
            $null = New-Item $log
            Set-Location $using:root
            & cargo @words *> $log
            [pscustomobject]@{ Name = $name; Exit = $LASTEXITCODE; Log = $log }
        }
        if ($runs | Where-Object Exit -ne 0) { break }
    }
    foreach ($r in $runs) {
        Write-Host "dev: $($r.Name) exit $($r.Exit)"
        if ($r.Exit) { Get-Content $r.Log | Write-Host }
    }
    Complete-Run 'gate' $runs $clock.Elapsed.TotalSeconds
}

function Invoke-Single {
    if ($rest | Where-Object { $_ -match '^(--manifest-path|-C)' }) { Stop-Dev 'cargo runs in this clone only' }
    $filters = @($rest | Where-Object { $_ -notmatch '^-' } | Select-Object -Skip 1)
    Assert-Fresh "cargo $rest" ($rest[0] -eq 'test' ? $filters : @())
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $run = Invoke-Cargo $rest[0] $rest
    Complete-Run "cargo $rest" $run $clock.Elapsed.TotalSeconds
}

function Invoke-Repeat {
    $given = @{}; $more = [Collections.Generic.List[string]]$rest
    foreach ($name in '-Test', '-Count', '-Question') {
        $at = $more.IndexOf($name)
        if ($at -lt 0 -or $at + 1 -ge $more.Count) { Stop-Dev "repeat needs $name" }
        $given[$name] = $more[$at + 1]; $more.RemoveRange($at, 2)
    }
    $test = $given['-Test']
    $command = "repeat $test $more"
    Assert-Fresh $command @($test)
    if (-not $because) { $script:because = $given['-Question'] }
    $count = [Math]::Min(100, [int]$given['-Count'])
    Write-Host "dev: $count times at most, 10 minutes at most: $($given['-Question'])"
    $clock = [Diagnostics.Stopwatch]::StartNew(); $runs = @()
    while ($runs.Count -lt $count -and $clock.Elapsed.TotalMinutes -lt 10) {
        $runs += Invoke-Cargo 'repeat' (@('test', '--locked') + $more + $test)
        $ran = Get-Content $runs[-1].Log | Where-Object { $_ -match '^running [1-9]' }
        if (-not $ran) { Stop-Dev "no test ran for '$test'" }
    }
    Write-Host "dev: $(@($runs | Where-Object Exit -ne 0).Count) of $($runs.Count) runs failed"
    Complete-Run $command $runs $clock.Elapsed.TotalSeconds
}

function Invoke-Debian {
    $script = 'set -eu; d=$(mktemp -d /tmp/ordo-dev.XXXXXX); trap "rm -rf $d" EXIT; cd "$d"; TMPDIR=$d sh -c "$1"'
    $log = New-Log 'debian'
    Assert-Fresh "debian $rest" @()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    & wsl.exe -d Debian --cd /tmp -e sh -c $script sh "$rest" 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log | Write-Host
    Complete-Run "debian $rest" ([pscustomobject]@{ Exit = $LASTEXITCODE; Log = $log }) $clock.Elapsed.TotalSeconds
}

function Invoke-PushReview {
    $branch = "$rest"
    if ($branch -notmatch '^review/[\w.-]+$') { Stop-Dev "'$branch' is no review/<name> branch" }
    if (git status --porcelain) { Stop-Dev 'there are uncommitted changes' }
    if (git ls-remote --heads origin "refs/heads/$branch") { Stop-Dev "$branch exists on origin" }
    $main = (git ls-remote origin refs/heads/main) -split '\s' | Select-Object -First 1
    Write-Host "dev: $(git remote get-url origin) $branch; origin/main $main; merges $(git rev-list --merges --count "$main..HEAD")"
    git log --oneline "$main..HEAD" | Write-Host
    git push origin "HEAD:refs/heads/$branch"
    exit $LASTEXITCODE
}

function Show-Report {
    $all = @(Read-Ledger)
    $minutes = { [Math]::Round(($_.Group.seconds | Measure-Object -Sum).Sum / 60, 1) }
    $broken = { @($_.Group | Where-Object exit -ne 0).Count }
    $all | Group-Object task |
        Format-Table @{ n = 'Task'; e = 'Name' }, @{ n = 'Runs'; e = 'Count' }, @{ n = 'Failed'; e = $broken }, @{ n = 'Minutes'; e = $minutes } |
        Out-Host
    $byTest = foreach ($e in $all) { foreach ($t in $e.failed) { [pscustomobject]@{ test = $t; seconds = $e.seconds } } }
    $byTest | Group-Object test |
        Format-Table -Wrap @{ n = 'Failing test'; e = 'Name' }, @{ n = 'Times'; e = 'Count' }, @{ n = 'Minutes'; e = $minutes } | Out-Host
}

if ($sub -eq 'report') { Show-Report; exit 0 }
if ($sub -notin 'gate', 'cargo', 'repeat', 'debian', 'push-review') { Get-Content $PSCommandPath | Select-Object -Skip 1 -First 14; exit 3 }
if ($sub -ne 'gate' -and -not $rest) { Stop-Dev "$sub needs arguments" }
Assert-Clone
$null = New-Item -ItemType Directory -Force (Join-Path $dir 'logs')
$tree = Get-Tree
$toolchain = "$(rustc -vV)"
switch ($sub) {
    'gate' { Invoke-Gate }
    'cargo' { Invoke-Single }
    'repeat' { Invoke-Repeat }
    'debian' { Invoke-Debian }
    'push-review' { Invoke-PushReview }
}
