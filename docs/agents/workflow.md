# Master skill workflow

Shared rules for the master skills: `/build-feature`, `/fix-bug`, `/improve-code` and `/ship-release`.

## Running another skill's step

- **run `name`**: call the Skill tool with that name.
- **follow `name`**: that skill is user-invoked, so the Skill tool cannot reach it. Read `.claude/skills/<name>/SKILL.md` and carry out its process, opening the files it links to when it calls for them.

Carry answers forward: when a step asks something the user already settled in this run, state the settled answer and continue. The approvals named in the master skill still need the user's reply.

## Checks

These are the checks CI runs. They all work on Linux too:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Code for Windows is only compiled there. When you change `src/platform/` on Linux, also run `cargo clippy` with `--target x86_64-pc-windows-gnu`, which needs `rustup target add x86_64-pc-windows-gnu` and `mingw-w64`. What such code does stays **unverified** until someone tries it on Windows: say so, and give the user a short list of steps to try.

## Finish

1. Run the checks above.
2. Update what the change made stale: `README.md` (feature list, repository layout).
3. Commit on a branch other than `main`.
4. Run `code-review` on the commits from this run, unless a step already did. Fix what is real and commit the fixes.
5. Report: what changed, which checks passed, what is unverified, and what to try by hand. Offer to open a pull request with a label from `.github/release.yml`, and open it once the user agrees. Put `Closes #<n>` in its description for each issue it completes.
