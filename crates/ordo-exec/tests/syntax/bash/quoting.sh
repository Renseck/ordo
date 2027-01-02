# Quotes inside quotes, and everything that looks like a comment and is none.
echo a#b a # b
echo "a # b" 'c # d' $'e\'# f' # g
echo ${#v} $# ${v#x} ${v%%#*} "${v:-its # here}" "${v:-'}' # there}" # h
echo \# not \' a \" quote # i
echo "nested $(echo "inner $(echo 'deep # x') # y") z" # j
echo `echo old style` and on # k
echo "a
# not a comment: inside the string
b" # l
x=$((16#ff + (2 * 3))) # m
y=$( (cd /tmp && pwd) ) # n
z="$(printf '%s\n' "${list[@]}" | sort -u)" # o
printf '%s\n' a \
    b # p
[[ $x =~ ^[0-9]+$ ]] && echo number # q
echo $"translated" "${arr[*]//\"/}" '$not' # r
