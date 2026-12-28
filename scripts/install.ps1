<#
.SYNOPSIS
Installs ordo on Windows, and its Claude Code plugin: a release, or this clone (spec 15.6).

.DESCRIPTION
First the binary. With -Version the release's archive and SHA256SUMS are downloaded from GitHub into a
new temporary folder. Only when the checksum and the version of the unpacked binary are right does it
go into <Root>\bin; any failure before that leaves an installed ordo as it was. With -FromSource it is
`cargo install --locked` of this clone.

Then, when `claude` is on PATH, the plugin, from the marketplace `ordo`: Renseck/ordo at the tag of the
release, or for a clone a copy of .claude-plugin\marketplace.json and claude-plugin\ in
<Root>\bin\ordo-claude-marketplace. A copy, because Claude Code reads a folder live and a clone changes
with every checkout.

It changes no PATH, no settings and no permission rules (D164). `ordo doctor` prints the rules.

.PARAMETER Version
The release to install, such as 0.1.0. There is no "newest".

.PARAMETER FromSource
Build this clone.

.PARAMETER Root
The folder with bin. Default for a release: %LOCALAPPDATA%\Programs\ordo. Default for a clone:
CARGO_INSTALL_ROOT, else CARGO_HOME, else .cargo in the home directory; the `install.root` of a cargo
config is not looked at.

.PARAMETER NoClaude
Install only the binary.
#>
param([string]$Version, [switch]$FromSource, [string]$Root, [switch]$NoClaude)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Stop-Install([string]$Why) {
    [Console]::Error.WriteLine("ordo: $Why")
    exit 1
}

# The plugin, and you, call `ordo` by its name: the first one on PATH answers.
function Show-First([string]$Exe) {
    $first = Get-Command ordo -CommandType Application -ErrorAction Ignore | Select-Object -First 1
    if ($first -and [IO.Path]::GetFullPath($first.Source) -eq $Exe) { return }
    $bin = Split-Path $Exe
    # What is on the PATH of the machine comes before everything on that of the user.
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine') -split ';' | ForEach-Object { $_.TrimEnd('\') }
    $command = "[Environment]::SetEnvironmentVariable('Path', '$($bin.Replace("'", "''"));' + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')"
    if (-not $first) { Write-Warning "ordo: $bin is not on PATH. This puts it there, for new terminals:" }
    elseif ((Split-Path $first.Source) -in $machine) {
        Write-Warning "ordo: $($first.Source) comes before $Exe on PATH. This deletes that other one, from a terminal with the rights to:"
        $command = "Remove-Item -LiteralPath '$($first.Source.Replace("'", "''"))'"
    }
    else { Write-Warning "ordo: $($first.Source) comes before $Exe on PATH. This puts the new one first, for new terminals:" }
    "  $command"
}

function Save-File([string]$Url, [string]$To) {
    # No config file of curl's, and nothing but HTTPS, after a redirect too.
    $null = curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --output $To $Url
    if ($LASTEXITCODE) { throw "the download of $Url ended with $LASTEXITCODE" }
    if (-not (Test-Path -LiteralPath $To -PathType Leaf)) { throw "the download of $Url gave no file" }
}

# The binary of a release, downloaded and checked, below $Work.
function Get-Release([string]$Work) {
    $name = "ordo-v$Version-x86_64-pc-windows-msvc"; $archive = Join-Path $Work "$name.zip"; $sums = Join-Path $Work 'SHA256SUMS'
    $from = "https://github.com/Renseck/ordo/releases/download/v$Version"
    Save-File "$from/$name.zip" $archive
    Save-File "$from/SHA256SUMS" $sums
    $lines = @(Get-Content -LiteralPath $sums | Where-Object { ($_ -split '\s+', 2)[1] -in "$name.zip", "*$name.zip" })
    if ($lines.Count -ne 1) { throw "SHA256SUMS has $($lines.Count) lines for $name.zip, expected 1" }
    if (($lines[0] -split '\s+')[0] -ne (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash) { throw "$name.zip does not have the checksum of SHA256SUMS" }
    try { [IO.Compression.ZipFile]::ExtractToDirectory($archive, (Join-Path $Work 'new')) }
    catch { throw "$name.zip cannot be unpacked: $($_.Exception.GetBaseException().Message)" }
    $new = Join-Path $Work "new\$name\ordo.exe"
    if (-not (Test-Path -LiteralPath $new -PathType Leaf)) { throw "$name.zip has no $name\ordo.exe" }
    $said = & $new --version
    if ($LASTEXITCODE -or "$said" -cne "ordo $Version") { throw "the downloaded binary says '$said' (exit code $LASTEXITCODE), expected 'ordo $Version'" }
    $new
}

# A rename in the folder itself, so that there is always a whole ordo.exe.
function Set-Binary([string]$New, [string]$Exe) {
    $null = New-Item -ItemType Directory -Force (Split-Path $Exe)
    $beside = Join-Path (Split-Path $Exe) ".ordo-$PID.exe"
    try {
        Copy-Item -LiteralPath $New $beside
        [IO.File]::Move($beside, $Exe, $true)
    }
    catch {
        $why = $_.Exception.GetBaseException().Message
        if (Test-Path -LiteralPath $Exe) { throw "$Exe cannot be replaced: $why Close every ordo that is running, such as a console or a wait, and try again" }
        throw
    }
    finally { Remove-Item -LiteralPath $beside -ErrorAction Ignore }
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
    # Claude Code refuses another source for a name that it has. The remove takes the plugin along.
    $null = claude plugin marketplace remove ordo 2>&1
    claude plugin marketplace add $From
    if ($LASTEXITCODE) { throw "claude plugin marketplace add ended with $LASTEXITCODE" }
    claude plugin install ordo@ordo
    if ($LASTEXITCODE) { throw "claude plugin install ended with $LASTEXITCODE" }
}

if ([bool]$Version -eq [bool]$FromSource) {
    Stop-Install 'give one of the two: -Version <v> for a release, such as -Version 0.1.0, or -FromSource to build this clone'
}
$clone = Split-Path $PSScriptRoot
if ($Version) {
    if ($Version -notmatch '\A\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?\z') { Stop-Install "'$Version' is no version; give it without a v, such as 0.1.0 or 0.1.0-rc.1" }
    if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
        Stop-Install 'this script has a release for Windows on x86_64 only; on another system build a clone'
    }
    if (-not (Get-Command curl -CommandType Application, ExternalScript -ErrorAction Ignore)) { Stop-Install 'curl is not on PATH' }
    if (-not $Root) { $Root = Join-Path $env:LOCALAPPDATA 'Programs\ordo' }
}
else {
    $crate = Join-Path $clone 'crates\ordo-cli'
    if (-not (Test-Path -LiteralPath (Join-Path $crate 'Cargo.toml'))) { Stop-Install "$clone is no clone of ordo" }
    if (-not (Get-Command cargo -ErrorAction Ignore)) { Stop-Install 'cargo is not on PATH (https://rustup.rs)' }
    if (-not $Root) { $Root = $env:CARGO_INSTALL_ROOT ? $env:CARGO_INSTALL_ROOT : $env:CARGO_HOME ? $env:CARGO_HOME : (Join-Path $env:USERPROFILE '.cargo') }
}
$Root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Root)
$bin = Join-Path $Root 'bin'
$exe = Join-Path $bin 'ordo.exe'

if ($Version) {
    $work = Join-Path ([IO.Path]::GetTempPath()) "ordo-install-$([guid]::NewGuid().ToString('n'))"
    try {
        $null = New-Item -ItemType Directory $work
        Set-Binary (Get-Release $work) $exe
    }
    catch { $failed = $_ }
    finally { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction Ignore }
    if ($failed) { Stop-Install "$($failed.Exception.Message); nothing was installed or changed" }
    "ordo: installed $exe, version $Version"
    "ordo:   to take it out: Remove-Item '$exe'"
}
else {
    cargo install --locked --force --path $crate --root $Root
    if ($LASTEXITCODE) { Stop-Install "cargo install ended with $LASTEXITCODE; nothing else was done" }
    "ordo: installed $exe"
    "ordo:   to take it out: cargo uninstall --root `"$Root`" ordo-cli"
}
Show-First $exe

# The plugin after the binary: an ordo without `claude hook` answers a hook with exit code 2.
if ($NoClaude) { 'ordo: no plugin, as asked' }
elseif (-not (Get-Command claude -ErrorAction Ignore)) { 'ordo: claude is not on PATH, so there is no plugin' }
else {
    $normal = Join-Path $env:USERPROFILE '.claude'
    $folder = $env:CLAUDE_CONFIG_DIR ? "$env:CLAUDE_CONFIG_DIR (CLAUDE_CONFIG_DIR)" : "$normal (the normal one)"
    $market = $Version ? "Renseck/ordo#v$Version" : (Join-Path $bin 'ordo-claude-marketplace')
    "ordo: the plugin goes into the Claude Code folder $folder"
    try {
        if (-not $Version) { Copy-Marketplace $clone $market }
        Register-Plugin $market
        "ordo: registered the plugin ordo@ordo from $market"
        "ordo:   to take it out: claude plugin uninstall ordo@ordo; claude plugin marketplace remove ordo$($Version ? '' : '; then delete that folder')"
    }
    catch {
        Write-Warning "ordo: the plugin is not registered: $($_.Exception.Message). ordo itself is installed. To register it by hand:"
        "  claude plugin marketplace remove ordo; claude plugin marketplace add '$market'; claude plugin install ordo@ordo"
    }
}
'ordo: run `ordo doctor`: it prints the permission rules for your Claude Code settings; nothing here writes them'
exit 0
