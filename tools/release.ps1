<#
.SYNOPSIS
The steps of a release (D172, D173). The workflows call it; a review push can too, for only `check` knows of a tag.

.DESCRIPTION
  check  -Tag <tag> -Commit <sha> -Repository <owner/name>
         refuses a tag that is not the workspace's version, a commit that is not on main, and one without a green run of
         ci.yml, on main or on the pull request whose tree it has (D201). It asks GitHub with gh
  pack   -Target <triple> -Binary <file> -Out <folder>
         the archive of a binary that was built already, and its hash: the binary, LICENSE and licenses/. A linked crate
         without a license text is an error
  smoke  -Target <triple> -From <folder>
         unpacks that archive into a new folder and starts the binary, on the system that it is for. A binary that needs
         a runtime library is refused
  static -Binary <file>
         refuses a Linux binary that needs a loader or a library
  gather -From <folder> -Out <folder>
         checks the hash of each archive again; the archives, the schemas, and SHA256SUMS over them

Exit codes: 0, or 1 with one line that says why.
#>
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('check', 'pack', 'smoke', 'static', 'gather')][string]$Step,
    [string]$Tag, [string]$Commit, [string]$Repository,
    [string]$Target, [string]$Binary, [string]$From, [string]$Out,
    # The clone; the tests give one of their own.
    [string]$Root = (Split-Path $PSScriptRoot)
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$targets = [ordered]@{ 'x86_64-pc-windows-msvc' = 'zip'; 'x86_64-unknown-linux-musl' = 'tar.gz' }

function Get-Version {
    $found = [regex]::Matches((Get-Content -Raw (Join-Path $Root 'Cargo.toml')), '(?m)^version = "([^"]+)"')
    if ($found.Count -ne 1) { throw "Cargo.toml has $($found.Count) lines with a version" }
    $found[0].Groups[1].Value
}

# What a native command printed; its failure is ours.
function Invoke-Tool([string]$Tool, [string[]]$Words) {
    $said = & $Tool @Words
    if ($LASTEXITCODE) { throw "$Tool $($Words -join ' ') ended with $LASTEXITCODE" }
    $said
}

function Get-Name { "ordo-v$(Get-Version)-$Target" }
function Get-Hash([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() }

function New-Folder {
    (New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "ordo-release-$([guid]::NewGuid().ToString('n'))")).FullName
}

function Assert-Target {
    if (-not $targets.Contains($Target)) { throw "there is no archive for '$Target'" }
    if ($IsWindows -ne ($targets[$Target] -eq 'zip')) { throw "$Target needs its own system" }
}

# Why the green CI of a pull request does not stand for its merge commit, or nothing when it does (D201). A run of a pull
# request tests GitHub's merge of its head and main. That merge has the tree of the head only when main's commit is in it.
function Get-Difference([string]$Merge) {
    $api = "repos/$Repository"
    $tree, $parents = @(Invoke-Tool gh @('api', "$api/commits/$Merge", '--jq', '.commit.tree.sha, .parents[].sha'))
    $parents = @($parents | Where-Object { $_ })
    if ($parents.Count -ne 2) { return "it has $($parents.Count) parents" }
    $first, $second = $parents
    if (@(@($tree, $first, $second) -cnotmatch '^[0-9a-f]{40}$').Count) { return "GitHub does not say what it is made of" }
    $head = Invoke-Tool gh @('api', "$api/commits/$second", '--jq', '.commit.tree.sha')
    if ("$head" -cne $tree) { return "its tree is not that of $second" }
    $stands = Invoke-Tool gh @('api', "$api/compare/$first...$second", '--jq', '.status')
    if ("$stands" -cne 'ahead') { return "$first is not in $second (GitHub says '$stands')" }
    $runs = "$api/actions/workflows/ci.yml/runs?head_sha=$second&event=pull_request&status=success"
    $green = Invoke-Tool gh @('api', $runs, '--jq', '.total_count')
    if ("$green" -notmatch '^[1-9]\d*$') { return "no pull request has a green run for $second" }
}

function Test-Release {
    $version = Get-Version
    if ($Tag -cne "v$version") { throw "the tag is $Tag and the workspace has version $version" }
    if ($Commit -cnotmatch '^[0-9a-f]{40}$') { throw "'$Commit' is no commit" }
    # How the commit stands to main: `identical` or `behind` is on it.
    $stands = Invoke-Tool gh @('api', "repos/$Repository/compare/main...$Commit", '--jq', '.status')
    if ($stands -cnotin 'identical', 'behind') { throw "$Commit is not on main (GitHub says '$stands')" }
    $runs = "repos/$Repository/actions/workflows/ci.yml/runs?head_sha=$Commit&branch=main&event=push&status=success"
    $green = Invoke-Tool gh @('api', $runs, '--jq', '.total_count')
    if ("$green" -match '^[1-9]\d*$') { return "release: $Tag is version $version, on main, and ci.yml was green there" }
    $none = "ci.yml has no green run for $Commit on main"
    if ("$green" -cne '0') { throw "$none (GitHub says '$green')" }
    $why = Get-Difference $Commit
    if ($why) { throw "$none, and none of a pull request stands for it: $why" }
    "release: $Tag is version $version, on main, and ci.yml was green for the same tree in its pull request"
}

# Every crate that a normal dependency leads to, those of macros too, but the workspace's own.
function Get-Crates {
    $metadata = Invoke-Tool cargo @('metadata', '--locked', '--format-version', '1', '--filter-platform', $Target) | ConvertFrom-Json
    $own = [Collections.Generic.HashSet[string]]@($metadata.workspace_members)
    $all = @{}
    foreach ($p in $metadata.packages) { $all["$($p.name) $($p.version)"] = $p }
    $lines = Invoke-Tool cargo @('tree', '--locked', '-p', 'ordo-cli', '-e', 'normal', '--target', $Target, '--prefix', 'none', '--format', '{p}')
    foreach ($line in $lines | Where-Object { $_ }) {
        if ($line -notmatch '^(\S+) v(\S+)') { throw "cargo tree says '$line'" }
        $package = $all["$($Matches[1]) $($Matches[2])"]
        if (-not $package) { throw "cargo metadata does not have $($Matches[1]) $($Matches[2])" }
        if (-not $own.Contains($package.id)) { $package }
    }
}

function Write-Licenses([string]$To) {
    $null = New-Item -ItemType Directory $To, (Join-Path $To 'rust')
    $text = [Text.StringBuilder]::new("The crates that ordo is built from for $Target, each with the license texts of its package.`n")
    $none = foreach ($crate in Get-Crates | Sort-Object name, version -Unique) {
        $files = @(Get-ChildItem -LiteralPath (Split-Path $crate.manifest_path) -File |
                Where-Object Name -match '^(licen[cs]e|copying|copyright|notice|unlicense)' | Sort-Object Name)
        if (-not ($files.Name -match '^(licen[cs]e|copying|unlicense)')) { "$($crate.name) $($crate.version)"; continue }
        $null = $text.Append("`n$('=' * 100)`n$($crate.name) $($crate.version) ($($crate.license))`n")
        foreach ($file in $files) {
            $null = $text.Append("$('-' * 100)`n$($file.Name)`n`n$((Get-Content -Raw -LiteralPath $file.FullName).Trim())`n")
        }
    }
    if ($none) { throw "no license text in the package of: $($none -join ', ')" }
    [IO.File]::WriteAllText((Join-Path $To 'crates.txt'), $text.ToString().Replace("`r`n", "`n"))

    $sysroot = "$(Invoke-Tool rustc @('--print', 'sysroot'))".Trim()
    $docs = Join-Path $sysroot 'share/doc/rust'
    $notices = Join-Path $docs 'COPYRIGHT-library.html'
    if (-not (Test-Path -LiteralPath $notices)) { throw "the toolchain has no $notices" }
    Copy-Item -LiteralPath $notices (Join-Path $To 'rust')
    $said = Get-Content -Raw -LiteralPath $notices
    # The notices name some licenses by their id only; these are the texts of those.
    $texts = @(Get-ChildItem (Join-Path $docs 'licenses') -File | Where-Object { $said.Contains($_.BaseName) })
    if ($texts.BaseName -notcontains 'MIT') { throw "the toolchain has no license texts in $docs" }
    $texts | Copy-Item -Destination (Join-Path $To 'rust')
    if ($Target -notlike '*-musl') { return }

    $libc = Join-Path $sysroot "lib/rustlib/$Target/lib/self-contained/libc.a"
    $bytes = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($libc))
    $musl = [regex]::Matches($bytes, '(?<=\0)1\.\d+\.\d+(?=\0)').Value | Sort-Object -Unique
    $ours = Join-Path $Root "licenses/musl-$musl.txt"
    if (@($musl).Count -ne 1 -or -not (Test-Path -LiteralPath $ours)) { throw "no license text for the toolchain's musl '$musl'" }
    Copy-Item -LiteralPath $ours $To
}

function New-Archive {
    Assert-Target
    $name = Get-Name; $work = New-Folder
    try {
        $top = Join-Path $work $name
        $null = New-Item -ItemType Directory $top
        $program = Join-Path $top ($IsWindows ? 'ordo.exe' : 'ordo')
        Copy-Item -LiteralPath $Binary $program
        Copy-Item -LiteralPath (Join-Path $Root 'LICENSE') $top
        Write-Licenses (Join-Path $top 'licenses')
        $null = New-Item -ItemType Directory -Force $Out
        $archive = Join-Path (Resolve-Path $Out).ProviderPath "$name.$($targets[$Target])"
        if (Test-Path -LiteralPath $archive) { throw "$archive is there already" }
        if ($IsWindows) { [IO.Compression.ZipFile]::CreateFromDirectory($top, $archive, 'Optimal', $true) }
        else {
            Invoke-Tool chmod @('-R', 'u=rwX,go=rX', $top)
            Get-ChildItem $top -File -Recurse | ForEach-Object { Invoke-Tool chmod @('644', $_.FullName) }
            Invoke-Tool chmod @('755', $program)
            Invoke-Tool tar @('-C', $work, '--sort=name', '--owner=0', '--group=0', '--numeric-owner', '-czf', $archive, $name)
        }
        $hash = Get-Hash $archive
        [IO.File]::WriteAllText("$archive.sha256", "$hash  $(Split-Path $archive -Leaf)`n")
        "release: packed $(Split-Path $archive -Leaf), $((Get-Item $archive).Length) bytes, sha256 $hash"
    }
    finally { Remove-Item -LiteralPath $work -Recurse -Force }
}

# The hash that was written where the archive was built.
function Assert-Hash([string]$Archive) {
    $line = [IO.File]::ReadAllText("$Archive.sha256")
    if ($line -cne "$(Get-Hash $Archive)  $(Split-Path $Archive -Leaf)`n") { throw "$(Split-Path $Archive -Leaf) is not the file that was hashed" }
}

function Assert-Static([string]$File) {
    $said = Invoke-Tool readelf @('-lWd', $File)
    if (-not ($said -match 'Program Headers')) { throw "readelf shows no program headers of $File" }
    $needs = @($said -match '\bINTERP\b|\(NEEDED\)')
    if ($needs) { throw "$File is not linked statically: $("$($needs[0])".Trim())" }
    "release: $File needs no loader and no library"
}

# The runtime is linked in (D179); a runner has these libraries, so a start there would not show it.
function Assert-NoRuntime([string]$File) {
    $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($File))
    $names = [regex]::Matches($text, '(?i)(VCRUNTIME|MSVCP)[\w-]*(\.dll)?').Value | Sort-Object -Unique
    if ($names) { throw "$(Split-Path $File -Leaf) needs the Visual C++ runtime: $($names -join ', ')" }
    "release: $(Split-Path $File -Leaf) names no Visual C++ runtime"
}

function Test-Archive {
    Assert-Target
    $name = Get-Name
    $archive = Join-Path (Resolve-Path $From).ProviderPath "$name.$($targets[$Target])"
    Assert-Hash $archive
    $work = New-Folder
    try {
        if ($IsWindows) { [IO.Compression.ZipFile]::ExtractToDirectory($archive, $work) }
        else { Invoke-Tool tar @('-xzf', $archive, '-C', $work) }
        $there = @(Get-ChildItem $work -Force).Name
        if ("$there" -cne $name) { throw "the archive has '$there' at the top, not $name alone" }
        $top = Join-Path $work $name; $program = Join-Path $top ($IsWindows ? 'ordo.exe' : 'ordo')
        $files = @(Get-ChildItem $top -File -Recurse -Force)
        $files | ForEach-Object { "release:   $($_.UnixMode) $($_.Length) $([IO.Path]::GetRelativePath($work, $_.FullName))" }
        if ($IsWindows) { Assert-NoRuntime $program }
        else {
            $runs = @($files | Where-Object { $_.UnixFileMode -band [IO.UnixFileMode]'UserExecute, GroupExecute, OtherExecute' })
            if ("$($runs.FullName)" -cne $program) { throw "executable are: $($runs.Name -join ', ')" }
            Assert-Static $program
        }
        $said = Invoke-Tool $program @('--version')
        if ("$said" -cne "ordo $(Get-Version)") { throw "the binary says '$said'" }

        $project = Join-Path $work 'project.toml'; $wrong = Join-Path $work 'wrong.toml'
        Set-Content $project (@(
                'schema = 1', 'id = "example"', 'name = "Example"', '[executors]', '[policy.definitions]', 'dirty = "refuse"'
                '[policy.adhoc]', 'dirty = "flag"', '[policy.approval]', 'max_lines = 9', '[policy.release]', 'default = "required"'
                '[resources]', 'allowed = ["host:*"]', '[[resources.blackout]]', 'resource = "host:*"', 'weekdays = ["Sun"]'
                'from = "01:00"', 'to = "03:00"', 'tz = "Europe/Amsterdam"', 'margin_minutes = 0'
            ) -join "`n")
        (Get-Content -Raw $project).Replace('Europe/Amsterdam', 'Europe/Nowhere') | Set-Content $wrong
        $env:ORDO_STATE_DIR = Join-Path $work 'state'
        Test-Validate 'with the zone data of this system' $program @() $project $wrong
        if ($IsWindows) { return }
        # In a mount namespace of its own nothing is left of the system's zone data.
        $hide = 'mount -t tmpfs none /usr/share/zoneinfo; [ ! -e /etc/localtime ] || mount --bind /dev/null /etc/localtime; ' +
        '[ -z "$(ls -A /usr/share/zoneinfo)" ] || exit 99; uid=$1 gid=$2 home=$3; shift 3; ' +
        'exec setpriv --reuid "$uid" --regid "$gid" --clear-groups -- env HOME="$home" ORDO_STATE_DIR="$home/state" "$@"'
        $as = @('unshare', '-m', 'sh', '-ec', $hide, 'sh', "$(id -u)", "$(id -g)", $work)
        Test-Validate 'with the zone data of this system hidden' 'sudo' ($as + $program) $project $wrong
    }
    finally {
        $env:ORDO_STATE_DIR = $null
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}

# A zone that exists is valid, and one that does not is refused with exit 10: so the zones were looked up.
function Test-Validate([string]$How, [string]$Tool, [string[]]$Before, [string]$Good, [string]$Bad) {
    foreach ($case in @($Good, 0), @($Bad, 10)) {
        $said = & $Tool @Before 'validate' $case[0] '--kind' 'project' 2>&1
        if ($LASTEXITCODE -ne $case[1]) { throw "validate $How ended with $LASTEXITCODE, expected $($case[1]): $said" }
    }
    "release: validate is right $How"
}

function Join-Archives {
    $version = Get-Version
    $names = foreach ($t in $targets.Keys) { "ordo-v$version-$t.$($targets[$t])" }
    $expected = @($names) + @($names | ForEach-Object { "$_.sha256" }) | Sort-Object
    $there = @(Get-ChildItem -LiteralPath $From -Force).Name | Sort-Object
    if ("$there" -cne "$expected") { throw "$From has '$there', expected '$expected'" }
    if (Test-Path -LiteralPath $Out) { throw "$Out is there already" }
    foreach ($name in $names) { Assert-Hash (Join-Path (Resolve-Path $From).ProviderPath $name) }
    $null = New-Item -ItemType Directory $Out
    foreach ($name in $names) { Copy-Item -LiteralPath (Join-Path $From $name) $Out }
    Copy-Item (Join-Path $Root 'schema/v1/*.json') $Out
    $sums = Get-ChildItem -LiteralPath $Out -File | Sort-Object Name | ForEach-Object { "$(Get-Hash $_.FullName)  $($_.Name)`n" }
    [IO.File]::WriteAllText((Join-Path (Resolve-Path $Out).ProviderPath 'SHA256SUMS'), -join $sums)
    $sums | ForEach-Object { "release: $($_.Trim())" }
}

try {
    foreach ($name in 'Root', 'Binary', 'From', 'Out') {
        $value = Get-Variable $name -ValueOnly
        if ($value) { Set-Variable $name ($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($value)) }
    }
    # cargo reads the clone's lock file and toolchain.
    Set-Location -LiteralPath $Root
    switch ($Step) {
        'check' { Test-Release }
        'pack' { New-Archive }
        'smoke' { Test-Archive }
        'static' { Assert-Static $Binary }
        'gather' { Join-Archives }
    }
    exit 0
}
catch {
    [Console]::Error.WriteLine("release: $($_.Exception.Message)")
    exit 1
}
