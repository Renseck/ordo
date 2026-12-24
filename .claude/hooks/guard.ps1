# PreToolUse hook for Bash and PowerShell (D144): commands that have a call in tools/dev.ps1 go through it. It guards
# against mistakes and is no security boundary: it looks at the first word of each command, nothing more.
$ErrorActionPreference = 'Stop'
$text = ([Console]::In.ReadToEnd() | ConvertFrom-Json).tool_input.command

# Here-documents and here-strings are text. So are comments and quoted strings, but a quoted word stays a word.
$text = $text -replace "(?ms)<<-?\s*(['`"]?)(\w+)\1([^\n]*)\n.*?^\s*\2\s*$", '$3' -replace "(?ms)@(['`"])\r?\n.*?^\1@", 'text'
$text = [regex]::Replace($text, "'[^']*'|`"(?:[\\``].|[^`"\\``])*`"|(?<=^|\s)#[^\n]*", {
        param($m)
        $word = $m.Value.Trim("'", '"')
        ($m.Value[0] -ne '#' -and $word -match '^[\w:./\\$~{}-]+$') ? $word : 'text'
    })
$before = '^(?:(?:then|do|else|if|while|until|time|exec|command|nohup|env|!|\.|timeout\s+\S+|[A-Za-z_]\w*=\S*)\s+|\$[\w:]+\s*=\s*)+'
foreach ($segment in $text -split '[;&|(){}\n`]') {
    $call = $segment.Trim() -replace $before
    $hint = switch -Regex ($call) {
        '^(\S*[\\/])?(cargo|rustc)(\.exe)?(\s|$)' { 'tools/dev.ps1 cargo ... (or gate, or repeat)'; break }
        '^(\S*[\\/])?target[\\/]\S*-[0-9a-f]{16}(\.exe)?(\s|$)' { 'tools/dev.ps1 cargo test ... (or repeat)'; break }
        '^(\S*[\\/])?wsl(\.exe)?\s+(-d|--distribution)\s+Debian(\s|$)' { break }
        '^(\S*[\\/])?wsl(\.exe)?\s+(--status|(-l|--list)(\s+(-v|--verbose|-q|--quiet|--all|--running))*)\s*(\d?>.*)?$' { break }
        '^(\S*[\\/])?wsl(\.exe)?(\s|$)' { 'tools/dev.ps1 debian ...; no other distro'; break }
        '^(\S*[\\/])?git(\.exe)?(\s+-[cC]\s+\S+|\s+--?\S+)*\s+push(\s|$)' { 'tools/dev.ps1 push-review review/<name>'; break }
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
