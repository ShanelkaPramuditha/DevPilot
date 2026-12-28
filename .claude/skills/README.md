# Agent skills

Skills for Claude Code, loaded automatically when it is opened in this repository.

## Master skills: start here

Written for DevPilot. Each runs a whole task by using the skills further down in the right order, and
stops for your approval at the important points. You start them by typing the command.

| Command | Takes you from | Uses |
|---|---|---|
| `/build-feature <idea or issue>` | An idea to reviewed code | `grill-with-docs`, `to-spec`, `to-tickets`, `implement`, `tdd` |
| `/fix-bug <symptom or issue>` | A bug report to a tested fix | `diagnosing-bugs`, `dotnet-testability`, `dotnet-pinvoke` |
| `/improve-code [area]` | Messy code to a cleaner design with the same behaviour | `improve-codebase-architecture`, `codebase-design`, `csharp-refactoring` |
| `/ship-release [version]` | `main` to a published release | [RELEASING.md](../../RELEASING.md) |

Their shared rules are in [docs/agents/workflow.md](../../docs/agents/workflow.md). For incoming issues, use `/triage`.

## Individual skills

Use these on their own when you want a single step. They are unmodified copies of upstream skills (both
MIT, see [licenses](licenses)), chosen to fit a WPF/.NET app; only the Codex-specific `agents/` metadata was
left out.

### From [mattpocock/skills](https://github.com/mattpocock/skills)

Commit `558baad362af1352fb24c7998d758ba15ed8d581`.

| Skill | Use it to | Started by |
|---|---|---|
| `setup-matt-pocock-skills` | Set the issue tracker, labels and doc locations. **Run once, before `to-spec`, `to-tickets` or `triage`** | You |
| `grill-with-docs` | Be interviewed about a plan before building it, recording terms and decisions | You |
| `to-spec` | Turn the conversation into a spec on the issue tracker | You |
| `to-tickets` | Split a spec into small tickets with dependencies | You |
| `implement` | Build a spec or ticket, then commit it | You |
| `triage` | Sort incoming issues and prepare them for work | You |
| `improve-codebase-architecture` | Find refactoring opportunities and report them | You |
| `handoff` | Summarise a session for the next one | You |
| `tdd` | Work test-first, one small slice at a time | You or Claude |
| `diagnosing-bugs` | Reproduce, minimise and fix hard bugs | You or Claude |
| `grilling` | Stress-test a decision (used by `grill-with-docs`) | You or Claude |
| `domain-modeling` | Maintain `GLOSSARY.md` and decision records | You or Claude |
| `codebase-design` | Design modules with small interfaces | You or Claude |

`tdd` and `implement` mention a `code-review` skill: that is Claude Code's built-in one.

### From [dotnet/skills](https://github.com/dotnet/skills)

Commit `33c0c744b09ba5c8c0f73b0ec12cbedbc8806412`.

| Skill | Use it for |
|---|---|
| `csharp-refactoring` | Behaviour-preserving refactors, such as splitting up the `MainWindow` partial classes |
| `dotnet-pinvoke` | Win32 calls (`SleepBlocker`, `SystemInfo`, `WindowAttention`) |
| `dotnet-testability` | Making code that uses processes, files or the clock testable |

These mention other skills from the same repository that are not installed here.

## Updating

For an individual skill, copy its folder from the upstream repository over the one here, review the diff, and update the commit above.
