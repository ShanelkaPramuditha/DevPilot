---
name: build-feature
description: Take a feature from idea to reviewed code, covering the plan, spec, tickets, tests and review.
argument-hint: "What should it do? Or an issue number to continue from"
disable-model-invocation: true
---

# Build a feature

Read `docs/agents/workflow.md` first: it defines **run**, **follow**, **checks** and **finish**.

Given an issue number, read the issue and its sub-issues. If it is already specified (a spec, a ticket or an agent brief), start at step 3. Otherwise treat it as the idea for step 1.

## 1. Agree the plan

Follow `grill-with-docs`. Include which existing page, service or model the feature extends, and the seams to test at.

Done when the user confirms the plan.

## 2. Size it

Tell the user which size you picked and why:

- **Small**: fits in one session as one reviewable change. The agreed plan is the spec; go to step 3.
- **Large**: anything more. Follow `to-spec`, then `to-tickets`. Both publish to the public issue tracker, so show the user the spec before publishing it.

Done when the size is stated and, for a large feature, the user has approved the tickets and they are published.

## 3. Build

Follow `implement` for the plan, or for each ticket in turn, taking only tickets whose blockers are done. Commit each ticket separately.

While building, run `codebase-design` when a new module's interface is in question. A process, file or clock call that blocks a test goes behind a parameter or a trait, like `Runner` in `src/wsl/mod.rs`. Windows API calls belong in `src/platform/`.

If a ticket turns out to contradict the plan, stop and settle it with the user before continuing.

Done when every ticket is committed. If the session has to end earlier, follow `handoff` and give the user the `/build-feature <issue number>` that continues.

## 4. Finish

Follow **Finish** in `docs/agents/workflow.md`.
