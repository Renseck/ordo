#!/bin/sh
# Installs ordo from this clone, and its Claude Code plugin (spec 15.6).
#
#   scripts/install.sh --from-source [--root <root>] [--no-claude]
#
# First the binary: `cargo install --locked` into <root>/bin; without --root into CARGO_INSTALL_ROOT,
# else CARGO_HOME, else ~/.cargo (the `install.root` of a cargo config is not looked at). Then, when
# claude is on PATH, the plugin: a copy of .claude-plugin/marketplace.json and claude-plugin/ goes to
# <root>/bin/ordo-claude-marketplace, and that folder is registered as the marketplace `ordo`. A copy,
# because Claude Code reads a folder live and a clone changes with every checkout.
#
# It writes no settings and no permission rules (D164). `ordo doctor` prints the rules.
set -eu

fail() {
    echo "ordo: $*" >&2
    exit 1
}
warn() { echo "WARNING: ordo: $*" >&2; }

from_source=no
plugin=yes
root=
while [ $# -gt 0 ]; do
    case "$1" in
        --from-source) from_source=yes ;;
        --no-claude) plugin=no ;;
        --root)
            [ $# -ge 2 ] || fail '--root needs a folder'
            root=$2
            shift
            ;;
        *) fail "unknown argument $1; it takes --from-source, --root <root> and --no-claude" ;;
    esac
    shift
done

# The plugin calls `ordo` by its name: the first one on PATH answers.
show_first() {
    first=$(command -v ordo 2>/dev/null || true)
    if [ -z "$first" ]; then
        warn "$bin is not on PATH, and the plugin starts ordo from there"
    elif [ "$first" != "$bin/ordo" ]; then
        warn "$first comes before $bin/ordo on PATH; the plugin starts that one"
    fi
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
    # The name may be there with another folder; without it this does nothing.
    claude plugin marketplace remove ordo >/dev/null 2>&1 || true
    claude plugin marketplace add "$market" && claude plugin install ordo@ordo
}

[ "$from_source" = yes ] || fail 'there is no release yet: run it with --from-source'
clone=$(CDPATH= cd "$(dirname "$0")/.." && pwd)
[ -f "$clone/crates/ordo-cli/Cargo.toml" ] || fail "$clone is no clone of ordo"
command -v cargo >/dev/null 2>&1 || fail 'cargo is not on PATH (https://rustup.rs)'
[ -n "$root" ] || root=${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}
mkdir -p "$root"
root=$(CDPATH= cd "$root" && pwd)

cargo install --locked --force --path "$clone/crates/ordo-cli" --root "$root" \
    || fail 'cargo install failed; nothing else was done'
bin=$root/bin
echo "ordo: installed $bin/ordo"
echo "ordo:   to take it out: cargo uninstall --root \"$root\" ordo-cli"

# The plugin after the binary: an ordo without `claude hook` answers a hook with exit code 2.
market=$bin/ordo-claude-marketplace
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
    show_first
    if copy_marketplace && register_plugin; then
        echo "ordo: registered the plugin ordo@ordo from $market"
        echo 'ordo:   to take it out: claude plugin uninstall ordo@ordo; claude plugin marketplace remove ordo; then delete that folder'
    else
        warn 'the plugin is not registered'
    fi
fi
echo 'ordo: run `ordo doctor`: it prints the permission rules for your Claude Code settings; nothing here writes them'
