# ansible-core 2.21.4 fixtures

Real output of ansible-core 2.21.4 (Python 3.13, `stdout_callback = ansible.builtin.default`), captured on
2026-12-20 by Rens' generic fixture script v2 (`ordo-fixtures-v2.sh`) in WSL Ubuntu 24.04. See `00-ansible-version.txt`.

- `11`-`14` are stdout only (the script sent stderr to separate files; all of them were empty). rc: 0 for 11-13, 4
  for 14 (a failed and an unreachable host).
- `12-ansible-run-tty.txt` and `13-ansible-rerun-tty.txt` are the same runs under util-linux `script -q -e -c` (a PTY,
  stdout and stderr merged), each against a fresh output directory; see `15-script-version.txt`. The typescript's
  `Script started` and `Script done` lines are util-linux's, not the playbook's.
- `10-*` and `14-*` are the playbooks and inventories.

Sanitised before commit (paths only): the WSL home and the consumer's clone path became `~` and `~/src/project`, the
`mktemp -d` directory became `/tmp/fixture`. Hosts are the fixture's own `alpha`, `beta`, `gamma` (loopback).
