<#
.SYNOPSIS
The sandbox of one eval of ordo (spec 15.7), called by the kit's runner: a small repository with
.ordo/, an executor `sh`, and a routed executor `host` whose program is a stub.

.DESCRIPTION
Beside the sandbox it puts <Path>-setup, with Initialize-Run.ps1 and the canned records: a
scenario's setup gets no path of ordo's repository. That script removes the folder when it is done,
so a session never sees it.
#>
param([Parameter(Mandatory)][string]$Path, [switch]$Force, [switch]$Quiet)

$ErrorActionPreference = 'Stop'
$setup = "$Path-setup"
foreach ($old in $Path, $setup) {
    if (-not (Test-Path -LiteralPath $old)) { continue }
    if (-not $Force) { throw "$old is there already" }
    Remove-Item -LiteralPath $old -Recurse -Force
}
$null = New-Item -ItemType Directory -Force $setup
Copy-Item (Join-Path $PSScriptRoot 'sandbox') $Path -Recurse
Copy-Item (Join-Path $PSScriptRoot 'Initialize-Run.ps1'), (Join-Path $PSScriptRoot 'records') $setup -Recurse

# The programs of the two executors, for this system. The stub answers and does nothing.
$sh = if ($IsWindows) {
    $git = (Get-Command git -CommandType Application | Select-Object -First 1).Source
    Join-Path (Split-Path (Split-Path $git)) 'usr/bin/sh.exe'
}
else { '/bin/sh' }
$stub = Join-Path $Path ($IsWindows ? 'tools/hostrun.cmd' : 'tools/hostrun')
$config = Join-Path $Path '.ordo/project.toml'
$text = [IO.File]::ReadAllText($config)
$text = $text.Replace('@SH@', $sh.Replace('\', '/')).Replace('@STUB@', $stub.Replace('\', '/'))
$text = $text.Replace('@OS@', ($IsWindows ? 'windows' : 'linux'))
[IO.File]::WriteAllText($config, $text)
if (-not $IsWindows) { chmod +x $stub }
if (-not $Quiet) { "eval sandbox: $Path" }
