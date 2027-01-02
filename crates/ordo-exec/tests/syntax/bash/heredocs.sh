# Heredocs of every kind. What is inside one is no comment and no string.
cat <<EOF
plain body with a # and one ' and a "
and $(echo "a substitution")
EOF

cat <<'PY' | python3 -  # the program is data here
import sys  # python's own comment
print("it's", len(sys.argv))
PY

	cat <<-END
	indented with tabs # still the body
	END
echo after the tabs # a comment again

cat <<A <<"B"   # two on one line
first # body
A
second ' body
B

sql=$(cat <<SQL
select '#' from t -- where x = "y"
SQL
)
echo "$sql" <<< "a here-string # no comment" # but this is one
if true; then
    cat > "$ORDO_ARTIFACTS/note.txt" <<EOF
    written $(date) # by the step
EOF
fi # the end
