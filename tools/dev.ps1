<#
The one way an agent runs cargo, repeats, WSL and CI pushes (D144). Own options come before the subcommand:

  dev.ps1 [-Because "<new hypothesis>"] [-MainClone] <subcommand>

  gate [-Minutes 20]        fmt, clippy for Windows and musl, tests, all --locked, and clippy and the tests of the hooks
                            with the feature `conformance`. The test programs run six at once (D200). When the time is up
                            it kills what it started, and names the steps and the long tests that were running
  cargo [-Minutes 20] ...   one cargo command, with the gate's time limit
  repeat -Test <name> -Count <n> -Question <text> [-Expect fail] [-Minutes 10] [cargo test options, such as -p <crate>]
                            -Expect fail: a planned red run; it is no failure of the test, and red when nothing fails.
                            The time is for all runs together; one that still runs then is killed
  stress [-Full] [-Copies 6] [-Runs <n>] [-Minutes 10] [cargo test options, such as -p ordo-cli --test console]
                            the short one, for a pull request: the test programs of ordo-cli and ordo-tui 3 times each,
                            six at once. -Full: 12 times each, installers 3 times, 30 minutes; a green one counts as a
                            short one too, never the other way round (D199). Only one with six copies or more, without
                            -Runs and cargo options, counts.
                            It does not catch: races that only Linux has, defects that need a stall, and races that
                            are rarer than its runs. Green says "not seen", not "not there". A red run is told at once,
                            and no run starts after it. It runs beside CI, right after the push; when CI is red, stop it
                            (D186). A green one counts for a tree that differs only in .github/workflows, docs, *.md in
                            the root and ordo's own version (D199)
  debian <sh command>       in WSL Debian, in a folder of its own under /tmp
  kit audit|verify|conformance ...
                            the vendored integration-kit on this clone; it calls cargo itself (D166). No eval: that
                            starts Claude sessions, and those are the human's
  push-review review/<x>    HEAD as a new branch on origin, or on one that is there when that is a fast-forward (D180)
                            refused without a green gate of this tree (D186)
  report                    minutes per task and per failing test, refusals, what the hook blocked

It needs Windows, PowerShell 7, git, cargo and planrun; `debian` also needs the WSL distro Debian.
Everything is in the ledger target/dev/ledger.jsonl, every output in target/dev/logs, with the lowest free memory seen
(physical, and what can still be committed). Exit codes: 0 green, 1 red, 3 refused, 4 unfinished (out of time, or the PC
slept meanwhile; neither is green).
The gate, repeat and stress count the keys that a console test had to send again: they pass, and tell of a slow machine.
#>
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$PSStyle.OutputRendering = 'PlainText'

# The ledger keeps the refusal too; when it cannot, the refusal stands.
function Stop-Dev([string]$Why) {
    if ($ledger -and (Test-Path (Join-Path $root 'tools\dev.ps1'))) {
        try {
            $null = New-Item -ItemType Directory -Force $dir
            Add-Ledger @{ command = "$words"; exit = 3; seconds = 0; failed = @(); refused = $Why }
        }
        catch { Write-Host "dev: the ledger does not have this refusal: $($_.Exception.Message)" }
    }
    Write-Host "dev: refused: $Why"
    exit 3
}

# By hand: PowerShell would take cargo's -p and -- for its own.
$words = [Collections.Generic.List[string]]$args
$because = ''; $mainClone = $false; $ledger = $null; $tree = ''; $toolchain = ''
while ($words.Count -and $words[0] -in '-Because', '-MainClone') {
    $option = $words[0]; $words.RemoveAt(0)
    if ($option -eq '-MainClone') { $mainClone = $true }
    elseif ($words.Count) { $because = $words[0]; $words.RemoveAt(0) }
}
$sub = $words.Count ? $words[0] : 'help'
$rest = @($words | Select-Object -Skip 1)

if (-not $IsWindows) { Stop-Dev 'this is not Windows' }
if (-not $env:LOCALAPPDATA) { Stop-Dev 'LOCALAPPDATA is not set, so the planrun scratch root is unknown' }
$env:PATH = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$env:ORDO_REQUIRE_SHELLS = '1'
foreach ($tool in 'git', 'cargo', 'planrun') {
    if (-not (Get-Command $tool -CommandType Application -ErrorAction Ignore)) { Stop-Dev "$tool is not on the registry PATH" }
}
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

# What ran; the rest of the ledger is refusals.
function Read-Runs { Read-Ledger | Where-Object { -not $_.refused } }

# The last green run of a command on this very tree, with this toolchain.
function Get-Green([string]$Command) {
    Read-Runs | Where-Object { $_.command -eq $Command -and $_.exit -eq 0 } |
        Where-Object { $_.tree -eq $tree -and $_.toolchain -eq $toolchain } | Select-Object -Last 1
}

# A file of a tree, byte for byte: PowerShell would split it into lines, and lose how they end.
function Get-Blob([string]$Of, [string]$Path) {
    $start = [Diagnostics.ProcessStartInfo]::new('git', [string[]]('-C', $root, 'cat-file', 'blob', "${Of}:$Path"))
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::Latin1
    $process = [Diagnostics.Process]::Start($start)
    $text = $process.StandardOutput.ReadToEnd()
    $process.WaitForExit()
    if ($process.ExitCode) { throw "git has no $Path in $Of" }
    $text
}

# The three files that hold ordo's own version, and where it is in each: between the two groups.
$versioned = @{
    'Cargo.toml'                             = '(?m)(^version = ")([^"\r\n]+)("\r?$)'
    'Cargo.lock'                             = '(?m)(^name = "ordo-[a-z]+"\r?\nversion = ")([^"\r\n]+)("\r?\n(?!source = ))'
    'claude-plugin/.claude-plugin/plugin.json' = '(?m)(^  "version": ")([^"\r\n]+)(",?\r?$)'
}

# Such a file without ordo's version, or nothing when it does not hold that one version and no other in these places.
function Get-Unversioned([string]$Of, [string]$Path) {
    $toml = [regex]::Matches((Get-Blob $Of 'Cargo.toml'), $versioned['Cargo.toml'])
    if ($toml.Count -ne 1) { return }
    $text = Get-Blob $Of $Path
    $found = [regex]::Matches($text, $versioned[$Path])
    if (-not $found.Count -or ($found | Where-Object { $_.Groups[2].Value -cne $toml[0].Groups[2].Value })) { return }
    if ($Path -ne 'Cargo.lock' -and $found.Count -ne 1) { return }
    [regex]::Replace($text, $versioned[$Path], '$1$3')
}

# Whether nothing between two trees can add a race: only workflows, documents and ordo's own version differ (D199). In doubt
# it can.
function Test-SameRaces([string]$Old, [string]$New) {
    # Without renames: a file that moves would show its new name only.
    $changes = @(git -C $root diff --raw --no-renames $Old $New 2>$null)
    if ($LASTEXITCODE) { return $false }
    foreach ($change in $changes) {
        if ($change -cnotmatch '^:(\d+) (\d+) \S+ \S+ ([A-Z])\t(.+)$') { return $false }
        $before, $after, $kind, $path = $Matches[1..4]
        if ($path -clike '.github/workflows/*' -or $path -clike 'docs/*' -or $path -cmatch '^[^/]+\.md$') { continue }
        if ($path -cnotin $versioned.Keys -or $kind -cne 'M' -or $before -ne $after) { return $false }
        $was, $is = (Get-Unversioned $Old $path), (Get-Unversioned $New $path)
        if (-not $was -or $was -cne $is) { return $false }
    }
    $true
}

# A green stress that counts for this tree. A full one counts as a short one, never the other way round.
function Get-Stressed([switch]$Full) {
    $enough = $Full ? @('stress -Full') : @('stress', 'stress -Full')
    Read-Runs | Where-Object { $_.command -cin $enough -and $_.exit -eq 0 -and $_.toolchain -eq $toolchain } |
        Where-Object { $_.tree -eq $tree -or (Test-SameRaces $_.tree $tree) } | Select-Object -Last 1
}

function Add-Ledger([hashtable]$Entry) {
    $subject = git log -1 --format=%s
    $task = $subject -match 'P\d+-T\d+' ? $Matches[0] : 'none'
    $Entry.at = Get-Date -Format o; $Entry.task = $task; $Entry.tree = $tree; $Entry.toolchain = $toolchain
    $Entry.because = $because
    if ($memory.Count) { $Entry.freeMb = $memory.freeMb; $Entry.commitMb = $memory.commitMb }
    $Entry | ConvertTo-Json -Compress -Depth 4 | Add-Content $ledger
}

# The failures that still count, per test. A later green gate on another tree settles one; on the same tree it is luck.
function Get-Failing {
    $all = @(Read-Runs)
    $green = @($all | Where-Object { $_.command -eq 'gate' -and $_.exit -eq 0 })
    $open = foreach ($e in $all | Where-Object { -not $_.slept }) {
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
    if ($mainClone) { return }
    $marked = Test-Path (Join-Path (Split-Path $root) 'scratch.toml') -PathType Leaf
    if (-not $marked -or -not $root.StartsWith($scratch, 'OrdinalIgnoreCase')) { Stop-Dev "$root is no planrun scratch clone" }
}

# A command that failed on this tree does not run again without a new reason. After a run that the PC slept through it does.
function Assert-Fresh([string]$Command, [string[]]$Filters) {
    foreach ($f in @(Get-Failing) | Where-Object Aside) {
        if (-not ($Filters | Where-Object { $_ -and $f.Test.Contains($_) })) { continue }
        Stop-Dev "SET ASIDE: $($f.Test). Report the evidence, the hypotheses and what is missing."
    }
    $before = @(Read-Runs | Where-Object { $_.command -eq $Command -and $_.tree -eq $tree -and -not $_.slept })
    if (-not $before -or $before[-1].exit -eq 0) { return }
    $last = $before[-1].log
    if (-not $because) { Stop-Dev "this failed on this tree ($last); change something, or give -Because `"<new hypothesis>`"" }
    if ($before.because -contains $because) { Stop-Dev 'that hypothesis had its run' }
}

# A new log; it exists even when the command says nothing.
function New-Log([string]$Name) {
    (New-Item (Join-Path $dir "logs\$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-$PID-$Name.log")).FullName
}

# The lowest free memory in MB since the start: physical, and what the page file still lets programs commit.
$memory = @{}
function Measure-Memory {
    try { $os = Get-CimInstance Win32_OperatingSystem }
    catch { Write-Host "dev: the free memory is not known: $($_.Exception.Message)"; return }
    foreach ($pair in @('freeMb', $os.FreePhysicalMemory), @('commitMb', $os.FreeVirtualMemory)) {
        $name, $mb = $pair[0], [Math]::Round($pair[1] / 1KB)
        if (-not $memory.ContainsKey($name) -or $mb -lt $memory[$name]) { $memory[$name] = $mb }
    }
}

function Get-MemoryText { $memory.Count ? "lowest free memory $($memory.freeMb) MB, commit $($memory.commitMb) MB" : 'free memory not known' }

# When the PC went to sleep between two moments, by Windows' system log (42: sleep, 506: modern standby), or why that is
# not known. Asked with a filter, Get-WinEvent says "no events" also of a log that it may not read. So the log is opened
# without one first, and it must reach back to the first moment.
function Get-Sleep([datetime]$From, [datetime]$To) {
    try { $oldest = (Get-WinEvent -LogName System -Oldest -MaxEvents 1 -ErrorAction Stop).TimeCreated }
    catch { return @{ At = @(); Unknown = "the system log cannot be read: $($_.Exception.Message)" } }
    if ($oldest -gt $From) { return @{ At = @(); Unknown = "the system log begins at $($oldest.ToString('s')), after the run" } }
    $ids = @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-Power'; Id = 42, 506; StartTime = $From; EndTime = $To }
    try { @{ At = @(Get-WinEvent -FilterHashtable $ids -ErrorAction Stop | ForEach-Object TimeCreated | Sort-Object) } }
    catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound,*') { return @{ At = @() } }
        @{ At = @(); Unknown = "the system log cannot be read: $($_.Exception.Message)" }
    }
}

# Whether the PC slept since this run began. Told, and put into the ledger's entry; so is that nobody can tell.
function Test-Slept([hashtable]$Entry) {
    $sleep = Get-Sleep $began (Get-Date)
    if ($sleep.Unknown) {
        $Entry.sleepUnknown = $sleep.Unknown
        Write-Host "dev: NOT KNOWN whether the PC slept: $($sleep.Unknown)"
    }
    if (-not $sleep.At) { return $false }
    $Entry.slept = @($sleep.At | ForEach-Object { $_.ToString('s') })
    Write-Host "dev: UNFINISHED: the PC slept at $($Entry.slept -join ', '); this run says nothing, also when it was green"
    $true
}

# Whether the job ended before $End. Measures the memory meanwhile, and shows what the job writes with -Show.
function Wait-Work($Job, [datetime]$End, [switch]$Show) {
    while ($true) {
        Measure-Memory
        $left = [Math]::Max(0.0, [Math]::Min(2.0, ($End - (Get-Date)).TotalSeconds))
        $ended = Wait-Job $Job -Timeout ([Math]::Ceiling($left))
        if ($Show) { Show-Work $Job }
        if ($ended) { return $true }
        if ((Get-Date) -ge $End) { return $false }
    }
}

function Show-Work($Job) { Receive-Job $Job | Where-Object { $_ -is [string] } | Write-Host }

function Invoke-Cargo([string]$Name, [string[]]$Words, [datetime]$End, [string]$Command, [int]$Minutes) {
    $log = New-Log $Name
    $result = [hashtable]::Synchronized(@{ Exit = 1 })
    $where = "$PWD"
    $job = , $Words | ForEach-Object -AsJob -Parallel {
        $words = $_; $result = $using:result
        Set-Location $using:where
        & cargo @words 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $using:log
        $result.Exit = $LASTEXITCODE
    }
    if (-not (Wait-Work $job $End -Show)) {
        Stop-Started
        $null = Wait-Job $job
        Show-Work $job
        Complete-Unfinished $Command @() @([pscustomobject]@{ Name = $Name; Log = $log }) $Minutes
    }
    [pscustomobject]@{ Name = $Name; Exit = $result.Exit; Log = $log }
}

# Whether the compiler, clippy or the linker itself died, by what cargo said.
function Test-ToolCrash([string[]]$Lines) {
    $died = '(rustc|clippy-driver|link(er)?|rust-lld)\S*.*(0xc0000005|0xc000001d|0xc0000374|STATUS_[A-Z_]+)'
    [bool]($Lines -match "$died|LNK1103|LNK1314|internal compiler error")
}

# How often a console test sent a key again, because the console had dropped it (D141).
function Get-KeysRepeated([string[]]$Lines) { [regex]::Matches($Lines -join "`n", 'key repeated: ').Count }

function Complete-Run([string]$Command, [object[]]$Runs, [double]$Seconds, [switch]$ExpectFail) {
    $lines = @($Runs.Log | ForEach-Object { Get-Content $_ })
    $failed = @($lines | ForEach-Object { if ($_ -match '^test (.+?) \.\.\. FAILED') { $Matches[1] } } | Sort-Object -Unique)
    $broken = [bool]($Runs | Where-Object Exit -ne 0)
    $toolCrash = $broken -and -not $failed -and (Test-ToolCrash $lines)
    if ($toolCrash) { Write-Host "dev: the compiler, clippy or the linker itself died; $(Get-MemoryText)" }
    $exit = $broken ? 1 : 0
    $logs = $Runs.Log -join ' '; $took = [Math]::Round($Seconds)
    $entry = @{ command = $Command; exit = $exit; seconds = $took; failed = $failed; toolCrash = $toolCrash; log = $logs }
    $entry.keysRepeated = Get-KeysRepeated $lines
    if ($ExpectFail) {
        $exit = $failed ? 0 : 1
        $entry.exit = $exit; $entry.failed = @(); $entry.planned = $failed
        Write-Host ($failed ? "dev: failed as planned: $failed" : 'dev: planned to fail, and no test did')
    }
    if (Test-Slept $entry) { $exit = $entry.exit = 4 }
    Add-Ledger $entry
    $passed = 0; $lost = 0
    if ($entry.keysRepeated) { Write-Host "dev: $($entry.keysRepeated) keys of console tests were sent again; look for 'key repeated' in the log" }
    foreach ($line in $lines) {
        if ($line -match '^test result: \w+\. (\d+) passed; (\d+) failed') { $passed += $Matches[1]; $lost += $Matches[2] }
    }
    Write-Host "dev: exit $exit in $took s; $passed passed, $lost failed; $(Get-MemoryText); log $logs"
    foreach ($f in @(Get-Failing) | Where-Object { $_.Aside -and $_.Test -in $failed }) {
        Write-Host "dev: SET ASIDE: $($f.Test) failed $($f.Times) times"
    }
    exit $exit
}

# The processes that this script started and that still run. An older process may have had its id.
function Get-Started {
    $since = (Get-Process -Id $PID).StartTime
    Get-CimInstance Win32_Process -Filter "ParentProcessId = $PID" |
        Where-Object { $_.CreationDate -ge $since -and $_.Name -ne 'conhost.exe' }
}

function Stop-Started {
    foreach ($p in Get-Started) {
        try { [Diagnostics.Process]::GetProcessById($p.ProcessId).Kill($true) }
        catch { Write-Host "dev: $($p.Name) $($p.ProcessId) could not be stopped: $($_.Exception.Message)" }
    }
}

# The time is up and the process trees are gone: what was running is told. Never green.
function Complete-Unfinished([string]$Command, [object[]]$Ended, [object[]]$Stopped, [int]$Minutes) {
    $names = @($Stopped.Name)
    $long = foreach ($line in $Stopped.Log | ForEach-Object { Get-Content $_ }) {
        if ($line -match '^test (.+) has been running for over') { $Matches[1] }
    }
    $lines = @(@($Ended) + $Stopped | ForEach-Object { Get-Content $_.Log })
    $long = @($long | Where-Object { -not ($lines -match "^test $([regex]::Escape($_)) \.\.\. ") })
    $failed = @($lines | ForEach-Object { if ($_ -match '^test (.+?) \.\.\. FAILED') { $Matches[1] } } | Sort-Object -Unique)
    foreach ($r in $Ended) { Write-Host "dev: $($r.Name) exit $($r.Exit)" }
    Write-Host "dev: UNFINISHED after $Minutes minutes; still running: $names; $(Get-MemoryText)"
    foreach ($t in $long) { Write-Host "dev: running long: $t" }
    foreach ($t in $failed) { Write-Host "dev: failed: $t" }
    $took = [Math]::Round($clock.Elapsed.TotalSeconds); $logs = (@($Ended) + $Stopped).Log -join ' '
    $entry = @{ command = $Command; exit = 4; seconds = $took; failed = $failed; unfinished = $names; long = $long; log = $logs }
    $null = Test-Slept $entry
    Add-Ledger $entry
    Write-Host "dev: exit 4 in $took s; log $logs"
    exit 4
}

# -Minutes <n> of a subcommand, taken out of its words.
function Get-Minutes([Collections.Generic.List[string]]$Words, [int]$Default) {
    $at = $Words.IndexOf('-Minutes'); $n = 0
    if ($at -lt 0) { return $Default }
    if ($at + 1 -ge $Words.Count -or -not [int]::TryParse($Words[$at + 1], [ref]$n) -or $n -lt 1) { Stop-Dev '-Minutes needs a number' }
    $Words.RemoveRange($at, 2)
    $n
}

function Invoke-Gate {
    $more = [Collections.Generic.List[string]]$rest
    $minutes = Get-Minutes $more 20
    if ($more.Count) { Stop-Dev 'gate takes only -Minutes <n>' }
    $done = Get-Green 'gate'
    if ($done) { Write-Host "dev: gate passed for this tree at $($done.at); log $($done.log)"; exit 0 }
    Assert-Fresh 'gate' @()
    # Each in a target folder of its own: they need not wait for each other, nor fail on a program the human has open.
    $warnings = '--', '-D', 'warnings'
    $own = '--locked', '--target-dir', 'target/gate-test'
    $clippy = 'clippy', '--locked', '--all-targets'
    # The test build of the hooks (spec 15.8): its programs would replace those of the other tests, so not in their folder.
    $feature = '-p', 'ordo-cli', '--features', 'conformance'
    $conformance = @('test', '--locked', '--target-dir', 'target/gate-conformance') + $feature + @('--no-fail-fast', '--bins', '--test', 'claude_hook')
    $check = @(
        , @('fmt', 'fmt', '--check')
        , (@('clippy-windows') + $clippy + @('--target-dir', 'target/gate-win') + $warnings)
        , (@('clippy-musl') + $clippy + @('--target', 'x86_64-unknown-linux-musl', '--target-dir', 'target/gate-musl') + $warnings)
        , (@('clippy-windows-conformance') + $clippy + $feature + @('--target-dir', 'target/gate-win') + $warnings)
        , (@('clippy-musl-conformance') + $clippy + $feature + @('--target', 'x86_64-unknown-linux-musl', '--target-dir', 'target/gate-musl') + $warnings)
        , (@('build', 'test') + $own + '--no-run')
        , (@('build-conformance') + $conformance + '--no-run')
    )
    # Two that only cargo can run, beside the test programs.
    $docs = @('test') + $own + @('--no-fail-fast', '--workspace', '--doc')
    $more = @(
        [pscustomobject]@{ Name = 'conformance'; Exe = 'cargo'; Words = $conformance; Dir = $root }
        [pscustomobject]@{ Name = 'doc tests'; Exe = 'cargo'; Words = $docs; Dir = $root }
    )
    $clock = [Diagnostics.Stopwatch]::StartNew(); $end = (Get-Date).AddMinutes($minutes)
    $job = $check | ForEach-Object -ThrottleLimit 4 -AsJob -Parallel {
        $name, $words = $_
        $log = Join-Path $using:dir "logs\$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-$PID-gate-$name.log"
        $null = New-Item $log
        Set-Location $using:root
        & cargo @words *> $log
        [pscustomobject]@{ Name = $name; Exit = $LASTEXITCODE; Log = $log }
    }
    if (-not (Wait-Work $job $end)) {
        $ended = @(Receive-Job $job -Keep)
        Stop-Started
        $stopped = @(Receive-Job $job -Wait | Where-Object { $_.Name -notin $ended.Name })
        Complete-Unfinished 'gate' $ended $stopped $minutes
    }
    $runs = @(Receive-Job $job)
    if (-not ($runs | Where-Object Exit -ne 0)) { $runs += Invoke-AllTests $more $runs $end $minutes }
    foreach ($r in $runs) {
        Write-Host "dev: $($r.Name) exit $($r.Exit)"
        if ($r.Exit -and $r.Name -ne 'tests') { Get-Content $r.Log | Write-Host }
    }
    Complete-Run 'gate' $runs $clock.Elapsed.TotalSeconds
}

function Invoke-Single {
    $minutes = 20; $more = [Collections.Generic.List[string]]$rest
    if ($more[0] -eq '-Minutes') { $minutes = Get-Minutes $more 20 }
    if (-not $more.Count) { Stop-Dev 'cargo needs arguments' }
    if ($more | Where-Object { $_ -match '^(--manifest-path|-C)' }) { Stop-Dev 'cargo runs in this clone only' }
    $filters = @($more | Where-Object { $_ -notmatch '^-' } | Select-Object -Skip 1)
    Assert-Fresh "cargo $more" ($more[0] -eq 'test' ? $filters : @())
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $run = Invoke-Cargo $more[0] $more (Get-Date).AddMinutes($minutes) "cargo $more" $minutes
    Complete-Run "cargo $more" $run $clock.Elapsed.TotalSeconds
}

function Invoke-Repeat {
    $given = @{}; $more = [Collections.Generic.List[string]]$rest
    foreach ($name in '-Test', '-Count', '-Question') {
        $at = $more.IndexOf($name)
        if ($at -lt 0 -or $at + 1 -ge $more.Count) { Stop-Dev "repeat needs $name" }
        $given[$name] = $more[$at + 1]; $more.RemoveRange($at, 2)
    }
    $at = $more.IndexOf('-Expect'); $planned = $at -ge 0
    if ($planned) {
        if ($more[$at + 1] -ne 'fail') { Stop-Dev '-Expect takes only fail' }
        $more.RemoveRange($at, 2)
    }
    $minutes = Get-Minutes $more 10
    $test = $given['-Test']
    $command = "repeat $($planned ? 'to fail ' : '')$test $more"
    Assert-Fresh $command @($test)
    if (-not $because) { $script:because = $given['-Question'] }
    $count = [Math]::Min(100, [int]$given['-Count'])
    Write-Host "dev: $count times, $minutes minutes at most: $($given['-Question'])"
    $clock = [Diagnostics.Stopwatch]::StartNew(); $runs = @(); $end = (Get-Date).AddMinutes($minutes)
    while ($runs.Count -lt $count -and (Get-Date) -lt $end) {
        $runs += Invoke-Cargo 'repeat' (@('test', '--locked') + $more + $test) $end $command $minutes
        if (Get-Content $runs[-1].Log | Where-Object { $_ -match '^running [1-9]' }) { continue }
        if (-not $runs[-1].Exit) { Stop-Dev "no test ran for '$test'" }
        Write-Host 'dev: the build failed; no test ran'
        Complete-Run $command $runs $clock.Elapsed.TotalSeconds -ExpectFail:$planned
    }
    Write-Host "dev: $(@($runs | Where-Object Exit -ne 0).Count) of $($runs.Count) runs failed"
    Complete-Run $command $runs $clock.Elapsed.TotalSeconds -ExpectFail:$planned
}

# The test programs that `cargo test <Words>` runs, built.
function Get-Program([string[]]$Words) {
    $log = New-Log 'programs'
    $lines = & cargo test --locked --no-run --target-dir target/gate-test --message-format=json-render-diagnostics @Words 2>$log
    if ($LASTEXITCODE) { Get-Content $log | Write-Host; Stop-Dev "the test programs do not build; log $log" }
    $lines | ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable } |
        ForEach-Object {
            $crate = Split-Path (Split-Path $_.manifest_path) -Leaf
            [pscustomobject]@{ Name = "$crate/$($_.target.name)"; Crate = $crate; Exe = $_.executable; Words = @(); Dir = Split-Path $_.manifest_path }
        }
}

# Runs programs, $Copies at once and until $End at most, and gives what each of them said. An item has a name, the program,
# its words and its folder. What still runs at $End is killed, with its tree.
function Invoke-Programs([object[]]$Items, [int]$Copies, [datetime]$End, [switch]$StopAtRed) {
    $env:INSTA_UPDATE = 'no'
    # As under `cargo test`: a test that starts cargo in a folder of its own gets the toolchain of this repository.
    $env:RUSTUP_TOOLCHAIN = Split-Path (rustc --print sysroot) -Leaf
    $seen = [hashtable]::Synchronized(@{ red = $false })
    $job = $Items | ForEach-Object -ThrottleLimit $Copies -AsJob -Parallel {
        $result = [pscustomobject]@{ Name = $_.Name; State = 'unfinished'; Passed = 0; Failed = @(); Text = ''; Seconds = 0 }
        $left = ($using:End - (Get-Date)).TotalMilliseconds
        $seen = $using:seen
        if ($left -le 0 -or ($using:StopAtRed -and $seen.red)) { return $result }
        $start = [Diagnostics.ProcessStartInfo]::new($_.Exe, [string[]]$_.Words)
        $start.WorkingDirectory = $_.Dir
        $start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
        $start.StandardOutputEncoding = $start.StandardErrorEncoding = [Text.Encoding]::UTF8
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $process = [Diagnostics.Process]::Start($start)
        $process.StandardInput.Close()
        $out = $process.StandardOutput.ReadToEndAsync(); $err = $process.StandardError.ReadToEndAsync()
        $ended = $process.WaitForExit([int]$left)
        if (-not $ended) { $process.Kill($true) }
        # A process that the program left behind can hold the output open for ever; then nobody knows what it said.
        if (-not [Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($out, $err), 10000)) {
            $result.Text = "dev: $($_.Name) left a process behind that holds its output open"
            return $result
        }
        $result.Text = "$($out.Result)$($err.Result)"
        if (-not $ended) { return $result }
        $result.Seconds = $clock.Elapsed.TotalSeconds
        $result.State = $process.ExitCode ? 'red' : 'green'
        if ($result.Text -match '(?m)^test result: \w+\. (\d+) passed') { $result.Passed = [int]$Matches[1] }
        if ($process.ExitCode) {
            $names = [regex]::Matches($result.Text, '(?m)^    (\S+)\r?$(?=(\r?\n    \S+)*\r?\n\r?\ntest result: FAILED)')
            $result.Failed = $names ? @($names | ForEach-Object { $_.Groups[1].Value }) : @("$($_.Name) ended with $($process.ExitCode)")
            $seen.red = $true
            [Console]::Out.WriteLine("dev: RED at $(Get-Date -Format HH:mm:ss), $($_.Name): $($result.Failed -join ', ')")
        }
        $result
    }
    $null = Wait-Work $job ([datetime]::MaxValue)
    Receive-Job $job
}

# The programs that take longest, in the gate of 2026-12-31. They start first, so none of them runs on alone at the end.
$long = @('ordo-exec/ordo_exec', 'ordo-tui/ordo_tui', 'ordo-operator/ordo_operator', 'ordo-cli/choices', 'ordo-cli/installers',
    'ordo-cli/fixtures', 'ordo-cli/tabs', 'ordo-cli/operate', 'ordo-cli/console', 'ordo-cli/refresh')

# Every test program of the workspace, and $More, six at once, after the steps $Before. A program that failed stops no other.
# None may drop out in silence: those that run are those that the build named, and each of them says how it ended.
function Invoke-AllTests([object[]]$More, [object[]]$Before, [datetime]$End, [int]$Minutes) {
    $programs = @(Get-Program '--workspace')
    $built = @(Get-Content ($Before | Where-Object Name -eq 'build').Log | ForEach-Object {
            if ($_ -match '^\s*Executable .+ \((.+)\)$') { Split-Path $Matches[1] -Leaf }
        })
    $found = @($programs | ForEach-Object { Split-Path $_.Exe -Leaf })
    $lost = @(@($built | Where-Object { $_ -notin $found }) + @($found | Where-Object { $_ -notin $built }))
    $items = $More + @($programs | Sort-Object -Stable { $at = $long.IndexOf($_.Name); $at -lt 0 ? $long.Count : $at })
    # Six programs with half a thread per core each: as many tests at once as three programs have under `cargo test`. With a
    # thread per core in all six, starting `git --version` took 1.5 s instead of 0.03, and tests ran out of their 30 s (D200).
    $env:RUST_TEST_THREADS = [Math]::Max(2, [Math]::Floor([Environment]::ProcessorCount / 2))
    $results = @(Invoke-Programs $items 6 $End)

    $ended = @($results | Where-Object State -ne 'unfinished')
    $log = New-Log 'gate-tests'
    $ended | ForEach-Object { "== $($_.Name): $($_.State), $([Math]::Round($_.Seconds, 1)) s"; $_.Text } | Set-Content $log
    $run = [pscustomobject]@{ Name = 'tests'; Exit = [int]($ended.State -contains 'red'); Log = $log }
    $stopped = @(foreach ($r in $results | Where-Object State -eq 'unfinished') {
            $own = New-Log "gate-$($r.Name -replace '[^\w-]', '-')"
            Set-Content $own $r.Text
            [pscustomobject]@{ Name = $r.Name; Log = $own }
        })
    if ($stopped) { Complete-Unfinished 'gate' ($Before + $run) $stopped $Minutes }

    $silent = @($ended | Where-Object { $_.Text -notmatch '(?m)^test result: ' } | ForEach-Object Name)
    Write-Host "dev: $($ended.Count - $More.Count) of $($built.Count) test programs ran, and $($More.Name -join ', ')"
    foreach ($name in $lost) { Write-Host "dev: not both built and run: $name" }
    foreach ($name in $silent) { Write-Host "dev: ended without a result: $name" }
    if (-not $built -or $lost -or $silent -or $ended.Count -ne $items.Count) { $run.Exit = 1 }
    $ended | Where-Object State -eq 'red' | ForEach-Object { "== $($_.Name)"; $_.Text } | Write-Host
    $run
}

function Invoke-Stress {
    $more = [Collections.Generic.List[string]]$rest
    $full = $more.Remove('-Full')
    $given = @{ '-Copies' = 6; '-Runs' = 0; '-Minutes' = $full ? 30 : 10 }
    foreach ($name in @($given.Keys)) {
        $at = $more.IndexOf($name)
        if ($at -lt 0) { continue }
        $n = 0
        if ($at + 1 -ge $more.Count -or -not [int]::TryParse($more[$at + 1], [ref]$n) -or $n -lt 1) { Stop-Dev "$name needs a number" }
        $given[$name] = $n; $more.RemoveRange($at, 2)
    }
    $runs = $given['-Runs']
    $counts = -not ($runs -or $more.Count -or $given['-Copies'] -lt 6)
    $command = $counts ? "stress$($full ? ' -Full' : '')" : "stress $rest"
    $done = $counts ? (Get-Stressed -Full:$full) : (Get-Green $command)
    if ($done) {
        Write-Host "dev: '$($done.command)' of tree $($done.tree) was green at $($done.at), and counts here; log $($done.log)"
        exit 0
    }
    Assert-Fresh $command @()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $programs = @(Get-Program ($more ? $more : @('-p', 'ordo-cli', '-p', 'ordo-tui')))
    if (-not $programs) { Stop-Dev "no test program for '$more'" }
    $log = New-Log 'stress'
    $end = (Get-Date).AddMinutes($given['-Minutes'])
    # The copies of one program run next to each other. installers takes minutes, most of them to start programs.
    $all = foreach ($p in $programs) {
        $times = $runs ? $runs : $full -and $p.Name -ne 'ordo-cli/installers' ? 12 : 3
        foreach ($n in 1..$times) { $p }
    }
    # A red run is told at once, and no run starts after it: this stress cannot be green any more.
    $results = @(Invoke-Programs $all $given['-Copies'] $end -StopAtRed)
    $results | ForEach-Object { "== $($_.Name): $($_.State)"; $_.Text } | Set-Content $log
    $unfinished = @($results | Where-Object State -eq 'unfinished').Count
    $failed = @($results.Failed)
    # The most expensive last.
    foreach ($group in $results | Group-Object Name | Sort-Object { ($_.Group.Seconds | Measure-Object -Sum).Sum }) {
        $ran = @($group.Group | Where-Object State -ne 'unfinished')
        Write-Host "dev: $($group.Name): $($ran.Count) of $($group.Count) runs, $(@($ran | Where-Object State -eq 'red').Count) red, $([Math]::Round(($ran.Seconds | Measure-Object -Sum).Sum)) s"
        if ($ran -and -not ($ran | Where-Object { $_.Passed -or $_.Failed })) { $failed += "$($group.Name): no test ran" }
    }
    $failed | Group-Object | Sort-Object Count -Descending | ForEach-Object { Write-Host "dev: failed $($_.Count) times: $($_.Name)" }
    $exit = $failed ? 1 : $unfinished ? 4 : 0
    $took = [Math]::Round($clock.Elapsed.TotalSeconds)
    $names = @($failed | Sort-Object -Unique)
    $keys = Get-KeysRepeated $results.Text
    $entry = @{ command = $command; exit = $exit; seconds = $took; failed = $names; unfinished = $unfinished; keysRepeated = $keys; log = $log }
    if (Test-Slept $entry) { $exit = $entry.exit = 4 }
    Add-Ledger $entry
    Write-Host "dev: $keys keys of console tests were sent again"
    if ($unfinished -and $failed) { Write-Host "dev: stopped after the first red run; $unfinished of $($all.Count) runs did not start" }
    elseif ($unfinished) { Write-Host "dev: UNFINISHED: $unfinished of $($all.Count) runs did not end in $($given['-Minutes']) minutes" }
    Write-Host "dev: exit $exit in $took s; $(@($all).Count) runs of $($programs.Count) programs; $(Get-MemoryText); log $log"
    exit $exit
}

function Assert-Debian {
    if (-not (Get-Command wsl.exe -CommandType Application -ErrorAction Ignore)) { Stop-Dev 'wsl.exe is not on the registry PATH' }
    $env:WSL_UTF8 = '1'
    $distros = @(wsl.exe --list --quiet 2>$null | ForEach-Object { "$_".Trim() })
    if ('Debian' -notin $distros) { Stop-Dev 'WSL has no distro Debian' }
}

function Invoke-Debian {
    Assert-Debian
    $script = 'set -eu; d=$(mktemp -d /tmp/ordo-dev.XXXXXX); trap "rm -rf $d" EXIT; cd "$d"; TMPDIR=$d sh -c "$1"'
    $log = New-Log 'debian'
    Assert-Fresh "debian $rest" @()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    & wsl.exe -d Debian --cd /tmp -e sh -c $script sh "$rest" 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log | Write-Host
    Complete-Run "debian $rest" ([pscustomobject]@{ Exit = $LASTEXITCODE; Log = $log }) $clock.Elapsed.TotalSeconds
}

function Invoke-Kit {
    $known = 'audit', 'verify', 'conformance'
    if (-not $rest -or $rest[0] -notin $known) { Stop-Dev "kit takes $($known -join ', '). An eval starts Claude sessions, and those are the human's" }
    if ($rest -match '^-(Project|Path)$') { Stop-Dev 'kit works on this clone only' }
    $kit = Join-Path $root 'claude-kit'
    $where = $rest[0] -eq 'verify' ? @('-Path', $kit) : @('-Project', $root)
    # The cargo that the kit starts builds beside the gate's tests, not a third time.
    $env:CARGO_TARGET_DIR = Join-Path $root 'target\gate-test'
    $log = New-Log "kit-$($rest[0])"
    Assert-Fresh "kit $rest" @()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    & pwsh -NoProfile -NonInteractive -File (Join-Path $kit 'tools\Invoke-Kit.ps1') @rest @where 2>&1 |
        ForEach-Object { "$_" } | Tee-Object -FilePath $log | Write-Host
    Complete-Run "kit $rest" ([pscustomobject]@{ Exit = $LASTEXITCODE; Log = $log }) $clock.Elapsed.TotalSeconds
}

function Invoke-PushReview {
    $branch = "$rest"
    if ($branch -notmatch '^review/[\w.-]+$') { Stop-Dev "'$branch' is no review/<name> branch" }
    if (git status --porcelain) { Stop-Dev 'there are uncommitted changes' }
    $old = (git ls-remote --heads origin "refs/heads/$branch") -split '\s' | Select-Object -First 1
    if ($LASTEXITCODE) { Stop-Dev 'origin does not answer' }
    if ($old) {
        git merge-base --is-ancestor $old HEAD 2>$null
        if ($LASTEXITCODE) { Stop-Dev "$branch is at $old on origin, and HEAD does not follow from it" }
    }
    $main = (git ls-remote origin refs/heads/main) -split '\s' | Select-Object -First 1
    if (-not $main) { Stop-Dev 'origin has no main' }
    git cat-file -e "$main^{commit}" 2>$null
    if ($LASTEXITCODE) { Stop-Dev "this clone does not have origin/main at $main; fetch it first" }
    if (-not (Get-Green 'gate')) { Stop-Dev 'this tree has no green gate' }
    Write-Host "dev: $(git remote get-url origin) $branch; origin/main $main; merges $(git rev-list --merges --count "$main..HEAD")"
    git log --oneline "$main..HEAD" | Write-Host
    Write-Host "dev: $branch from $($old ? $old : 'nothing') to $(git rev-parse HEAD)"
    git push origin "HEAD:refs/heads/$branch"
    exit $LASTEXITCODE
}

function Show-Report {
    $all = @(Read-Runs)
    $minutes = { [Math]::Round(($_.Group.seconds | Measure-Object -Sum).Sum / 60, 1) }
    $broken = { @($_.Group | Where-Object exit -ne 0).Count }
    $all | Group-Object task |
        Format-Table @{ n = 'Task'; e = 'Name' }, @{ n = 'Runs'; e = 'Count' }, @{ n = 'Failed'; e = $broken }, @{ n = 'Minutes'; e = $minutes } |
        Out-Host
    $byTest = foreach ($e in $all) { foreach ($t in $e.failed) { [pscustomobject]@{ test = $t; seconds = $e.seconds } } }
    $byTest | Group-Object test |
        Format-Table -Wrap @{ n = 'Failing test'; e = 'Name' }, @{ n = 'Times'; e = 'Count' }, @{ n = 'Minutes'; e = $minutes } | Out-Host
    Read-Ledger | Where-Object refused | Group-Object refused |
        Format-Table -Wrap @{ n = 'Refused'; e = 'Name' }, @{ n = 'Times'; e = 'Count' } | Out-Host
    $blocked = Join-Path $dir 'blocked.jsonl'
    if (-not (Test-Path $blocked)) { return }
    Get-Content $blocked | ConvertFrom-Json | Group-Object call |
        Format-Table -Wrap @{ n = 'Blocked by the hook in this clone'; e = 'Name' }, @{ n = 'Times'; e = 'Count' } | Out-Host
}

if ($sub -eq 'report') { Show-Report; exit 0 }
if ($sub -notin 'gate', 'cargo', 'repeat', 'stress', 'debian', 'kit', 'push-review') {
    $head = Get-Content $PSCommandPath
    $head | Select-Object -Skip 1 -First ([Array]::IndexOf($head, '#>') - 1)
    exit 3
}
if ($sub -notin 'gate', 'stress' -and -not $rest) { Stop-Dev "$sub needs arguments" }
Assert-Clone
$null = New-Item -ItemType Directory -Force (Join-Path $dir 'logs')
$tree = Get-Tree
$toolchain = "$(rustc -vV)"
$began = Get-Date
switch ($sub) {
    'gate' { Invoke-Gate }
    'cargo' { Invoke-Single }
    'repeat' { Invoke-Repeat }
    'stress' { Invoke-Stress }
    'debian' { Invoke-Debian }
    'kit' { Invoke-Kit }
    'push-review' { Invoke-PushReview }
}
