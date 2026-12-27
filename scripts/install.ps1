<#
.SYNOPSIS
Installs ordo from this clone on Windows, and its Claude Code plugin (spec 15.6).

.DESCRIPTION
First the binary: `cargo install --locked` into <Root>\bin. Then, when `claude` is on PATH, the
plugin: a copy of .claude-plugin\marketplace.json and claude-plugin\ goes to
<Root>\bin\ordo-claude-marketplace, and that folder is registered as the marketplace `ordo`. A copy,
because Claude Code reads a folder live and a clone changes with every checkout.

It writes no settings and no permission rules (D164). `ordo doctor` prints the rules.

.PARAMETER FromSource
Build this clone. It is the only way until there is a release.

.PARAMETER Root
The folder with bin. Default: CARGO_INSTALL_ROOT, else CARGO_HOME, else .cargo in the home
directory. The `install.root` of a cargo config is not looked at.

.PARAMETER NoClaude
Install only the binary.
#>
param([switch]$FromSource, [string]$Root, [switch]$NoClaude)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Stop-Install([string]$Why) {
    [Console]::Error.WriteLine("ordo: $Why")
    exit 1
}

# The plugin calls `ordo` by its name: the first one on PATH answers.
function Show-First([string]$Exe) {
    $first = Get-Command ordo -CommandType Application -ErrorAction Ignore | Select-Object -First 1
    if (-not $first) { Write-Warning "ordo: $(Split-Path $Exe) is not on PATH, and the plugin starts ordo from there"; return }
    if ([IO.Path]::GetFullPath($first.Source) -ne $Exe) { Write-Warning "ordo: $($first.Source) comes before $Exe on PATH; the plugin starts that one" }
}

function Copy-Marketplace([string]$Clone, [string]$To) {
    if (Test-Path -LiteralPath $To) {
        $ours = Test-Path -LiteralPath (Join-Path $To '.claude-plugin\marketplace.json') -PathType Leaf
        if (-not $ours) { throw "$To is there and is no marketplace of ordo's; it was left alone" }
        Remove-Item -LiteralPath $To -Recurse -Force
    }
    $null = New-Item -ItemType Directory -Force (Join-Path $To '.claude-plugin')
    Copy-Item -LiteralPath (Join-Path $Clone '.claude-plugin\marketplace.json') (Join-Path $To '.claude-plugin')
    Copy-Item -LiteralPath (Join-Path $Clone 'claude-plugin') $To -Recurse
}

function Register-Plugin([string]$From) {
    # The name may be there with another folder; without it this does nothing.
    $null = claude plugin marketplace remove ordo 2>&1
    claude plugin marketplace add $From
    if ($LASTEXITCODE) { throw "claude plugin marketplace add ended with $LASTEXITCODE" }
    claude plugin install ordo@ordo
    if ($LASTEXITCODE) { throw "claude plugin install ended with $LASTEXITCODE" }
}

if (-not $FromSource) { Stop-Install 'there is no release yet: run it with -FromSource' }
$clone = Split-Path $PSScriptRoot
$crate = Join-Path $clone 'crates\ordo-cli'
if (-not (Test-Path -LiteralPath (Join-Path $crate 'Cargo.toml'))) { Stop-Install "$clone is no clone of ordo" }
if (-not (Get-Command cargo -ErrorAction Ignore)) { Stop-Install 'cargo is not on PATH (https://rustup.rs)' }
if (-not $Root) { $Root = $env:CARGO_INSTALL_ROOT ? $env:CARGO_INSTALL_ROOT : $env:CARGO_HOME ? $env:CARGO_HOME : (Join-Path $env:USERPROFILE '.cargo') }
$Root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Root)

cargo install --locked --force --path $crate --root $Root
if ($LASTEXITCODE) { Stop-Install "cargo install ended with $LASTEXITCODE; nothing else was done" }
$bin = Join-Path $Root 'bin'
$exe = Join-Path $bin 'ordo.exe'
"ordo: installed $exe"
"ordo:   to take it out: cargo uninstall --root `"$Root`" ordo-cli"

# The plugin after the binary: an ordo without `claude hook` answers a hook with exit code 2.
if ($NoClaude) { 'ordo: no plugin, as asked' }
elseif (-not (Get-Command claude -ErrorAction Ignore)) { 'ordo: claude is not on PATH, so there is no plugin' }
else {
    $normal = Join-Path $env:USERPROFILE '.claude'
    $folder = $env:CLAUDE_CONFIG_DIR ? "$env:CLAUDE_CONFIG_DIR (CLAUDE_CONFIG_DIR)" : "$normal (the normal one)"
    $market = Join-Path $bin 'ordo-claude-marketplace'
    "ordo: the plugin goes into the Claude Code folder $folder"
    Show-First $exe
    try {
        Copy-Marketplace $clone $market
        Register-Plugin $market
        "ordo: registered the plugin ordo@ordo from $market"
        "ordo:   to take it out: claude plugin uninstall ordo@ordo; claude plugin marketplace remove ordo; then delete that folder"
    }
    catch { Write-Warning "ordo: the plugin is not registered: $($_.Exception.Message)" }
}
'ordo: run `ordo doctor`: it prints the permission rules for your Claude Code settings; nothing here writes them'
exit 0
