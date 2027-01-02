# Everything that looks like a comment or a string and is none, and the other way round.
<# A block comment
   over lines, with a ' and a " and a # in it #>
param([string]$Name = 'it''s', [int]$Count = 3) # a quote twice is one quote

$plain = 'single # no comment $notAVariable'
$double = "double # no comment, $Name and $($Count + 1) and `"escaped`" and ""twice"""
$path = "$env:TEMP\a#b"; $n = $args.Count # after a statement
Write-Output a#b c`#d # only the last is a comment
$scoped = "$script:Name, ${Name}, $($plain.Length), $$, $?"

$here = @'
single here-string: $Name # no comment
 '@ no end here: a line must begin with it
'@
$there = @"
double here-string: $Name and $(Get-Date -Format 'yyyy') # no comment
"@

function Get-Thing([string]$Key) {
    <# inside a function #>
    if ($Key -eq 'a') { return 1 } elseif ($Key -match '^#') { return 2 } else { throw "no '$Key'" }
}

foreach ($item in 1..$Count) {
    switch ($item) {
        1 { 'one' }       # a string as a statement
        default { "more: $item" }
    }
}
$table = @{ end = 1; process = 'p'; 'if' = $true }   # keys, no keywords
$list = @(Get-ChildItem . | Where-Object { $_.Name -notlike '*#*' } | ForEach-Object Name)
try { git status --porcelain 2>&1 | Out-Null } catch { Write-Warning "failed: $_" } finally { $n++ }
do { $n-- } while ($n -gt 0)
$value = if ($n) { 'yes' } else { 'no' }   # a statement as a value
cmd /c "echo %PATH%" > $null; if ($LASTEXITCODE) { exit 1 } # the end
