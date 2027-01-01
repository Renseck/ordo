<#
.SYNOPSIS
The tests of the workspace for CI's job on Windows (D205): the test programs side by side, then the doc tests.

.DESCRIPTION
`cargo test` runs the test programs one after another. This runs them two at once, with 4 test threads each.
A red program stops no other. The output of every program is in the log, complete, as soon as it has ended.
None may drop out in silence. These make the step red:
  - a program that the build named and that did not run, or one that ran and that the build did not name
  - a program that ended without a test result, or not with 0
  - a program that still runs after -Minutes: it is killed with its tree, and named with what it said until then
  - a program that left a process behind which holds its output open

Agents and people use `tools/dev.ps1 gate`; this is for CI only. Exit codes: 0 green, 1 red.
#>
param(
    [int]$AtOnce = 2,
    [int]$Threads = 4,
    # For one program. The longest takes about one minute on CI's runner.
    [double]$Minutes = 5
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

# Built twice, the second time from the cache: cargo's lines for people name the programs, and its JSON tells where they are.
$named = @(cargo test --locked --workspace --no-run --color never 2>&1 | ForEach-Object {
        Write-Host $_
        if ("$_" -match '^\s*Executable .+ \((.+)\)$') { Split-Path $Matches[1] -Leaf }
    })
if ($LASTEXITCODE) { Write-Host 'ci-tests: the test programs do not build'; exit 1 }
$lines = cargo test --locked --workspace --no-run --message-format=json-render-diagnostics
if ($LASTEXITCODE) { Write-Host 'ci-tests: the test programs do not build'; exit 1 }
$programs = @($lines | ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable } |
        ForEach-Object {
            $dir = Split-Path $_.manifest_path
            [pscustomobject]@{ Name = "$(Split-Path $dir -Leaf)/$($_.target.name)"; File = Split-Path $_.executable -Leaf; Exe = $_.executable; Dir = $dir }
        })

# As under `cargo test`: a test that starts cargo in a folder of its own gets the toolchain of this repository.
$env:RUSTUP_TOOLCHAIN = Split-Path (rustc --print sysroot) -Leaf
$env:INSTA_UPDATE = 'no'
$env:RUST_TEST_THREADS = $Threads
Write-Host "ci-tests: $($programs.Count) programs, $AtOnce at once, $Threads test threads each"
$clock = [Diagnostics.Stopwatch]::StartNew()
$results = @($programs | ForEach-Object -ThrottleLimit $AtOnce -Parallel {
        $result = [pscustomobject]@{ Name = $_.Name; File = $_.File; Passed = 0; Why = ''; Text = ''; Seconds = 0 }
        $own = [Diagnostics.Stopwatch]::StartNew()
        try {
            $start = [Diagnostics.ProcessStartInfo]::new($_.Exe)
            $start.WorkingDirectory = $_.Dir
            $start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
            $process = [Diagnostics.Process]::Start($start)
            $process.StandardInput.Close()
            # Copied as it comes, so that what a program said before it hung is known too.
            $out = [IO.MemoryStream]::new(); $err = [IO.MemoryStream]::new()
            $copies = [Threading.Tasks.Task[]]@($process.StandardOutput.BaseStream.CopyToAsync($out), $process.StandardError.BaseStream.CopyToAsync($err))
            $ended = $process.WaitForExit([int]($using:Minutes * 60000))
            if (-not $ended) { $process.Kill($true) }
            $read = [Threading.Tasks.Task]::WaitAll($copies, 10000)
            $result.Text = [Text.Encoding]::UTF8.GetString($out.ToArray()) + [Text.Encoding]::UTF8.GetString($err.ToArray())
            $has = $result.Text -match '(?m)^test result: \w+\. (\d+) passed'
            if ($has) { $result.Passed = [int]$Matches[1] }
            $result.Why = if (-not $ended) { "hung: killed after $($using:Minutes) minutes" }
            elseif ($process.ExitCode) { "ended with $($process.ExitCode)" }
            elseif (-not $read) { 'left a process behind that holds its output open' }
            elseif (-not $has) { 'ended without a test result' }
            else { '' }
        }
        catch { $result.Why = "did not run: $($_.Exception.Message)" }
        $result.Seconds = $own.Elapsed.TotalSeconds
        $result
    } | ForEach-Object {
        Write-Host ('== {0}: {1}, {2} passed, {3:n1} s' -f $_.Name, ($_.Why ? "RED, $($_.Why)" : 'green'), $_.Passed, $_.Seconds)
        Write-Host $_.Text
        $_
    })
$took = $clock.Elapsed.TotalSeconds

cargo test --locked --workspace --no-fail-fast --doc | Out-Host
$doc = $LASTEXITCODE

$ran = @($results | Where-Object Why -notlike 'did not run*' | ForEach-Object File)
$red = @($results | Where-Object Why | ForEach-Object { "$($_.Name) $($_.Why)" })
$red += @($named | Where-Object { $_ -notin $ran } | ForEach-Object { "$_ was built and did not run" })
$red += @($ran | Where-Object { $_ -notin $named } | ForEach-Object { "$_ ran and was not named by the build" })
if (-not $named) { $red += 'the build named no test program' }
if ($doc) { $red += "the doc tests ended with $doc" }
Write-Host ('ci-tests: the build named {0} programs, {1} ran, {2} tests passed, {3:n1} s' -f $named.Count, $ran.Count,
    ($results | Measure-Object Passed -Sum).Sum, $took)
foreach ($why in $red) { Write-Host "ci-tests: RED: $why" }
exit [int]($red.Count -gt 0)
