# Master skill workflow

Shared rules for the master skills: `/build-feature`, `/fix-bug`, `/improve-code` and `/ship-release`.

## Running another skill's step

- **run `name`**: call the Skill tool with that name.
- **follow `name`**: that skill is user-invoked, so the Skill tool cannot reach it. Read `.claude/skills/<name>/SKILL.md` and carry out its process, opening the files it links to when it calls for them.

Carry answers forward: when a step asks something the user already settled in this run, state the settled answer and continue. The approvals named in the master skill still need the user's reply.

## Checks

These are the checks CI runs:

```powershell
dotnet format DevPilot.sln --verify-no-changes
dotnet build DevPilot.sln --configuration Release -p:TreatWarningsAsErrors=true
dotnet test DevPilot.sln --configuration Release
```

The app and its tests target `net10.0-windows` with WPF, so the tests run only on Windows. On Linux (Claude Code cloud sessions), the format check and the build do work with Microsoft's .NET SDK when the environment variable `EnableWindowsTargeting=true` is set; add `HUSKY=0` to skip the git hooks. CI is the check for the tests: those you could not run are **unverified**, including the red step of a test-first change. Report them that way until CI passes.

Views have no automated tests. Put logic in `Core`, `Models` or `Services`, where `tests/` can reach it, and give the user a short list of steps to try for whatever is left in the UI.

The Rust version has its own checks, run in `rust/`. They all work on Linux too:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Finish

1. Run the checks above.
2. Update what the change made stale: `README.md` (feature list, repository layout), and the `DependentUpon` list in `DevPilot.csproj` for a new `MainWindow.*.cs` file.
3. Commit on a branch other than `main`.
4. Run `code-review` on the commits from this run, unless a step already did. Fix what is real and commit the fixes.
5. Report: what changed, which checks passed, what is unverified, and what to try by hand. Offer to open a pull request with a label from `.github/release.yml`, and open it once the user agrees. Put `Closes #<n>` in its description for each issue it completes.
