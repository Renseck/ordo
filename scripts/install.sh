#!/bin/sh
# Installs ordo on Linux, and its Claude Code plugin: a release, or this clone (spec 15.6).
#
#   scripts/install.sh --version <v>  [--root <root>] [--no-claude]
#   scripts/install.sh --from-source  [--root <root>] [--no-claude]
#
# First the binary. With --version the release's archive and SHA256SUMS are downloaded from GitHub into
# a new temporary folder. Only when the checksum and the version of the unpacked binary are right does it
# go into <root>/bin (without --root ~/.local/bin); any failure before that leaves an installed ordo as it
# was. With --from-source it is `cargo install --locked` of this clone into <root>/bin; without --root into
# CARGO_INSTALL_ROOT, else CARGO_HOME, else ~/.cargo (the `install.root` of a cargo config is not looked at).
#
# Then, when claude is on PATH, the plugin, from the marketplace `ordo`: Renseck/ordo at the tag of the
# release, or for a clone a copy of .claude-plugin/marketplace.json and claude-plugin/ in
# <root>/bin/ordo-claude-marketplace. A copy, because Claude Code reads a folder live and a clone changes
# with every checkout.
#
# It changes no PATH, no settings and no permission rules (D164). `ordo doctor` prints the rules.
set -eu

fail() {
    echo "ordo: $*" >&2
    exit 1
}
warn() { echo "WARNING: ordo: $*" >&2; }

from_source=no
version=
plugin=yes
root=
while [ $# -gt 0 ]; do
    case "$1" in
        --from-source) from_source=yes ;;
        --version)
            [ -n "${2:-}" ] || fail '--version needs a version, such as 0.1.0'
            version=$2
            shift
            ;;
        --no-claude) plugin=no ;;
        --root)
            [ $# -ge 2 ] || fail '--root needs a folder'
            root=$2
            shift
            ;;
        *) fail "unknown argument $1; it takes --version <v>, --from-source, --root <root> and --no-claude" ;;
    esac
    shift
done

# The plugin, and you, call `ordo` by its name: the first one on PATH answers.
show_first() {
    first=$(command -v ordo 2>/dev/null || true)
    [ "$first" != "$bin/ordo" ] || return 0
    if [ -z "$first" ]; then
        warn "$bin is not on PATH. This puts it there, for new terminals:"
    else
        warn "$first comes before $bin/ordo on PATH. This puts the new one first, for new terminals:"
    fi
    case "${SHELL:-}" in
        */bash) profile=.bashrc ;;
        */zsh) profile=.zshrc ;;
        *) profile=.profile ;;
    esac
    echo "  echo 'export PATH=\"$bin:\$PATH\"' >> ~/$profile"
}

# No config file of curl's, and nothing but HTTPS, after a redirect too.
fetch() {
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --output "$2" "$1" \
        || fail "the download of $1 failed; $kept"
    [ -f "$2" ] || fail "the download of $1 gave no file; $kept"
}

# The lines of SHA256SUMS for the archive.
sums_of() { awk -v name="$archive" '{ file = $2; sub(/^\*/, "", file); if (file == name) print $1 }' "$work/SHA256SUMS"; }

# Downloads the release, checks it, and only then puts its binary in place.
install_release() {
    kept='nothing was installed or changed'
    name=ordo-v$version-x86_64-unknown-linux-musl
    archive=$name.tar.gz
    work=
    beside=
    trap 'rm -rf "$work" "$beside"' EXIT
    trap 'exit 1' HUP INT TERM
    work=$(mktemp -d) || fail "there is no temporary folder; $kept"
    from=https://github.com/Renseck/ordo/releases/download/v$version
    fetch "$from/$archive" "$work/$archive"
    fetch "$from/SHA256SUMS" "$work/SHA256SUMS"
    lines=$(sums_of | wc -l | tr -d ' ')
    [ "$lines" = 1 ] || fail "SHA256SUMS has $lines lines for $archive, expected 1; $kept"
    [ "$(sums_of)" = "$(sha256sum <"$work/$archive" | cut -d ' ' -f 1)" ] \
        || fail "$archive does not have the checksum of SHA256SUMS; $kept"
    mkdir "$work/new"
    (cd "$work/new" && tar -xzf "../$archive") || fail "$archive cannot be unpacked; $kept"
    new=$work/new/$name/ordo
    [ -f "$new" ] || fail "$archive has no $name/ordo; $kept"
    said=$("$new" --version) || said="$said (it failed)"
    [ "$said" = "ordo $version" ] || fail "the downloaded binary says '$said', expected 'ordo $version'; $kept"
    # A rename in the folder itself, so that there is always a whole ordo.
    mkdir -p "$bin" || fail "$bin cannot be made; $kept"
    beside=$bin/.ordo.$$
    cp "$new" "$beside" && chmod 755 "$beside" && mv -f "$beside" "$bin/ordo" || fail "$bin/ordo cannot be written; $kept"
    rm -rf "$work"
    trap - EXIT HUP INT TERM
}

copy_marketplace() {
    if [ -e "$market" ]; then
        if [ ! -f "$market/.claude-plugin/marketplace.json" ]; then
            warn "$market is there and is no marketplace of ordo's; it was left alone"
            return 1
        fi
        rm -rf "$market" || return 1
    fi
    mkdir -p "$market/.claude-plugin" \
        && cp "$clone/.claude-plugin/marketplace.json" "$market/.claude-plugin/" \
        && cp -R "$clone/claude-plugin" "$market/claude-plugin"
}

register_plugin() {
    # Claude Code refuses another source for a name that it has. The remove takes the plugin along.
    claude plugin marketplace remove ordo >/dev/null 2>&1 || true
    claude plugin marketplace add "$market" && claude plugin install ordo@ordo
}

one_of='give one of the two: --version <v> for a release, such as --version 0.1.0, or --from-source to build this clone'
if [ "$from_source" = yes ]; then
    [ -z "$version" ] || fail "$one_of"
    clone=$(CDPATH= cd "$(dirname "$0")/.." && pwd)
    [ -f "$clone/crates/ordo-cli/Cargo.toml" ] || fail "$clone is no clone of ordo"
    command -v cargo >/dev/null 2>&1 || fail 'cargo is not on PATH (https://rustup.rs)'
    [ -n "$root" ] || root=${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}
    mkdir -p "$root"
    root=$(CDPATH= cd "$root" && pwd)
    bin=$root/bin
    market=$bin/ordo-claude-marketplace
    cargo install --locked --force --path "$clone/crates/ordo-cli" --root "$root" \
        || fail 'cargo install failed; nothing else was done'
    echo "ordo: installed $bin/ordo"
    echo "ordo:   to take it out: cargo uninstall --root \"$root\" ordo-cli"
else
    [ -n "$version" ] || fail "$one_of"
    case "$version" in *[!0-9A-Za-z.-]*) good=no ;; *) good=yes ;; esac
    echo "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' || good=no
    [ "$good" = yes ] || fail "'$version' is no version; give it without a v, such as 0.1.0 or 0.1.0-rc.1"
    [ "$(uname -s) $(uname -m)" = 'Linux x86_64' ] \
        || fail 'this script has a release for Linux on x86_64 only; on another system build a clone'
    command -v curl >/dev/null 2>&1 || fail 'curl is not on PATH'
    [ -n "$root" ] || root=$HOME/.local
    case "$root" in /* | [A-Za-z]:/*) ;; *) root=$PWD/$root ;; esac
    bin=$root/bin
    market=Renseck/ordo#v$version
    install_release
    echo "ordo: installed $bin/ordo, version $version"
    echo "ordo:   to take it out: rm '$bin/ordo'"
fi
show_first

# The plugin after the binary: an ordo without `claude hook` answers a hook with exit code 2.
if [ "$plugin" = no ]; then
    echo 'ordo: no plugin, as asked'
elif ! command -v claude >/dev/null 2>&1; then
    echo 'ordo: claude is not on PATH, so there is no plugin'
else
    if [ -n "${CLAUDE_CONFIG_DIR:-}" ]; then
        echo "ordo: the plugin goes into the Claude Code folder $CLAUDE_CONFIG_DIR (CLAUDE_CONFIG_DIR)"
    else
        echo "ordo: the plugin goes into the Claude Code folder $HOME/.claude (the normal one)"
    fi
    if { [ -n "$version" ] || copy_marketplace; } && register_plugin; then
        echo "ordo: registered the plugin ordo@ordo from $market"
        and=
        [ -n "$version" ] || and='; then delete that folder'
        echo "ordo:   to take it out: claude plugin uninstall ordo@ordo; claude plugin marketplace remove ordo$and"
    else
        warn 'the plugin is not registered. ordo itself is installed. To register it by hand:'
        echo "  claude plugin marketplace remove ordo; claude plugin marketplace add '$market'; claude plugin install ordo@ordo"
    fi
fi
echo 'ordo: run `ordo doctor`: it prints the permission rules for your Claude Code settings; nothing here writes them'
