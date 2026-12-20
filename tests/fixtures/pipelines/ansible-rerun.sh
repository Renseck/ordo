# Stands in for ansible-playbook: replays a captured run (stdout only).
while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done < .ordo/fixtures/ansible/rerun.txt
