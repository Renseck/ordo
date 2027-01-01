#!/bin/sh
# A check in POSIX sh: no arrays, no [[ ]].
set -eu

fail() {
    echo "check: $*" >&2   # to stderr
    exit 1
}

root=${1:-.}
name="${2:-it's # no name}"   # in sh this quote is a character
[ -d "$root" ] || fail "no folder '$root'"   # quoted, so a space is fine

count=0
for f in "$root"/*.conf; do
    [ -e "$f" ] || continue   # no match: the pattern itself
    while IFS='=' read -r key value; do
        case $key in
            ''|\#*) continue ;;   # an empty line, or a comment of the file
            port) [ "$value" -gt 0 ] || fail "$f: port $value" ;;
        esac
    done < "$f"
    count=$((count + 1))
done

until [ "$count" -le 0 ]; do count=$((count - 1)); done
if [ $# -gt 1 ]; then echo "$# arguments, ${#root} characters"; fi   # $# is no comment
echo "ok `date +%F`" # done
