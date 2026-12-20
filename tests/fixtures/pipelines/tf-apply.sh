# Stands in for `terraform apply "$ORDO_ARTIFACT_PLAN"`: replays a captured apply run.
if [ -s "$ORDO_ARTIFACT_PLAN" ]; then ordo_gate plan_read 1; fi
while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done < .ordo/fixtures/terraform/apply.txt
