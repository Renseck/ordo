# ordo

ordo runs the commands that a person has to approve. A coding agent, or you, describes what should run. You read it in a
terminal, approve it by typing the first digits of its hash, and ordo runs exactly that text and keeps a record of it.

- **Blocks**: one script that an agent submits for you to approve.
- **Pipelines**: stages, approvals, checks on the output (gates) and files passed between steps, written as TOML in your
  own repository under `.ordo/`.
- **Probes**: small checks whose latest results stand on a status page, with their age.
- **Records**: what ran, on what, with which output and which result.

An agent can submit and read. The commands that approve or run something refuse when an agent calls them (exit code 14),
and it sees a run's output only after you release it, unless your project says that a pipeline needs no release. This
guards against mistakes; it is not a sandbox. An agent that can start any program on your machine is limited by that
machine's permissions, not by ordo.

## Status

ordo is written for one person, on Windows 11 or on Linux. The releases are pre-releases: formats and commands can still
change.

## Install

[docs/cli.md](docs/cli.md#installing) has the ways to install a release: the script, or mise with
`"github:Renseck/ordo" = "<version>"`. To build a clone you need git and Rust (rustup installs the version that this
repository pins). On Windows you also need PowerShell 7.

    scripts/install.ps1 -Version <version>       # Windows, a release
    scripts/install.sh --version <version>       # Linux, a release
    scripts/install.ps1 -FromSource              # Windows, this clone
    scripts/install.sh --from-source             # Linux, this clone

When Claude Code is installed, the script also registers ordo's plugin for it. `-NoClaude` or `--no-claude` leaves that
out. Then run `ordo doctor`: it shows what ordo found and what is missing.

## Use it

In a repository with `.ordo/project.toml`:

    ordo validate .ordo/project.toml --kind project
    ordo submit block block.json    # an agent, or you
    ordo approve                    # you: read, approve, watch it run
    ordo console                    # the same and more, full screen

## Read more

- [docs/cli.md](docs/cli.md): every command, the formats' defaults and the exit codes
- [docs/console.md](docs/console.md): the console
- [schema/v1](schema/v1): the JSON Schemas
- [docs/decisions.md](docs/decisions.md): why it is built this way

## License

MIT, see [LICENSE](LICENSE).
