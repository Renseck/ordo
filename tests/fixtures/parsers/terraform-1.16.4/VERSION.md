# Terraform 1.16.4 fixtures

Real output of Terraform 1.16.4 (linux_amd64), captured on 2026-12-20 by Rens' generic fixture script v2
(`ordo-fixtures-v2.sh`) in WSL Ubuntu 24.04; see `00-terraform-version.txt`. Every command's stdout and stderr were
captured separately; every rc was 0.

- Cases 01-06 use only `terraform_data` (built in) with a local backend: create, no-op, update/replace/delete with an
  output change, forget (`removed` with `destroy = false`), import (`import` block), refresh-only. `NN-*-main.tf` is
  each case's configuration; `NN-*-plan.txt` is `terraform plan -out`, `NN-*-show.json` is `terraform show -json` of
  that plan (stdout only; its stderr was empty), `NN-*-apply.txt` is `terraform apply` of the saved plan.
- Case 07 uses `hashicorp/local` 2.9.1 (from `07-provider-versions.txt`, the lock file's version): a `local_file`
  created (`07-create-*`), then removed outside Terraform, then planned normally (`07-drift-*`) and with
  `-refresh-only` (`07-drift-refresh-only-*`); `07-terraform-version.txt` lists the provider.

The sensitive variable's value `DUMMY-VALUE-NOT-A-SECRET` is kept on purpose: tests assert that no record holds it.
Sanitised before commit: nothing in these files needed it (no paths, hosts or names); the ansible set's note lists
the path classes replaced there.
