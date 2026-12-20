# Stands in for `terraform plan -out`: replays a captured plan run, and writes the plan as
# `terraform show -json` gave it.
replay() { while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done < "$1"; }
replay .ordo/fixtures/terraform/plan.txt
replay .ordo/fixtures/terraform/show.json > "$ORDO_ARTIFACT_PLAN"
ordo_gate plan_written 1
