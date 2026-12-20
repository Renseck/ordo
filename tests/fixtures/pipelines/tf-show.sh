# Stands in for `terraform show -json "$ORDO_ARTIFACT_PLAN"`: the plan is already JSON.
while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done < "$ORDO_ARTIFACT_PLAN"
