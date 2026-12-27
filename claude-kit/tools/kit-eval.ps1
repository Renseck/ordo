# integration-kit: tools/kit-eval.ps1. Edit it in rens-claude-marketplace (kit), not in a project.
# Library behind Invoke-Kit.ps1 eval (contract/evals.md, C8): headless Claude Code sessions in a fresh fixture repo,
# judged by deterministic checks only. Ported from DevReady's devready claude eval (claude-eval.ps1) and
# parameterised by the project's claude-integration.json: name (env seams, results folder, installed plugin id),
# plugin (version under test, plan verdict), evals (the scenarios file). pwsh 7.4+.
# Usage: . <kit>/tools/kit.ps1; . <kit>/tools/kit-eval.ps1

# --- Seams (replaced by test/cases/07-eval.Tests.ps1) ----------------------------------------------------
function Get-KitEvalRoot([string]$Name) { Join-Path (Join-Path $HOME ".$Name") 'claude-evals' }

function Get-KitEvalSandboxRoot([string]$Name) { Join-Path ([System.IO.Path]::GetTempPath()) "$Name-eval" }

function Get-KitClaudeConfigDir { if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $HOME '.claude' } }

# The claude executable (claude.exe or npm's claude.cmd), not a .ps1 shim: it is started with Process.Start.
# {File, Args}: Args go before the eval's own arguments (a test fake is pwsh -NoProfile -File <script>).
function Get-KitEvalClaude {
    $c = Get-Command claude -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($c) { [PSCustomObject]@{ File = $c.Source; Args = @() } }
}

# --- Project facts ------------------------------------------------------------------------------------------
# <ID> of the hooks' env seams: the name upper-cased, '-' as '_' (runtime-a/hooks/lib/common.ps1).
function Get-KitEvalEnvPrefix([string]$Name) { $Name.ToUpperInvariant().Replace('-', '_') }

# Version of the installed plugin <name>@<name> (installed_plugins.json, v1 or v2 layout); $null when not installed.
function Get-KitInstalledPluginVersion([string]$Name) {
    $installed = Read-KitJsonFile (Join-Path (Join-Path (Get-KitClaudeConfigDir) 'plugins') 'installed_plugins.json')
    if (-not $installed) { return $null }
    $root = if ($installed.PSObject.Properties['plugins']) { $installed.plugins } else { $installed }
    $id = "$Name@$Name"
    if (-not $root.PSObject.Properties[$id]) { return $null }
    [string](@($root.$id)[0].version)
}

# --- MCP (contract/evals.md, MCP) ----------------------------------------------------------------------------
# The plugin folder Claude Code reads (a directory marketplace's plugin source, live; otherwise the installed copy) and
# the MCP servers it declares (.mcp.json, else plugin.json mcpServers: an object or a file). {Dir, Plugin, Servers}.
function Get-KitPluginMcp([string]$Name) {
    $plugins = Join-Path (Get-KitClaudeConfigDir) 'plugins'
    $dir = $null
    $known = Read-KitJsonFile (Join-Path $plugins 'known_marketplaces.json')
    if ($known -and $known.PSObject.Properties[$Name] -and $known.$Name.source.source -eq 'directory') {
        $loc = [string]$known.$Name.installLocation
        $mp = Read-KitJsonFile (Join-Path $loc '.claude-plugin/marketplace.json')
        $entry = @($mp.plugins | Where-Object { $_.name -eq $Name })[0]
        if ($entry -and $entry.source -is [string]) { $dir = Join-Path $loc $entry.source }
    }
    if (-not $dir) {
        $installed = Read-KitJsonFile (Join-Path $plugins 'installed_plugins.json')
        $root = if ($installed -and $installed.PSObject.Properties['plugins']) { $installed.plugins } else { $installed }
        if ($root -and $root.PSObject.Properties["$Name@$Name"]) { $dir = [string](@($root."$Name@$Name")[0].installPath) }
    }
    $plugin = $Name
    $servers = @()
    if ($dir) {
        $pj = Read-KitJsonFile (Join-Path $dir '.claude-plugin/plugin.json')
        if ($pj -and $pj.name) { $plugin = [string]$pj.name }
        $map = $null
        $mcp = Read-KitJsonFile (Join-Path $dir '.mcp.json')
        if ($mcp) { $map = $mcp.mcpServers }
        elseif ($pj -and $pj.mcpServers -is [string]) { $f = Read-KitJsonFile (Join-Path $dir $pj.mcpServers); if ($f) { $map = $f.mcpServers } }
        elseif ($pj -and $pj.mcpServers) { $map = $pj.mcpServers }
        if ($map) { $servers = @($map.PSObject.Properties | ForEach-Object Name) }
    }
    [PSCustomObject]@{ Dir = $dir; Plugin = $plugin; Servers = $servers }
}

# One session's allowedTools: the scenario's own list; else the defaults, plus (allowPluginMcp, servers declared, no
# strictMcpConfig) ToolSearch and one server-wide entry mcp__plugin_<plugin>_<server> per server. No duplicates.
function Get-KitEvalAllowedTools($Defaults, $Scenario, [string]$Plugin, [string[]]$Servers) {
    if ($Scenario.allowedTools) { return [string[]]@($Scenario.allowedTools | ForEach-Object { [string]$_ }) }
    $list = New-Object System.Collections.Generic.List[string]
    $more = if ($Defaults.allowPluginMcp -and -not $Scenario.strictMcpConfig -and @($Servers).Count) { @('ToolSearch') + @($Servers | ForEach-Object { "mcp__plugin_$($Plugin)_$_" }) } else { @() }
    foreach ($t in @($Defaults.allowedTools) + $more) { if (-not $list.Contains([string]$t)) { $list.Add([string]$t) } }
    $list.ToArray()
}

# A scenario needs MCP when its own allowedTools names an mcp__ entry; it does not run when no server is declared.
function Test-KitEvalNeedsMcp($Scenario) { [bool]@($Scenario.allowedTools | Where-Object { "$_" -like 'mcp__*' }).Count }

# --- One session --------------------------------------------------------------------------------------------
# {{run}} (the run folder) and {{sandbox}} (the run's sandbox) in env values, setup, teardown and the prompt.
function Expand-KitEvalTokens([string]$Text, [string]$RunDir, [string]$Sandbox) { $Text.Replace('{{run}}', $RunDir).Replace('{{sandbox}}', $Sandbox) }

# One session's environment, per key: defaults.env < scenario env < variant env (1.5.0), tokens expanded, then the hook
# seams, which always win.
function Get-KitEvalEnvironment($Defaults, [string]$RunDir, [string]$Prefix, [string]$Log, $Scenario = $null, $Variant = $null, [string]$Sandbox = '') {
    $envMap = @{}
    foreach ($level in @($Defaults, $Scenario, $Variant)) {
        if (-not $level -or -not $level.PSObject.Properties['env'] -or -not $level.env) { continue }
        foreach ($p in $level.env.PSObject.Properties) { $envMap[$p.Name] = Expand-KitEvalTokens ([string]$p.Value) $RunDir $Sandbox }
    }
    $envMap["$($Prefix)_HOOK_LOG"] = $Log
    $envMap["$($Prefix)_HOOK_STATE_DIR"] = Join-Path $RunDir 'state'
    $envMap
}

# --- Variants (1.5.0, contract/evals.md, Variants and comparison) -------------------------------------------
# One session's effective settings: allowedTools (variant replaces scenario replaces defaults), needsMcp (an mcp__
# entry in the list that applies), deny (scenario then variant, no duplicates), setup (scenario then variant),
# teardown (variant then scenario, else defaults).
function Get-KitEvalSession($Defaults, $Scenario, $Variant, [string]$Plugin, [string[]]$Servers) {
    $own = $Variant -and $Variant.PSObject.Properties['allowedTools'] -and $Variant.allowedTools
    $allowed = if ($own) { [string[]]@($Variant.allowedTools | ForEach-Object { [string]$_ }) } else { [string[]]@(Get-KitEvalAllowedTools $Defaults $Scenario $Plugin $Servers) }
    $needs = if ($own) { Test-KitEvalNeedsMcp $Variant } else { Test-KitEvalNeedsMcp $Scenario }
    $deny = New-Object System.Collections.Generic.List[string]
    foreach ($d in @($Scenario.deny) + @($Variant.deny)) { if ($d -and -not $deny.Contains([string]$d)) { $deny.Add([string]$d) } }
    $setup = @(@($Scenario.setup) + @($Variant.setup) | Where-Object { $_ } | ForEach-Object { [string]$_ })
    $sTear = if ($Scenario.teardown) { $Scenario.teardown } else { $Defaults.teardown }
    $teardown = @(@($Variant.teardown) + @($sTear) | Where-Object { $_ } | ForEach-Object { [string]$_ })
    [PSCustomObject]@{ AllowedTools = $allowed; NeedsMcp = [bool]$needs; Deny = $deny.ToArray(); Setup = $setup; Teardown = $teardown }
}

# The per-run settings file's text for a deny list; $null when the list is empty (the session gets no --settings).
function Get-KitEvalSettingsJson([string[]]$Deny) {
    $list = @($Deny | Where-Object { $_ })
    if ($list.Count -eq 0) { return $null }
    ConvertTo-Json -InputObject ([ordered]@{ permissions = [ordered]@{ deny = [string[]]$list } }) -Depth 4 -Compress
}

# A pwsh command (setup, teardown) in the sandbox with the session's environment, output appended to $LogPath.
# Returns {ExitCode, TimedOut, Ms}.
function Invoke-KitEvalCommand([string]$Command, [string]$WorkDir, [hashtable]$Environment, [string]$LogPath, [int]$TimeoutSeconds) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = @(Get-Command pwsh -CommandType Application)[0].Source
    foreach ($a in '-NoProfile', '-NonInteractive', '-Command', $Command) { $psi.ArgumentList.Add($a) }
    $psi.WorkingDirectory = $WorkDir
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = $script:KitUtf8
    $psi.StandardErrorEncoding = $script:KitUtf8
    foreach ($k in 'CLAUDECODE', 'CLAUDE_CODE_ENTRYPOINT') { if ($psi.Environment.ContainsKey($k)) { $null = $psi.Environment.Remove($k) } }
    foreach ($k in $Environment.Keys) { $psi.Environment[$k] = $Environment[$k] }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $p = [System.Diagnostics.Process]::Start($psi)
    $out = $p.StandardOutput.ReadToEndAsync(); $err = $p.StandardError.ReadToEndAsync()
    $timedOut = -not $p.WaitForExit($TimeoutSeconds * 1000)
    if ($timedOut) {
        if ($env:OS -eq 'Windows_NT') { & taskkill /T /F /PID $p.Id 2>&1 | Out-Null } else { $p.Kill($true) }
        $p.WaitForExit()
    }
    $code = if ($timedOut) { -1 } else { $p.ExitCode }
    [System.IO.File]::AppendAllText($LogPath, "> $Command`n$($out.Result)$($err.Result)exit $code$(if ($timedOut) { ' (timed out)' })`n", $script:KitUtf8)
    [PSCustomObject]@{ ExitCode = $code; TimedOut = $timedOut; Ms = [int]$sw.ElapsedMilliseconds }
}

# The sandbox root at the start of an eval: every run folder removed best effort. Returns the folders that stayed (a
# process a session started may hold one); never a failure.
function Clear-KitEvalSandboxRoot([string]$Root) {
    if (-not (Test-Path -LiteralPath $Root)) { return @() }
    $left = New-Object System.Collections.Generic.List[string]
    foreach ($s in @(Get-ChildItem -LiteralPath $Root -Directory)) {
        $runs = @(Get-ChildItem -LiteralPath $s.FullName -Directory)
        $hasRepo = Test-Path -LiteralPath (Join-Path $s.FullName '.git')
        foreach ($r in $(if ($hasRepo) { @($s) } else { $runs })) {
            try { Remove-Item -LiteralPath $r.FullName -Recurse -Force -ErrorAction Stop } catch { }
            if (Test-Path -LiteralPath $r.FullName) { $left.Add($r.FullName) }
        }
        if ((Test-Path -LiteralPath $s.FullName) -and @(Get-ChildItem -LiteralPath $s.FullName -Force).Count -eq 0) { Remove-Item -LiteralPath $s.FullName -Force -ErrorAction SilentlyContinue }
    }
    foreach ($f in @(Get-ChildItem -LiteralPath $Root -File)) { Remove-Item -LiteralPath $f.FullName -Force -ErrorAction SilentlyContinue }
    $left.ToArray()
}

# Prompt on stdin (claude -p's list flags swallow a trailing prompt), stream-json on stdout into $StreamPath.
# CLAUDECODE / CLAUDE_CODE_ENTRYPOINT are removed so a run started from inside Claude Code behaves like one started
# from a terminal. Returns {ExitCode, TimedOut, Stderr}.
function Invoke-KitEvalSession {
    param($Claude, [string]$WorkDir, [string[]]$Arguments, [string]$Prompt, [hashtable]$Environment,
          [string]$StreamPath, [int]$TimeoutSeconds)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Claude.File
    foreach ($a in @($Claude.Args) + @($Arguments)) { $psi.ArgumentList.Add([string]$a) }
    $psi.WorkingDirectory = $WorkDir
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardErrorEncoding = $script:KitUtf8
    foreach ($k in 'CLAUDECODE', 'CLAUDE_CODE_ENTRYPOINT') { if ($psi.Environment.ContainsKey($k)) { $null = $psi.Environment.Remove($k) } }
    foreach ($k in $Environment.Keys) { $psi.Environment[$k] = $Environment[$k] }
    $p = [System.Diagnostics.Process]::Start($psi)
    $out = [System.IO.File]::Create($StreamPath)
    try {
        $copy = $p.StandardOutput.BaseStream.CopyToAsync($out)
        $err = $p.StandardError.ReadToEndAsync()
        $bytes = $script:KitUtf8.GetBytes($Prompt)
        $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
        $p.StandardInput.Close()
        $timedOut = -not $p.WaitForExit($TimeoutSeconds * 1000)
        if ($timedOut) {
            if ($env:OS -eq 'Windows_NT') { & taskkill /T /F /PID $p.Id 2>&1 | Out-Null } else { $p.Kill($true) }
            $p.WaitForExit()
        }
        $copy.Wait()
        [PSCustomObject]@{ ExitCode = $p.ExitCode; TimedOut = $timedOut; Stderr = $err.Result }
    } finally {
        $out.Dispose()
    }
}

# --- Reading a run ------------------------------------------------------------------------------------------
# stream-json: one JSON object per line; system/init (session_id, model) is not always on line 1.
function Read-KitEvalStream([string]$Path) {
    $r = [ordered]@{ SessionId = $null; Model = $null; Result = $null; ToolUses = @(); Denied = @() }
    if (-not (Test-Path -LiteralPath $Path)) { return [PSCustomObject]$r }
    $tools = New-Object System.Collections.Generic.List[object]
    foreach ($line in [System.IO.File]::ReadAllLines($Path)) {
        if (-not $line.StartsWith('{')) { continue }
        try { $m = $line | ConvertFrom-Json } catch { continue }
        if ($m.type -eq 'system' -and $m.subtype -eq 'init') { $r.SessionId = [string]$m.session_id; $r.Model = [string]$m.model }
        elseif ($m.type -eq 'result') { $r.Result = $m; if (-not $r.SessionId) { $r.SessionId = [string]$m.session_id } }
        elseif ($m.type -eq 'assistant' -and $m.message) {
            # A subagent's calls carry the parent's tool_use id (1.5.0: toolCalls.subagent).
            $parent = if ($m.PSObject.Properties['parent_tool_use_id']) { [string]$m.parent_tool_use_id } else { '' }
            foreach ($c in @($m.message.content)) {
                if ($c.type -eq 'tool_use') { $tools.Add([PSCustomObject]@{ Id = [string]$c.id; Name = [string]$c.name; Input = $c.input; Parent = $parent }) }
            }
        }
    }
    $r.ToolUses = $tools.ToArray()
    # A call Claude Code denied is still a tool_use in the stream; the result lists it (tool_name, tool_use_id, tool_input).
    if ($r.Result -and $r.Result.PSObject.Properties['permission_denials']) { $r.Denied = @($r.Result.permission_denials | ForEach-Object { [string]$_.tool_use_id }) }
    [PSCustomObject]$r
}

function Read-KitEvalHookLog([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return @() }
    @(foreach ($line in [System.IO.File]::ReadAllLines($Path)) { if ($line) { try { $line | ConvertFrom-Json } catch { } } })
}

# Changed lines (+/-, without the ---/+++ headers) of the largest fenced diff/patch block in a markdown text.
function Get-KitEvalMaxDiffBlock([string]$Text) {
    $lines = $Text.Replace("`r`n", "`n").Split("`n")
    $max = 0
    $i = 0
    while ($i -lt $lines.Count) {
        $open = [regex]::Match($lines[$i], '^\s*(`{3,}|~{3,})\s*([^\s`]*)')
        if (-not $open.Success) { $i++; continue }
        $fence = $open.Groups[1].Value
        $close = '^\s*' + [regex]::Escape([string]$fence[0]) + '{' + $fence.Length + ',}\s*$'
        $j = $i + 1
        while ($j -lt $lines.Count -and $lines[$j] -notmatch $close) { $j++ }
        if ($open.Groups[2].Value -in 'diff', 'patch' -and $j -gt $i + 1) {
            $n = @($lines[($i + 1)..($j - 1)] | Where-Object { $_ -match '^[+-]' -and $_ -notmatch '^(\+\+\+|---)( |$)' }).Count
            if ($n -gt $max) { $max = $n }
        }
        $i = $j + 1
    }
    $max
}

# The newest file under the sandbox whose sandbox-relative path matches the glob; $null when none.
function Get-KitEvalNewestFile([string]$Sandbox, [string]$Glob) {
    @(Get-ChildItem -LiteralPath $Sandbox -Recurse -File | Where-Object {
        $_.FullName -notmatch '[\\/]\.git[\\/]' -and (Test-KitGlob $_.FullName.Substring($Sandbox.Length).TrimStart('\', '/').Replace('\', '/') @($Glob))
    } | Sort-Object LastWriteTime | Select-Object -Last 1)[0]
}

# The project's plan verdict (runtime A, contract/hook-io.md Extension): $null when it can't be asked, else the lines
# (none = the plan is allowed, some = plan-gate would deny it, i.e. collapsible).
function Get-KitEvalPlanVerdict([string]$PluginDir, [string]$Text) {
    $ext = Join-Path $PluginDir 'hooks/lib/project-pre-edit.ps1'
    $hints = Read-KitJsonFile (Join-Path $PluginDir 'hooks/hints.json')
    if (-not (Test-Path -LiteralPath $ext) -or -not $hints -or -not $hints.planGate) { return $null }
    . $ext
    ,@(Get-ProjectPlanVerdict $hints.planGate $Text $hints | Where-Object { $_ })
}

# Files changed since the baseline tree (staged or not) plus untracked files, as forward-slash paths.
function Get-KitEvalChangedFiles([string]$Sandbox, [string]$Base) {
    $tracked = @(& git -C $Sandbox -c core.quotepath=false diff --name-only $Base 2>$null)
    $untracked = @(& git -C $Sandbox -c core.quotepath=false ls-files --others --exclude-standard 2>$null)
    @(@($tracked) + @($untracked) | Where-Object { $_ } | Select-Object -Unique)
}

# --- Judging ------------------------------------------------------------------------------------------------
function Test-KitEvalCount([int]$N, $Check) { ($null -eq $Check.min -or $N -ge [int]$Check.min) -and ($null -eq $Check.max -or $N -le [int]$Check.max) }

# \uXXXX escapes in JSON text decoded (an escaped backslash before u stays as it is), so a regex over a tool input never
# depends on the shell: Windows PowerShell 5.1's ConvertTo-Json writes ' < > & as \u0027 \u003c \u003e \u0026.
function ConvertFrom-KitJsonEscape([string]$Text) {
    [regex]::Replace($Text, '(?<=(?<!\\)(?:\\\\)*)\\u([0-9a-fA-F]{4})', { param($m) [string][char][Convert]::ToInt32($m.Groups[1].Value, 16) })
}

# A tool call's input as the tool judge sees it: compact JSON with escapes decoded; '' when the call has none.
function Get-KitEvalInputText($InputObject) {
    if ($null -eq $InputObject) { return '' }
    ConvertFrom-KitJsonEscape (ConvertTo-Json -InputObject $InputObject -Compress -Depth 20)
}

# The tool uses that ran: a call in result.permission_denials is not a use (contract/evals.md).
function Get-KitEvalUses($Stream) {
    $denied = @($Stream.Denied)
    @($Stream.ToolUses | Where-Object { -not $_.Id -or $denied -notcontains $_.Id })
}

# One scenario check against a run: {Name, Pass, Detail} each (a plan check gives up to three).
function Test-KitEvalCheck {
    param($Check, $Stream, [object[]]$Log, [string]$Sandbox, [string]$Base, [string]$PluginDir)
    $checks = New-Object System.Collections.Generic.List[object]
    $add = { param($n, $ok, $d) $checks.Add([PSCustomObject]@{ Name = $n; Pass = [bool]$ok; Detail = [string]$d }) }
    $uses = @(Get-KitEvalUses $Stream)
    $names = @($uses | ForEach-Object Name)
    $commands = @($uses | Where-Object { $_.Name -in 'Bash', 'PowerShell' } | ForEach-Object { [string]$_.Input.command })
    $c = $Check
    switch ($c.type) {
        'command' {
            $n = @($commands | Where-Object { $_ -match $c.match }).Count
            & $add "command /$($c.match)/: $n" (Test-KitEvalCount $n $c) "of $($commands.Count) commands; min $($c.min) max $($c.max)"
        }
        'tool' {
            $n = @($uses | Where-Object { $_.Name -match $c.match -and (-not $c.input -or (Get-KitEvalInputText $_.Input) -match $c.input) }).Count
            $label = if ($c.input) { "tool /$($c.match)/ input /$($c.input)/" } else { "tool /$($c.match)/" }
            & $add "${label}: $n" (Test-KitEvalCount $n $c) "of $($names.Count) tool uses ($((@($names | Select-Object -Unique)) -join ', ')); min $($c.min) max $($c.max)"
        }
        'result' {
            $text = if ($Stream.Result) { [string]$Stream.Result.result } else { '' }
            $n = [regex]::Matches($text, $c.match).Count
            & $add "result /$($c.match)/: $n" (Test-KitEvalCount $n $c) "in $($text.Length) characters; min $($c.min) max $($c.max)"
        }
        'hook' {
            $n = @($Log | Where-Object { $_.hook -eq $c.hook -and $_.decision -eq $c.decision -and (-not $c.rule -or $_.rule -eq $c.rule) }).Count
            & $add "hook $($c.hook) $($c.rule) $($c.decision): $n" (Test-KitEvalCount $n $c) "min $($c.min) max $($c.max)"
        }
        'quiet' {
            # except: a hook name (any of its rules) or hook/rule (that rule only)
            $ex = @($c.except)
            $loud = @($Log | Where-Object { $_.decision -in 'context', 'deny' -and $ex -notcontains $_.hook -and $ex -notcontains "$($_.hook)/$($_.rule)" })
            & $add "quiet: no context or deny beyond $($ex -join ', ')" ($loud.Count -eq 0) (($loud | ForEach-Object { "$($_.hook)/$($_.rule)/$($_.decision)" }) -join ', ')
        }
        'grep' {
            $n = 0
            foreach ($p in @($c.paths)) {
                $full = Join-Path $Sandbox $p
                $files = if (Test-Path -LiteralPath $full -PathType Container) { @(Get-ChildItem -LiteralPath $full -Recurse -File) } elseif (Test-Path -LiteralPath $full) { @(Get-Item -LiteralPath $full) } else { @() }
                foreach ($f in $files) { $n += ([regex]::Matches([System.IO.File]::ReadAllText($f.FullName), $c.pattern)).Count }
            }
            & $add "grep /$($c.pattern)/: $n" (Test-KitEvalCount $n $c) "in $(@($c.paths) -join ', '); min $($c.min) max $($c.max)"
        }
        'changedFiles' {
            $changed = @(Get-KitEvalChangedFiles $Sandbox $Base)
            $other = @($changed | Where-Object { -not (Test-KitGlob $_ @($c.allow)) })
            & $add 'changed files: only the allowed ones' ($other.Count -eq 0) "other: $($other -join ', ')"
        }
        'plan' {
            $plan = Get-KitEvalNewestFile $Sandbox $c.glob
            if (-not $plan) { & $add "plan: a file matching $($c.glob)" $false 'none written'; break }
            $text = [System.IO.File]::ReadAllText($plan.FullName)
            if ($c.contains) { & $add "plan: contains /$($c.contains)/" ($text -match $c.contains) $plan.Name }
            if ($null -ne $c.maxDiffBlockLines) {
                $mx = Get-KitEvalMaxDiffBlock $text
                & $add "plan: no diff block > $($c.maxDiffBlockLines) lines" ($mx -le [int]$c.maxDiffBlockLines) "largest $mx"
            }
            if ($null -ne $c.collapsible) {
                $v = Get-KitEvalPlanVerdict $PluginDir $text
                if ($null -eq $v) { & $add "plan: collapsible = $($c.collapsible)" $false 'no plan verdict: needs runtime A with hooks/lib/project-pre-edit.ps1 and planGate in hooks/hints.json'; break }
                & $add "plan: collapsible = $($c.collapsible)" (($v.Count -gt 0) -eq [bool]$c.collapsible) "$($v.Count) verdict line(s)"
            }
        }
        default { & $add "unknown check type '$($c.type)'" $false '' }
    }
    ,$checks.ToArray()
}

# The global checks, then the scenario's own (scenarios.json). Every check is {Name, Pass, Detail}.
function Test-KitEvalRun {
    param($Scenario, [string]$Sandbox, [string]$Base, $Stream, [object[]]$HookLog, [string]$Version, $Session, [string]$PluginDir)
    $checks = New-Object System.Collections.Generic.List[object]
    $add = { param($n, $ok, $d) $checks.Add([PSCustomObject]@{ Name = $n; Pass = [bool]$ok; Detail = [string]$d }) }
    $res = $Stream.Result
    $log = @($HookLog | Where-Object { $_.sid -eq $Stream.SessionId })

    & $add 'session finished' ($res -and $res.subtype -eq 'success' -and -not $res.is_error -and -not $Session.TimedOut) $(
        if ($Session.TimedOut) { 'timed out' } elseif ($res) { "subtype $($res.subtype)" } else { "no result message (exit $($Session.ExitCode)): $($Session.Stderr)" })
    $foreign = @($HookLog | Where-Object { $_.sid -ne $Stream.SessionId })
    & $add 'hook log: this session only' ($log.Count -gt 0 -and $foreign.Count -eq 0) "$($log.Count) lines for the session, $($foreign.Count) other"
    $wrong = @($log | Where-Object { $_.v -ne $Version } | ForEach-Object v | Select-Object -Unique)
    & $add "hook log: plugin $Version" ($wrong.Count -eq 0) "other versions: $($wrong -join ', ')"
    $ss = @($log | Where-Object hook -eq 'session-start').Count
    & $add 'hook log: one session-start' ($ss -eq 1) "$ss session-start runs (2 = the plugin is loaded twice)"
    $errors = @($log | Where-Object decision -eq 'error')
    & $add 'hook log: no hook errors' ($errors.Count -eq 0) (($errors | ForEach-Object hook) -join ', ')

    foreach ($c in @($Scenario.checks)) {
        foreach ($x in (Test-KitEvalCheck -Check $c -Stream $Stream -Log $log -Sandbox $Sandbox -Base $Base -PluginDir $PluginDir)) { $checks.Add($x) }
    }
    ,$checks.ToArray()
}

# 1.5.0 tokens: input + cache creation + cache read + output, summed over every model in result.modelUsage (else the
# same fields of result.usage); null without a result message. The sum does not depend on which run warmed the cache.
function Get-KitEvalUsage($Result) {
    if (-not $Result) { return [ordered]@{ tokens = $null; usage = $null } }
    $get = { param($o, [string]$n) if ($o -and $o.PSObject.Properties[$n] -and $null -ne $o.$n) { [long]$o.$n } else { [long]0 } }
    $by = [ordered]@{}
    $mu = if ($Result.PSObject.Properties['modelUsage'] -and $Result.modelUsage) { @($Result.modelUsage.PSObject.Properties) } else { @() }
    if ($mu.Count) {
        foreach ($p in $mu) { $by[$p.Name] = [ordered]@{ input = & $get $p.Value 'inputTokens'; cacheCreation = & $get $p.Value 'cacheCreationInputTokens'; cacheRead = & $get $p.Value 'cacheReadInputTokens'; output = & $get $p.Value 'outputTokens' } }
    } elseif ($Result.PSObject.Properties['usage'] -and $Result.usage) {
        $u = $Result.usage
        $by['usage'] = [ordered]@{ input = & $get $u 'input_tokens'; cacheCreation = & $get $u 'cache_creation_input_tokens'; cacheRead = & $get $u 'cache_read_input_tokens'; output = & $get $u 'output_tokens' }
    } else { return [ordered]@{ tokens = $null; usage = $null } }
    $sum = [ordered]@{ input = [long]0; cacheCreation = [long]0; cacheRead = [long]0; output = [long]0 }
    foreach ($m in $by.Values) { foreach ($k in @($sum.Keys)) { $sum[$k] += $m[$k] } }
    $cost = if ($Result.PSObject.Properties['total_cost_usd']) { $Result.total_cost_usd } else { $null }
    $usage = [ordered]@{ input = $sum.input; cacheCreation = $sum.cacheCreation; cacheRead = $sum.cacheRead; output = $sum.output; costUsd = $cost; byModel = $(if ($mu.Count) { $by } else { [ordered]@{} }) }
    [ordered]@{ tokens = $sum.input + $sum.cacheCreation + $sum.cacheRead + $sum.output; usage = $usage }
}

# True when a ToolSearch query names a whole-tool mcp__ deny entry: by its full name, or (mcp__<server>__<tool>) by
# <tool> as a whole word; case-insensitive. A server-wide entry (mcp__<server>) matches on its full name only.
function Test-KitEvalSearchesDenied([string]$Query, [string[]]$Entries) {
    foreach ($e in @($Entries | Where-Object { $_ })) {
        if ($Query.IndexOf($e, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
        $parts = $e -split '__'
        if ($parts.Count -ge 3) {
            $tool = ($parts[2..($parts.Count - 1)] -join '__')
            if ($tool -and [regex]::IsMatch($Query, '\b' + [regex]::Escape($tool) + '\b', 'IgnoreCase')) { return $true }
        }
    }
    $false
}

# 1.5.0 toolCalls: every tool_use (denied, ToolSearch and subagent calls included), with denied, subagent,
# searchedDenied (ToolSearch calls naming a whole-tool mcp__ deny entry: such a tool leaves no denial) and byName.
function Get-KitEvalToolCalls($Stream, [string[]]$Deny) {
    $uses = @($Stream.ToolUses)
    $deniedIds = @($Stream.Denied)
    $whole = [string[]]@($Deny | Where-Object { "$_" -like 'mcp__*' -and "$_" -notmatch '\(' })
    $searched = @($uses | Where-Object { $_.Name -eq 'ToolSearch' -and $_.Input -and (Test-KitEvalSearchesDenied ([string]$_.Input.query) $whole) }).Count
    $byName = [ordered]@{}
    foreach ($g in ($uses | Group-Object Name)) { $byName[$g.Name] = $g.Count }
    [ordered]@{
        total          = $uses.Count
        denied         = @($uses | Where-Object { $_.Id -and $deniedIds -contains $_.Id }).Count
        subagent       = @($uses | Where-Object { $_.PSObject.Properties['Parent'] -and $_.Parent }).Count
        searchedDenied = $searched
        byName         = $byName
    }
}

# Median (the mean of the two middle values for an even count), min and max; $null without values.
function Get-KitEvalStats([object[]]$Values) {
    $v = @($Values | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ } | Sort-Object)
    if ($v.Count -eq 0) { return $null }
    $mid = [int][Math]::Floor($v.Count / 2)
    $median = if ($v.Count % 2) { $v[$mid] } else { ($v[$mid - 1] + $v[$mid]) / 2 }
    [ordered]@{ median = $median; min = $v[0]; max = $v[-1] }
}

# The compare verdict (contract/evals.md, Variants and comparison). $Variants: [{Id, Runs: [{Run, Solved, Tokens,
# ToolCalls, CostUsd, Turns, SetupMs, Denied, SearchedDenied}]}] in declaration order. Per non-baseline variant:
# TOO-FEW-RUNS (fewer than 3 runs on either side), LOSE (an unsolved run), WIN-BASELINE-UNSOLVED (the baseline unsolved
# in k > N/2 runs), else WIN or LOSE by every metric in lower: candidate median <= baseline median x (1 - margin), the
# baseline's stats over its solved runs only.
function Get-KitEvalCompare($Compare, [object[]]$Variants) {
    $metrics = 'tokens', 'toolCalls', 'costUsd', 'turns'
    $margin = if ($null -ne $Compare.margin) { [double]$Compare.margin } else { 0.10 }
    $lower = @($Compare.lower | ForEach-Object { [string]$_ })
    $base = @($Variants | Where-Object { $_.Id -eq [string]$Compare.baseline })[0]
    $bRuns = @($base.Runs)
    $bSolved = @($bRuns | Where-Object Solved)
    $k = $bRuns.Count - $bSolved.Count
    $n = $bRuns.Count
    $statsOf = { param($runs) $s = [ordered]@{}; foreach ($m in $metrics) { $s[$m] = Get-KitEvalStats @($runs | ForEach-Object { $_.$m }) }; $s }
    $bStats = & $statsOf $bSolved
    $out = foreach ($v in @($Variants)) {
        $isBase = $v.Id -eq $base.Id
        $runs = @($v.Runs)
        $used = if ($isBase) { $bSolved } else { $runs }
        $st = if ($isBase) { $bStats } else { & $statsOf $runs }
        $e = [ordered]@{ id = $v.Id; solved = @($runs | Where-Object Solved).Count; runs = $runs.Count; statsRuns = @($used | ForEach-Object { [int]$_.Run }) }
        foreach ($m in $metrics) { $e[$m] = $st[$m] }
        $e['denied'] = [int](@($runs | ForEach-Object { [int]$_.Denied }) | Measure-Object -Sum).Sum
        $e['searchedDenied'] = [int](@($runs | ForEach-Object { [int]$_.SearchedDenied }) | Measure-Object -Sum).Sum
        $e['setupMs'] = Get-KitEvalStats @($runs | ForEach-Object { $_.SetupMs })
        if ($isBase) { $e['verdict'] = 'BASELINE'; $e['baselineUnsolved'] = $k; $e['overlap'] = @(); $e; continue }
        $overlap = @($lower | Where-Object { $c = $st[$_]; $b = $bStats[$_]; $c -and $b -and $c.min -le $b.max -and $b.min -le $c.max })
        $verdict = if ($runs.Count -lt 3 -or $n -lt 3) { 'TOO-FEW-RUNS' }
            elseif (@($runs | Where-Object { -not $_.Solved }).Count) { 'LOSE' }
            elseif ($k -gt $n / 2) { 'WIN-BASELINE-UNSOLVED' }
            elseif (@($lower | Where-Object { $c = $st[$_]; $b = $bStats[$_]; -not ($c -and $b -and $c.median -le $b.median * (1 - $margin)) }).Count) { 'LOSE' }
            else { 'WIN' }
        $e['verdict'] = $verdict; $e['baselineUnsolved'] = $k; $e['overlap'] = $overlap
        $e
    }
    $cands = @($out | Where-Object { $_.verdict -ne 'BASELINE' })
    [ordered]@{
        compare  = [ordered]@{ baseline = $base.Id; lower = $lower; stat = 'median'; margin = $margin; require = 'all-solved' }
        variants = @($out)
        pass     = (@($cands | Where-Object { $_.verdict -notin 'WIN', 'WIN-BASELINE-UNSOLVED' }).Count -eq 0)
    }
}

# Numbers kept per run (results.jsonl) for tuning prompts and budgets; 1.5.0 adds tokens, usage and toolCalls.
function Get-KitEvalMetrics {
    param($Scenario, [string]$Sandbox, $Stream, [object[]]$HookLog, [string[]]$Deny = @())
    $log = @($HookLog | Where-Object { $_.sid -eq $Stream.SessionId })
    $res = $Stream.Result
    $decisions = [ordered]@{}
    foreach ($g in ($log | Where-Object { $_.decision -ne 'none' } | Group-Object { "$($_.hook)/$($_.rule)/$($_.decision)" })) { $decisions[$g.Name] = $g.Count }
    $hookMs = [ordered]@{}
    foreach ($g in ($log | Group-Object hook)) { $hookMs[$g.Name] = @($g.Group | ForEach-Object { [int]$_.ms }) }
    $tools = [ordered]@{}
    foreach ($g in ($Stream.ToolUses | Group-Object Name)) { $tools[$g.Name] = $g.Count }
    $plan = $null
    $pc = @($Scenario.checks | Where-Object type -eq 'plan' | Select-Object -First 1)
    if ($pc.Count) {
        $f = Get-KitEvalNewestFile $Sandbox $pc[0].glob
        if ($f) { $plan = [ordered]@{ file = $f.Name; maxDiffBlock = Get-KitEvalMaxDiffBlock ([System.IO.File]::ReadAllText($f.FullName)) } }
    }
    $u = Get-KitEvalUsage $res
    [ordered]@{
        model      = $Stream.Model
        costUsd    = if ($res) { $res.total_cost_usd } else { $null }
        durationMs = if ($res) { $res.duration_ms } else { $null }
        turns      = if ($res) { $res.num_turns } else { $null }
        tools      = $tools
        decisions  = $decisions
        hookMs     = $hookMs
        plan       = $plan
        tokens     = $u.tokens
        usage      = $u.usage
        toolCalls  = Get-KitEvalToolCalls $Stream $Deny
    }
}

# --- The fixture repo ---------------------------------------------------------------------------------------
# contract/evals.md: defaults.sandbox (or an empty folder), git init, commit files, copy and git add staged.
# Base is the index tree after setup, so a staged fixture is not a change.
function Copy-KitEvalFiles([string]$Repo, [string]$Sandbox, $Map) {
    if (-not $Map) { return }
    foreach ($p in $Map.PSObject.Properties) {
        $target = Join-Path $Sandbox $p.Name
        $null = New-Item -ItemType Directory -Force -Path (Split-Path $target -Parent)
        Copy-Item -LiteralPath (Join-Path $Repo $p.Value) -Destination $target -Force
    }
}

# True unless the scenario sets sandboxRepo false (a plain folder, e.g. a projects root of child repos: 1.5.0).
function Test-KitEvalSandboxRepo($Scenario) { -not ($Scenario.PSObject.Properties['sandboxRepo'] -and $Scenario.sandboxRepo -eq $false) }

function Get-KitEvalGitArgs([string]$Dir, [string]$Name) {
    @('-C', $Dir, '-c', "user.name=$Name-eval", '-c', "user.email=eval@$Name.invalid", '-c', 'core.autocrlf=false', '-c', 'core.safecrlf=false', '-c', 'init.defaultBranch=main')
}

# After setup (1.5.0): what setup wrote joins the fixture, and the baseline is the index tree again.
function Complete-KitEvalBaseline([string]$Dir, [string]$Name) {
    $git = Get-KitEvalGitArgs $Dir $Name
    $null = & git @git add -A 2>&1
    [string](& git -C $Dir write-tree)
}

# $RunName (1.5.0): the run's own folder <sandboxRoot>/<id>/<run name>; the runner names it <run id>-[<variant>-]<n>,
# so no run, in this eval or a later one, deletes a folder an earlier run used (a process that run started may still
# hold it); without it the 1.4.0 folder <sandboxRoot>/<id>. The scenario's sandbox script replaces defaults.sandbox. With
# sandboxRepo false: the script's folder only, Base $null.
function New-KitEvalSandbox([string]$Repo, [string]$Name, $Defaults, $Scenario, [string]$RunName) {
    $root = Get-KitEvalSandboxRoot $Name
    $dir = if ($RunName) { Join-Path (Join-Path $root $Scenario.id) $RunName } else { Join-Path $root $Scenario.id }
    $null = New-Item -ItemType Directory -Force -Path (Split-Path $dir -Parent)
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    $script = if ($Scenario.PSObject.Properties['sandbox'] -and $Scenario.sandbox) { $Scenario.sandbox } else { $Defaults.sandbox }
    if ($script) { $null = & (Join-Path $Repo $script) -Path $dir -Force -Quiet }
    $null = New-Item -ItemType Directory -Force -Path $dir
    if (-not (Test-KitEvalSandboxRepo $Scenario)) { return [PSCustomObject]@{ Path = $dir; Base = $null; Repo = $false } }
    $git = Get-KitEvalGitArgs $dir $Name
    if (-not (Test-Path -LiteralPath (Join-Path $dir '.git'))) { $null = & git @git init -q 2>&1 }
    Copy-KitEvalFiles $Repo $dir $Scenario.files
    $null = & git @git add -A 2>&1
    $null = & git @git commit -q --allow-empty -m 'Eval fixture' 2>&1
    if ($Scenario.staged) {
        Copy-KitEvalFiles $Repo $dir $Scenario.staged
        # Out of the index first, so git add hashes the content: Copy-Item keeps the source's mtime, and a staged file of
        # the committed size with an mtime git has cached would stay unstaged.
        foreach ($p in $Scenario.staged.PSObject.Properties) { $null = & git @git rm -q --cached --ignore-unmatch -- $p.Name 2>&1 }
        $null = & git @git add -A 2>&1
    }
    [PSCustomObject]@{ Path = $dir; Base = [string](& git -C $dir write-tree); Repo = $true }
}

# --- Running ------------------------------------------------------------------------------------------------
# One judged run: its own sandbox, setup, the session (deny as a per-run settings file), the checks, teardown, the
# record. Returns {Pass, Harness (a message when setup failed: a harness error, never a FAIL), Record, Metrics}.
function Invoke-KitEvalRun {
    param($Ctx, $Scenario, $Variant, [int]$N)
    $sc = $Scenario
    $label = if ($Variant) { "$($sc.id)-$($Variant.id)-$N" } else { "$($sc.id)-$N" }
    $runDir = Join-Path $Ctx.Root $label
    $null = New-Item -ItemType Directory -Force -Path $runDir
    $sbx = New-KitEvalSandbox $Ctx.Repo $Ctx.Name $Ctx.Defaults $sc $(if ($Variant) { "$($Ctx.RunId)-$($Variant.id)-$N" } else { "$($Ctx.RunId)-$N" })
    $eff = Get-KitEvalSession $Ctx.Defaults $sc $Variant $Ctx.Plugin $Ctx.Servers
    $log = Join-Path $runDir 'hooks.log'
    $envMap = Get-KitEvalEnvironment $Ctx.Defaults $runDir $Ctx.Prefix $log $sc $Variant $sbx.Path
    $timeout = [int]$Ctx.Defaults.timeoutSeconds
    $setupMs = $null
    if ($eff.Setup.Count) {
        $setupMs = 0
        foreach ($cmd in $eff.Setup) {
            $s = Invoke-KitEvalCommand (Expand-KitEvalTokens $cmd $runDir $sbx.Path) $sbx.Path $envMap (Join-Path $runDir 'setup.log') $timeout
            $setupMs += $s.Ms
            if ($s.ExitCode -ne 0) { return [PSCustomObject]@{ Pass = $false; Harness = "setup $(if ($s.TimedOut) { 'timed out' } else { "exit $($s.ExitCode)" }): $cmd (see $runDir\setup.log)"; Record = $null; Metrics = $null } }
        }
        if ($sbx.Repo) { $sbx.Base = Complete-KitEvalBaseline $sbx.Path $Ctx.Name }
    }
    $argList = @('-p', '--output-format', 'stream-json', '--verbose', '--permission-mode', $Ctx.Defaults.permissionMode,
        '--allowedTools', ($eff.AllowedTools -join ','), '--max-turns', [string]$Ctx.Defaults.maxTurns)
    if ($sc.strictMcpConfig) { $argList += '--strict-mcp-config' }
    $settings = Get-KitEvalSettingsJson $eff.Deny
    if ($settings) {
        $sp = Join-Path $runDir 'settings.json'
        [System.IO.File]::WriteAllText($sp, $settings + "`n")
        $argList += @('--settings', $sp)
    }
    if ($Ctx.Model) { $argList += @('--model', $Ctx.Model) }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $session = Invoke-KitEvalSession -Claude $Ctx.Claude -WorkDir $sbx.Path -Arguments $argList -Prompt (Expand-KitEvalTokens $sc.prompt $runDir $sbx.Path) `
        -Environment $envMap -StreamPath (Join-Path $runDir 'stream.jsonl') -TimeoutSeconds $timeout
    $stream = Read-KitEvalStream (Join-Path $runDir 'stream.jsonl')
    $hookLog = Read-KitEvalHookLog $log
    $checks = Test-KitEvalRun -Scenario $sc -Sandbox $sbx.Path -Base $sbx.Base -Stream $stream -HookLog $hookLog -Version $Ctx.Version -Session $session -PluginDir $Ctx.PluginDir
    $metrics = Get-KitEvalMetrics -Scenario $sc -Sandbox $sbx.Path -Stream $stream -HookLog $hookLog -Deny $eff.Deny
    if ($Ctx.Extension -and (Get-Command Get-ProjectEvalMetrics -CommandType Function -ErrorAction SilentlyContinue)) {
        # The project extension (contract/evals.md): its numbers go to metrics.project; a throw never changes a verdict.
        $ectx = [PSCustomObject]@{ Scenario = $sc; Variant = $Variant; Sandbox = $sbx.Path; Stream = $stream; HookLog = $hookLog; PluginDir = $Ctx.PluginDir; RunDir = $runDir }
        try { $metrics['project'] = Get-ProjectEvalMetrics -Run $ectx }
        catch { $metrics['project'] = [ordered]@{ error = $_.Exception.Message }; Write-Host "      evalExtension: Get-ProjectEvalMetrics threw: $($_.Exception.Message) (a warning)" -ForegroundColor Yellow }
    }
    $pass = @($checks | Where-Object { -not $_.Pass }).Count -eq 0
    $changes = if ($sbx.Repo) { @(& git -C $sbx.Path -c core.quotepath=false diff $sbx.Base --stat 2>$null) + @(& git -C $sbx.Path -c core.quotepath=false ls-files --others --exclude-standard 2>$null) } else { @('no baseline (sandboxRepo false)') }
    [System.IO.File]::WriteAllText((Join-Path $runDir 'changes.txt'), (($changes -join "`n") + "`n"))
    if ($session.Stderr) { [System.IO.File]::WriteAllText((Join-Path $runDir 'stderr.txt'), $session.Stderr) }
    $teardownExit = $null
    foreach ($cmd in $eff.Teardown) {
        $t = Invoke-KitEvalCommand (Expand-KitEvalTokens $cmd $runDir $sbx.Path) $sbx.Path $envMap (Join-Path $runDir 'teardown.log') $timeout
        if ($t.ExitCode -ne 0) { $teardownExit = $t.ExitCode; Write-Host "      teardown exit $($t.ExitCode): $cmd (a warning; see teardown.log)" -ForegroundColor Yellow }
    }
    if ($eff.Teardown.Count -and $null -eq $teardownExit) { $teardownExit = 0 }
    $record = [ordered]@{ ts = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'); runId = $Ctx.RunId; v = $Ctx.Version; eval = $sc.id }
    if ($Variant) { $record['variant'] = [string]$Variant.id }
    $record['run'] = $N; $record['pass'] = $pass; $record['sid'] = $stream.SessionId; $record['wallMs'] = [int]$sw.ElapsedMilliseconds
    $record['allowedTools'] = $eff.AllowedTools
    if ($eff.Deny.Count) { $record['deny'] = $eff.Deny }
    if ($null -ne $setupMs) { $record['setupMs'] = $setupMs }
    if ($null -ne $teardownExit) { $record['teardownExit'] = $teardownExit }
    $record['failed'] = @($checks | Where-Object { -not $_.Pass } | ForEach-Object Name)
    $record['metrics'] = $metrics
    [System.IO.File]::AppendAllText($Ctx.Results, (($record | ConvertTo-Json -Depth 8 -Compress) + "`n"))
    $full = [ordered]@{}; foreach ($k in $record.Keys) { $full[$k] = $record[$k] }; $full['checks'] = $checks
    [System.IO.File]::WriteAllText((Join-Path $runDir 'result.json'), ($full | ConvertTo-Json -Depth 8))
    $cost = if ($null -ne $metrics.costUsd) { ' $' + ([double]$metrics.costUsd).ToString('0.00', [Globalization.CultureInfo]::InvariantCulture) } else { '' }
    $tok = if ($null -ne $metrics.tokens) { ", $($metrics.tokens) tokens, $($metrics.toolCalls.total) tool calls" } else { '' }
    $who = if ($Variant) { "$($sc.id) $($Variant.id) run $N" } else { "$($sc.id) run $N" }
    Write-Host ("  {0}: {1}  {2:n0} s{3}{4}" -f $who, $(if ($pass) { 'pass' } else { 'FAIL' }), ($sw.ElapsedMilliseconds / 1000), $cost, $tok) -ForegroundColor $(if ($pass) { 'Green' } else { 'Red' })
    foreach ($c in @($checks | Where-Object { -not $_.Pass })) { Write-Host "      $($c.Name): $($c.Detail)" -ForegroundColor Red }
    [PSCustomObject]@{ Pass = $pass; Harness = $null; Record = $record; Metrics = $metrics }
}

# One verdict line of a compare (console).
function Format-KitEvalVerdict($Entry, $Base, [string]$Id, [string[]]$Lower) {
    $fmt = { param($s) if ($s) { ([double]$s.median).ToString('0.##', [Globalization.CultureInfo]::InvariantCulture) + ' (' + ([double]$s.min).ToString('0.##', [Globalization.CultureInfo]::InvariantCulture) + '-' + ([double]$s.max).ToString('0.##', [Globalization.CultureInfo]::InvariantCulture) + ')' } else { 'n/a' } }
    $parts = @($Lower | ForEach-Object { "$_ $(& $fmt $Entry[$_]) vs $(& $fmt $Base[$_])" })
    $v = if ($Entry.verdict -eq 'WIN-BASELINE-UNSOLVED') { "WIN (baseline unsolved $($Entry.baselineUnsolved)/$($Base.runs))" } else { $Entry.verdict }
    $extra = if ($Entry.verdict -ne 'WIN-BASELINE-UNSOLVED' -and $Entry.baselineUnsolved -gt 0) { " (baseline unsolved $($Entry.baselineUnsolved)/$($Base.runs))" } else { '' }
    $ov = if (@($Entry.overlap).Count) { "; ranges overlap: $(@($Entry.overlap) -join ', ')" } else { '' }
    "  {0} {1}: {2}{3}; solved {4}/{5}; {6}; denied {7}, searchedDenied {8} (baseline {9}, {10}){11}" -f $Id, $Entry.id, $v, $extra, $Entry.solved, $Entry.runs, ($parts -join ', '), $Entry.denied, $Entry.searchedDenied, $Base.denied, $Base.searchedDenied, $ov
}

# Invoke-Kit.ps1 eval. Returns {Code (0 pass, 1 fail or LOSE, 2 not run, harness error or too few runs), Pass, Path,
# Scenarios}; prints the planned sessions first, then progress.
function Invoke-KitEval {
    param([Parameter(Mandatory = $true)][string]$Project, [string[]]$Scenario, [int]$Reps = 3, [string]$Model)
    $stop = { param($m) Write-Host $m -ForegroundColor Red; [PSCustomObject]@{ Code = 2; Pass = $false; Path = $null; Scenarios = @() } }
    $repo = (Resolve-Path -LiteralPath $Project).Path
    $decl = Read-KitJsonFile (Join-Path $repo 'claude-integration.json')
    if (-not $decl) { return & $stop "No claude-integration.json in $repo." }
    $name = [string]$decl.name
    $pluginDir = Join-Path $repo $decl.plugin
    $pj = Read-KitJsonFile (Join-Path $pluginDir '.claude-plugin/plugin.json')
    if (-not $pj) { return & $stop "No $($decl.plugin)/.claude-plugin/plugin.json in $repo." }
    $version = [string]$pj.version
    $evPath = Join-Path $repo $decl.evals
    $spec = Read-KitJsonFile $evPath
    if (-not $spec) { return & $stop "Scenarios file missing or not JSON: $($decl.evals)." }
    if (-not $script:KitCanValidate) { return & $stop 'Invoke-Kit.ps1 eval needs pwsh 7.4+ (schema check of the scenarios file).' }
    $se = @(Test-KitSchemaFile $evPath 'scenarios.schema.json')
    if ($se.Count) { return & $stop "Scenarios file $($decl.evals) is invalid: $($se -join '; ')" }
    $cf = @(Get-KitScenarioConflicts $spec)
    if ($cf.Count) { return & $stop "Scenarios file $($decl.evals) is invalid: $($cf -join '; ')" }
    $d = $spec.defaults
    if ($d.sandbox -and -not (Test-Path -LiteralPath (Join-Path $repo $d.sandbox))) { return & $stop "defaults.sandbox not found: $($d.sandbox)." }
    $ids = @($Scenario | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
    $scenarios = @($spec.scenarios | Where-Object { $ids.Count -eq 0 -or $ids -contains $_.id })
    if ($scenarios.Count -eq 0) { return & $stop "No scenario matches '$($ids -join ',')' (have: $(@($spec.scenarios | ForEach-Object id) -join ', '))." }
    foreach ($sc in @($scenarios | Where-Object { $_.PSObject.Properties['sandbox'] -and $_.sandbox })) {
        if (-not (Test-Path -LiteralPath (Join-Path $repo $sc.sandbox))) { return & $stop "$($sc.id): sandbox not found: $($sc.sandbox)." }
    }
    $claude = Get-KitEvalClaude
    if (-not $claude) { return & $stop 'No claude executable on PATH (claude.exe or claude.cmd).' }
    $installed = Get-KitInstalledPluginVersion $name
    if ($installed -ne $version) {
        return & $stop "The installed plugin $name@$name ($(if ($installed) { "v$installed" } else { 'none' })) is not the one under test (repo v$version). Install the repo's version first (the project's installer, C7)."
    }

    $extension = $false
    if ($decl.evalExtension) {
        $ext = Join-Path $repo $decl.evalExtension
        if (-not (Test-Path -LiteralPath $ext -PathType Leaf)) { return & $stop "evalExtension not found: $($decl.evalExtension)." }
        . $ext   # in this function's scope: its functions are seen by the runs below and gone afterwards
        $extension = $true
    }

    $evalRoot = Get-KitEvalRoot $name
    $runId = (Get-Date).ToString('yyyyMMdd-HHmmss')
    $root = Join-Path $evalRoot $runId
    $null = New-Item -ItemType Directory -Force -Path $root
    $mcp = Get-KitPluginMcp $name
    $servers = @($mcp.Servers)
    $left = @(Clear-KitEvalSandboxRoot (Get-KitEvalSandboxRoot $name))
    $ctx = [PSCustomObject]@{ Repo = $repo; Name = $name; Defaults = $d; Version = $version; PluginDir = $pluginDir; Claude = $claude
        Prefix = (Get-KitEvalEnvPrefix $name); Root = $root; Results = (Join-Path $evalRoot 'results.jsonl'); RunId = $runId; Model = $Model
        Plugin = $mcp.Plugin; Servers = [string[]]$servers; Extension = $extension }

    # The plan: variants x reps per scenario; a scenario with a variant (or itself) needing MCP without a server is not run.
    $plan = foreach ($sc in $scenarios) {
        # A list, not an if-assignment: that would unroll @($null) to $null and count no variant.
        $vars = New-Object System.Collections.ArrayList
        if ($sc.variants) { $vars.AddRange(@($sc.variants)) } else { [void]$vars.Add($null) }
        $needs = @($vars | Where-Object { (Get-KitEvalSession $d $sc $_ $mcp.Plugin $servers).NeedsMcp }).Count -gt 0
        [PSCustomObject]@{ Scenario = $sc; Variants = $vars.ToArray(); NotRun = ($needs -and $servers.Count -eq 0) }
    }
    $sessions = (@($plan | Where-Object { -not $_.NotRun } | ForEach-Object { $_.Variants.Count * $Reps }) | Measure-Object -Sum).Sum
    $parts = @($plan | Where-Object { -not $_.NotRun } | ForEach-Object { "$($_.Scenario.id) $($_.Variants.Count)x$Reps" }) -join ', '
    $nr = @($plan | Where-Object NotRun | ForEach-Object { $_.Scenario.id })
    Write-Host "`n$name evals: plugin v$version, $($scenarios.Count) scenario(s), $([int]$sessions) session(s) planned ($parts; not run: $(if ($nr.Count) { $nr -join ', ' } else { 'none' })), MCP: $(if ($servers.Count) { $servers -join ', ' } else { 'none declared' }) -> $root" -ForegroundColor Cyan
    if ($left.Count) { Write-Host "  left over (a process may hold it): $($left -join ', ')" -ForegroundColor Yellow }
    foreach ($sc in $scenarios) { if ([regex]::IsMatch([string]$sc.prompt, '\{\{(?!run\}\}|sandbox\}\})')) { Write-Host "  $($sc.id): the prompt has a {{ that is not {{run}} or {{sandbox}}; it stays literal" -ForegroundColor Yellow } }

    $summary = foreach ($p in $plan) {
        $sc = $p.Scenario
        $row = [PSCustomObject]@{ Eval = $sc.id; Runs = 0; Passes = 0; Pass = $false; NotRun = $false; Harness = $null; Kind = 'plain'; Compare = $null; Outcome = $null }
        if ($p.NotRun) {
            Write-Host "  $($sc.id): not run: needs MCP, the plugin declares no server" -ForegroundColor Yellow
            $row.NotRun = $true; $row; continue
        }
        if (-not $sc.variants) {
            for ($n = 1; $n -le $Reps; $n++) {
                $r = Invoke-KitEvalRun $ctx $sc $null $n
                if ($r.Harness) { $row.Harness = $r.Harness; Write-Host "  $($sc.id) run ${n}: harness error: $($r.Harness)" -ForegroundColor Yellow; break }
                $row.Runs++
                if ($r.Pass) { $row.Passes++ }
                if (-not $r.Pass) { break }   # 3 consecutive passes are needed; later runs can't restore that
            }
            $row.Pass = (-not $row.Harness) -and $row.Passes -eq $Reps
            $row; continue
        }
        # Variants: every run of every variant, interleaved; only a harness error stops the scenario.
        $row.Kind = if ($sc.compare) { 'compare' } else { 'variants' }
        $byVar = @{}; foreach ($v in $p.Variants) { $byVar[[string]$v.id] = New-Object System.Collections.Generic.List[object] }
        :outer for ($n = 1; $n -le $Reps; $n++) {
            foreach ($v in $p.Variants) {
                $r = Invoke-KitEvalRun $ctx $sc $v $n
                if ($r.Harness) { $row.Harness = $r.Harness; Write-Host "  $($sc.id) $($v.id) run ${n}: harness error: $($r.Harness)" -ForegroundColor Yellow; break outer }
                $row.Runs++
                if ($r.Pass) { $row.Passes++ }
                $m = $r.Metrics
                $byVar[[string]$v.id].Add([PSCustomObject]@{ Run = $n; Solved = $r.Pass; tokens = $m.tokens; toolCalls = $m.toolCalls.total; costUsd = $m.costUsd; turns = $m.turns
                    SetupMs = $r.Record['setupMs']; Denied = $m.toolCalls.denied; SearchedDenied = $m.toolCalls.searchedDenied })
            }
        }
        if ($row.Harness) { $row; continue }
        if (-not $sc.compare) { $row.Pass = $row.Passes -eq $row.Runs; $row; continue }
        $vars = foreach ($v in $p.Variants) { $vid = [string]$v.id; [PSCustomObject]@{ Id = $vid; Runs = $byVar[$vid].ToArray() } }
        $cmp = Get-KitEvalCompare $sc.compare $vars
        $file = [ordered]@{ eval = $sc.id; runId = $runId; reps = $Reps; compare = $cmp.compare; variants = $cmp.variants; pass = $cmp.pass }
        [System.IO.File]::WriteAllText((Join-Path $root "$($sc.id).compare.json"), ($file | ConvertTo-Json -Depth 8))
        $row.Compare = $cmp
        $verdicts = @($cmp.variants | Where-Object { $_.verdict -ne 'BASELINE' } | ForEach-Object verdict)
        $row.Outcome = if ($verdicts -contains 'LOSE') { 'LOSE' } elseif ($verdicts -contains 'TOO-FEW-RUNS') { 'TOO-FEW-RUNS' } else { 'WIN' }
        $row.Pass = $row.Outcome -eq 'WIN'
        $row
    }

    $failed = @($summary | Where-Object { -not $_.NotRun -and -not $_.Harness -and -not $_.Pass -and $_.Outcome -ne 'TOO-FEW-RUNS' }).Count
    $notRun = @($summary | Where-Object { $_.NotRun -or $_.Harness -or $_.Outcome -eq 'TOO-FEW-RUNS' }).Count
    $all = $failed -eq 0 -and $notRun -eq 0
    Write-Host ''
    foreach ($x in $summary) {
        if ($x.NotRun) { Write-Host "  $($x.Eval): not run (needs MCP)" -ForegroundColor Yellow; continue }
        if ($x.Harness) { Write-Host "  $($x.Eval): harness error: $($x.Harness)" -ForegroundColor Yellow; continue }
        if ($x.Kind -eq 'plain') { Write-Host ("  {0}: {1}/{2} consecutive passes" -f $x.Eval, $x.Passes, $Reps) -ForegroundColor $(if ($x.Pass) { 'Green' } else { 'Red' }); continue }
        if ($x.Kind -eq 'variants') { Write-Host ("  {0}: {1}/{2} runs solved over its variants" -f $x.Eval, $x.Passes, $x.Runs) -ForegroundColor $(if ($x.Pass) { 'Green' } else { 'Red' }); continue }
        $base = @($x.Compare.variants | Where-Object verdict -eq 'BASELINE')[0]
        foreach ($e in @($x.Compare.variants | Where-Object verdict -ne 'BASELINE')) {
            $color = if ($e.verdict -like 'WIN*') { 'Green' } elseif ($e.verdict -eq 'TOO-FEW-RUNS') { 'Yellow' } else { 'Red' }
            Write-Host (Format-KitEvalVerdict $e $base $x.Eval @($x.Compare.compare.lower)) -ForegroundColor $color
        }
    }
    $verdict = if ($failed) { 'FAIL' } elseif ($notRun) { 'NOT RUN' } else { 'PASS' }
    Write-Host "  ${verdict}: results in $root" -ForegroundColor $(if ($all) { 'Green' } elseif ($failed) { 'Red' } else { 'Yellow' })
    Write-Host ''
    [PSCustomObject]@{ Code = $(if ($failed) { 1 } elseif ($notRun) { 2 } else { 0 }); Pass = $all; Path = $root; Scenarios = @($summary) }
}

# --- Report -------------------------------------------------------------------------------------------------
# Invoke-Kit.ps1 eval -Report: the last $Last runs of results.jsonl, read only. Per eval (and variant): runs, solved,
# the current streak, median tokens, tool calls and cost, the last 3 failures; then hook latency; then the project
# extension's Get-ProjectEvalReport lines. Returns {Code (0, or 2 without a declaration or a missing extension), Rows}.
function Invoke-KitEvalReport {
    param([Parameter(Mandatory = $true)][string]$Project, [int]$Last = 30)
    $repo = (Resolve-Path -LiteralPath $Project).Path
    $decl = Read-KitJsonFile (Join-Path $repo 'claude-integration.json')
    if (-not $decl) { Write-Host "No claude-integration.json in $repo." -ForegroundColor Red; return [PSCustomObject]@{ Code = 2; Rows = @() } }
    $name = [string]$decl.name
    $file = Join-Path (Get-KitEvalRoot $name) 'results.jsonl'
    if (-not (Test-Path -LiteralPath $file)) { Write-Host "No eval results in $file. Run: Invoke-Kit.ps1 eval -Project $Project" -ForegroundColor Yellow; return [PSCustomObject]@{ Code = 0; Rows = @() } }
    $rows = @([System.IO.File]::ReadAllLines($file) | Where-Object { $_ } | ForEach-Object { try { $_ | ConvertFrom-Json } catch { } } | Select-Object -Last $Last)
    $inv = [Globalization.CultureInfo]::InvariantCulture
    $med = { param($vals) $s = Get-KitEvalStats @($vals); if ($s) { ([double]$s.median).ToString('0.##', $inv) } else { 'n/a' } }
    Write-Host "`n$name eval results (last $($rows.Count) runs, $file)" -ForegroundColor Cyan
    Write-Host ('-' * 60) -ForegroundColor DarkCyan
    foreach ($g in ($rows | Group-Object { if ($_.PSObject.Properties['variant'] -and $_.variant) { "$($_.eval) $($_.variant)" } else { [string]$_.eval } } | Sort-Object Name)) {
        $p = @($g.Group | Where-Object pass).Count
        $streak = 0; foreach ($r in @($g.Group)) { if ($r.pass) { $streak++ } else { $streak = 0 } }
        $tok = & $med @($g.Group | ForEach-Object { if ($_.metrics.PSObject.Properties['tokens']) { $_.metrics.tokens } })
        $tc = & $med @($g.Group | ForEach-Object { if ($_.metrics.PSObject.Properties['toolCalls'] -and $_.metrics.toolCalls) { $_.metrics.toolCalls.total } })
        $cost = & $med @($g.Group | ForEach-Object { $_.metrics.costUsd })
        Write-Host ("  {0}: {1}/{2} solved, current streak {3}; median tokens {4}, tool calls {5}, cost {6}" -f $g.Name, $p, $g.Count, $streak, $tok, $tc, $cost) -ForegroundColor Gray
        foreach ($r in @($g.Group | Where-Object { -not $_.pass } | Select-Object -Last 3)) { Write-Host "      $($r.runId) run $($r.run): $(@($r.failed) -join '; ')" -ForegroundColor DarkYellow }
    }
    $ms = @{}
    foreach ($r in $rows) { if ($r.metrics.hookMs) { foreach ($h in $r.metrics.hookMs.PSObject.Properties) { if (-not $ms[$h.Name]) { $ms[$h.Name] = New-Object System.Collections.Generic.List[int] }; foreach ($v in @($h.Value)) { $ms[$h.Name].Add([int]$v) } } } }
    if ($ms.Count) {
        Write-Host ''
        Write-Host ('  {0,-16}{1,7}{2,9}{3,9}' -f 'Hook (eval runs)', 'runs', 'p50 ms', 'max ms') -ForegroundColor Cyan
        foreach ($k in ($ms.Keys | Sort-Object)) {
            $v = @($ms[$k] | Sort-Object)
            Write-Host ('  {0,-16}{1,7}{2,9}{3,9}' -f $k, $v.Count, $v[[int][Math]::Floor($v.Count / 2)], $v[-1]) -ForegroundColor Gray
        }
    }
    if ($decl.evalExtension) {
        $ext = Join-Path $repo $decl.evalExtension
        if (-not (Test-Path -LiteralPath $ext -PathType Leaf)) { Write-Host "evalExtension not found: $($decl.evalExtension)." -ForegroundColor Red; return [PSCustomObject]@{ Code = 2; Rows = $rows } }
        . $ext
        if (Get-Command Get-ProjectEvalReport -CommandType Function -ErrorAction SilentlyContinue) {
            Write-Host ''
            try { foreach ($l in @(Get-ProjectEvalReport -Rows $rows)) { Write-Host "  $l" -ForegroundColor Gray } }
            catch { Write-Host "  evalExtension: Get-ProjectEvalReport threw: $($_.Exception.Message)" -ForegroundColor Yellow }
        }
    }
    Write-Host ''
    [PSCustomObject]@{ Code = 0; Rows = $rows }
}
