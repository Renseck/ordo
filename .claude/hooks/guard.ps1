# PreToolUse hook for Bash and PowerShell (D144): commands that have a call in tools/dev.ps1 go through it, and what
# changes main, a release or a setting on GitHub is the human's (D183). It guards against mistakes and is no security
# boundary: it looks at the first word of each command, and of `gh` at its words, nothing more.
$ErrorActionPreference = 'Stop'
$text = ([Console]::In.ReadToEnd() | ConvertFrom-Json).tool_input.command

# Here-documents and here-strings are text. So are comments and quoted strings, but a quoted word stays a word.
$text = $text -replace "(?ms)<<-?\s*(['`"]?)(\w+)\1([^\n]*)\n.*?^\s*\2\s*$", '$3' -replace "(?ms)@(['`"])\r?\n.*?^\1@", 'text'
$text = [regex]::Replace($text, "'[^']*'|`"(?:[\\``].|[^`"\\``])*`"|(?<=^|\s)#[^\n]*", {
        param($m)
        $word = $m.Value.Trim("'", '"')
        ($m.Value[0] -ne '#' -and $word -match '^[\w:./\\$~{}-]+$') ? $word : 'text'
    })

# Whether the words after `gh` change what only the human changes. Pull requests stay open to the agent, but for the merge.
function Test-HumansOnly([string[]]$Words) {
    # The names of the command: the words without the flags before and between them.
    $names = [Collections.Generic.List[string]]::new()
    for ($i = 0; $i -lt $Words.Count -and $names.Count -lt 2; $i++) {
        if ($Words[$i] -cin '-R', '--repo', '--hostname') { $i++ }
        elseif ($Words[$i] -notlike '-*') { $names.Add($Words[$i]) }
    }
    switch -Regex ($names -join ' ') {
        '^(pr merge|repo (edit|delete|rename|archive|unarchive)|release (create|edit|delete|delete-asset|upload)|workflow (run|enable|disable))$' { return $true }
        # Of these only what reads passes, so that a verb which gh gets later is stopped.
        '^(ruleset|rs|secret|variable) (?!(list|ls|view|get|check)$)' { return $true }
        '^api\b' { break }
        default { return $false }
    }
    # A field makes a POST of a call that names no method. The short flags can stand together: -iXPATCH.
    for ($i = 0; $i -lt $Words.Count; $i++) {
        if ($Words[$i] -cmatch '^(--(field|raw-field|input)(=|$)|-i*[fF])') { return $true }
        if ($Words[$i] -cnotmatch '^(--method(=|$)|-i*X=?)(.*)$') { continue }
        $method = $Matches[3] ? $Matches[3] : $Words[$i + 1]
        if ($method -ne 'GET') { return $true }
    }
    $false
}

$before = '^(?:(?:then|do|else|if|while|until|time|exec|command|nohup|env|!|\.|timeout\s+\S+|[A-Za-z_]\w*=\S*)\s+|\$[\w:]+\s*=\s*)+'
$segments = $text -split '[;&|(){}\n`]'
# Once more for `gh`, whose flags count: with a line that goes on in the next one joined, and a value for {owner} and $(...).
$whole = $text -replace '[\\`]\r?\n', ' ' -replace '\$?\{[\w:]+\}', 'value'
while ($whole -match '\$\([^()]*\)') { $whole = $whole -replace '\$\([^()]*\)', 'value' }
$segments += $whole -split '[;&|(){}\n`]' | Where-Object { $_ -match '\bgh(\.exe)?\s' }
foreach ($segment in $segments) {
    $call = $segment.Trim() -replace $before
    $hint = switch -Regex ($call) {
        '^(\S*[\\/])?(cargo|rustc)(\.exe)?(\s|$)' { 'tools/dev.ps1 cargo ... (or gate, or repeat)'; break }
        '^(\S*[\\/])?target[\\/]\S*-[0-9a-f]{16}(\.exe)?(\s|$)' { 'tools/dev.ps1 cargo test ... (or repeat)'; break }
        '^(\S*[\\/])?wsl(\.exe)?\s+(-d|--distribution)\s+Debian(\s|$)' { break }
        '^(\S*[\\/])?wsl(\.exe)?\s+(--status|(-l|--list)(\s+(-v|--verbose|-q|--quiet|--all|--running))*)\s*(\d?>.*)?$' { break }
        '^(\S*[\\/])?wsl(\.exe)?(\s|$)' { 'tools/dev.ps1 debian ...; no other distro'; break }
        '^(\S*[\\/])?git(\.exe)?(\s+-[cC]\s+\S+|\s+--?\S+)*\s+push(\s|$)' { 'tools/dev.ps1 push-review review/<name>'; break }
        '^(\S*[\\/])?gh(\.exe)?\s' {
            if (Test-HumansOnly @($call -split '\s+' | Select-Object -Skip 1)) { 'a block for the human: it changes main, a release or a setting on GitHub' }
            break
        }
    }
    if ($hint) {
        $short = ($call -split '\s+' | Select-Object -First 3) -join ' '
        # The line is for the retro. Whether it can be written changes nothing: the call is blocked.
        try {
            $dir = Join-Path $PSScriptRoot '..\..\target\dev'
            $null = New-Item -ItemType Directory -Force $dir
            @{ at = Get-Date -Format o; call = $short } | ConvertTo-Json -Compress | Add-Content (Join-Path $dir 'blocked.jsonl')
        }
        catch { $null = $_ }
        [Console]::Error.WriteLine("guard: '$short' is not run directly; use $hint")
        exit 2
    }
}
exit 0
