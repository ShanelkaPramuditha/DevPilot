---
name: ship-release
description: Prepare and publish a DevPilot release, covering readiness checks, version choice, tag and verification.
argument-hint: "Version, such as 1.5.0 or 1.5.0-rc.1. Leave empty to have one suggested"
disable-model-invocation: true
---

# Ship a release

`RELEASING.md` is the source of truth for version rules, commands and recovery. Read it first, and `docs/agents/issue-tracker.md` for how to use `gh` here.

## 1. Check readiness

Fetch `main` and the tags, then check every item under "Before releasing" in `RELEASING.md` against GitHub:

- CI passed on the latest commit of `main`.
- Each pull request merged since the last tag has a label from `.github/release.yml`. Propose labels for the rest and apply them once the user agrees.
- Open pull requests and open `bug` issues: list them so the user can decide whether to wait.

Done when every item is reported as passed or as a blocker. A blocker stops the release until it is resolved or, for open pull requests and issues, the user accepts it.

## 2. Choose the version

Read the changes since the last tag and apply the version rules. With no earlier tag, ask the user for the first version. If the user gave a version that does not fit the changes, say why.

Show the version, the reason, and a short summary of what users get.

## 3. Publish

Pushing the tag publishes the release to every user through the in-app update, and a published version cannot be reused. Ask the user to approve the exact tag and commit, and wait for the reply, even when they gave the version at the start.

Then create the annotated tag on that commit and push it. If this session is not allowed to push tags, give the user the commands from `RELEASING.md` with the version filled in.

## 4. Verify

Follow the Release workflow run to its end. If it fails, find the cause and take the matching route under "When something goes wrong", asking before deleting any tag.

When it succeeds, check the release has its five files and correct notes, and is marked Latest or pre-release as intended.

Done when you have given the user the release link and the remaining manual step: installing it over the previous version.
