#!/usr/bin/env bash
# Restarts the units that a change touched, one host after the other.
set -euo pipefail

declare -a hosts=("$@")	# the hosts, as given
declare -A seen=()
readonly unit="${ORDO_INPUT_UNIT:-app}"   # not a comment inside: ${unit#app}
tries=$(( ${#hosts[@]} * 2 ))

log() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*" >&2; }  # to stderr

function restart {
    local host=$1 state
    state=$(ssh "$host" "systemctl is-active '$unit' || true")  # a command inside quotes
    case "$state" in
        active|activating) log "$host: $unit is $state" ;;
        failed) log "$host: was failed"; return 3 ;;   # stop here
        *) log "$host: unknown state '$state'" ;;
    esac
    ssh "$host" sudo systemctl restart "$unit" 2>&1 | sed "s/^/$host: /"
}

trap 'log "stopped at line $LINENO"' ERR

for host in "${hosts[@]}"; do
    [[ -n ${seen[$host]:-} ]] && continue   # twice in the list
    seen[$host]=1
    if ! restart "$host"; then
        log "gave up on $host after $tries tries"
        exit 3
    fi
    (( tries-- )) || true
done

changed=$(diff <(sort before.txt) <(sort after.txt) | grep -c '^[<>]' || true)
ordo_gate hosts "${#hosts[@]}"
ordo_gate changed "$changed"  # the number of lines that differ
echo "it's done: ${#seen[@]} hosts" # the end
