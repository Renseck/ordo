//! The hook that keeps an agent of this repository to its own calls (`.claude/hooks/guard.ps1`, D144, D183): what it
//! stops, and what it lets pass.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use ordo_exec::shells::{Shell, for_test};

/// Stopped. A line that begins with two spaces belongs to the one before it.
const STOPPED: &str = r#"gh pr merge 24 --merge --match-head-commit abc
gh pr merge --admin
gh -R o/r pr merge 24
gh pr -R o/r merge 24
gh.exe pr merge 24
/usr/bin/gh pr merge 24
GH_PAGER= gh pr merge 24
cd x && gh pr merge 24 --auto
gh repo edit o/r --visibility private
gh repo delete o/r --yes
gh repo rename new -R o/r
gh repo archive o/r --yes
gh repo unarchive o/r
gh release create v1
gh release edit v1 --draft=false
gh release delete v1
gh release delete-asset v1 x
gh release upload v1 x.zip
gh workflow run ci.yml
gh workflow enable ci.yml
gh workflow disable -R o/r ci.yml
gh secret set TOKEN --body x
gh secret -R o/r delete TOKEN
gh secret remove TOKEN
gh variable set NAME --body x
gh variable delete NAME
gh ruleset edit 5
gh rs delete 5
gh api -X PATCH repos/o/r
gh api -XDELETE repos/o/r/git/refs/heads/x
gh api repos/o/r -X=PUT
gh api repos/o/r -iXPATCH
gh api --method POST repos/o/r/rulesets
gh api repos/o/r --method=delete
gh api repos/o/r -X "PATCH"
gh api repos/o/r -f name=x
gh api repos/o/r -fname=x
gh api repos/o/r -F private=true
gh api repos/o/r --field a=b
gh api repos/o/r --raw-field a=b
gh api repos/o/r --input body.json
gh api graphql -f query='mutation { x }'
echo '{}' | gh api repos/o/r --input -
$x = gh api repos/o/r -X PATCH
gh api repos/{owner}/{repo} -X PATCH
gh api "repos/{owner}/{repo}/x y" -X PATCH
gh api repos/$(cat f)/x -X PATCH
gh api repos/$(cat $(echo f))/x -X PATCH
gh api repos/${env:R}/x -X PATCH
x=$(gh api repos/o/r -X PATCH)
gh api repos/o/r \
  -X PATCH
gh api repos/o/r `
  --method PUT
git push origin main
cargo test"#;

/// Let through.
const PASSED: &str = r#"gh pr create --draft --title "gh pr merge" --body-file f
gh pr comment 24 --body "please gh pr merge 24"
gh pr close 24 --delete-branch
gh pr ready 24
gh pr view 24 --json state --jq .state
gh pr view merge
gh pr checks 24
gh run view 5 --log-failed
gh run list --workflow ci.yml
gh repo view o/r
gh release list
gh release view v1
gh release download v1
gh workflow list
gh workflow view ci.yml
gh run rerun 5 --failed
gh secret list
gh secret --help
gh variable list -R o/r
gh variable get NAME
gh ruleset list
gh ruleset view 5
gh rs check main
gh api repos/o/r
gh api repos/{owner}/{repo} --jq .visibility
gh api -X GET repos/o/r
gh api --method GET repos/o/r
gh api -H "X-Y: z" repos/o/r/actions --paginate --slurp
gh api repos/o/r --jq '.[] | select(.x == "-X POST")'
gh api -i repos/o/r
grep -rn "gh pr merge" docs
# gh pr merge 24
git log --oneline
pwsh -NoProfile -File tools/dev.ps1 push-review review/x"#;

/// Runs the hook on every command of the JSON list on stdin, in one shell: its exit codes, one per line.
const EACH: &str = "$all = [Console]::In.ReadToEnd() | ConvertFrom-Json\n\
    foreach ($one in $all) {\n\
    [Console]::SetIn([IO.StringReader]::new((@{ tool_input = @{ command = $one } } | ConvertTo-Json)))\n\
    & $env:GUARD\n\
    [Console]::Out.WriteLine(\"code $LASTEXITCODE\")\n}";

fn cases(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for line in text.lines() {
        match all.last_mut().filter(|_| line.starts_with("  ")) {
            Some(last) => *last = format!("{last}\n{line}"),
            None => all.push(line.to_owned()),
        }
    }
    all
}

#[test]
fn the_hook_stops_what_is_the_humans_and_lets_the_rest_pass_d183() {
    let Some(pwsh) = for_test(Shell::Pwsh) else {
        return;
    };
    // A copy, because it writes a line per stopped call two folders above itself.
    let dir = std::env::temp_dir().join(format!("ordo-guard-{}", std::process::id()));
    let hooks = dir.join(".claude").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap_or_else(|e| panic!("{e}"));
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.claude/hooks/guard.ps1");
    let guard = hooks.join("guard.ps1");
    std::fs::copy(&own, &guard).unwrap_or_else(|e| panic!("{own:?}: {e}"));
    let (stopped, passed) = (cases(STOPPED), cases(PASSED));
    let all: Vec<_> = stopped.iter().chain(&passed).collect();
    let mut shell = Command::new(pwsh)
        .args(["-NoProfile", "-NonInteractive", "-Command", EACH])
        .env("GUARD", &guard)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let input = serde_json::to_vec(&all).unwrap_or_else(|e| panic!("{e}"));
    let mut stdin = shell.stdin.take().unwrap_or_else(|| panic!("no stdin"));
    stdin.write_all(&input).unwrap_or_else(|e| panic!("{e}"));
    drop(stdin);
    let o = shell.wait_with_output().unwrap_or_else(|e| panic!("{e}"));
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let codes: Vec<_> = text
        .lines()
        .filter_map(|l| l.strip_prefix("code "))
        .collect();
    assert_eq!(codes.len(), all.len(), "{o:?}");
    for (n, (one, code)) in all.iter().zip(codes).enumerate() {
        let want = if n < stopped.len() { "2" } else { "0" };
        assert_eq!(code, want, "{one}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
