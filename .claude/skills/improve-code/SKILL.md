---
name: improve-code
description: Improve existing code without changing what it does, covering finding the target, design, refactoring and review.
argument-hint: "Which area? Leave empty to find the best candidate"
disable-model-invocation: true
---

# Improve the code

Read `docs/agents/workflow.md` first: it defines **run**, **follow**, **checks** and **finish**.

## 1. Choose the target

- **The user named a specific refactor**: take it and go to step 2.
- **The user named an area, or nothing**: follow `improve-codebase-architecture` until the user picks a candidate and the design is agreed, then go to step 3.

## 2. Agree the design

Run `codebase-design` and show the user the shape after the change: what moves where, and which interfaces change. A rename or a move inside one file needs no approval.

Done when the user agrees.

## 3. Protect the behaviour

Find the tests that cover the code being moved. Where there are none and `tests/` can reach it, add tests for the current behaviour and commit them before refactoring. Put a process, file or clock call that is in the way behind a parameter or a trait, like `Runner` in `src/wsl/mod.rs`.

Done when each behaviour at risk has a test or is on the list to try by hand.

## 4. Refactor

Do one refactoring at a time, with a commit after each. Bugs you notice go on a list for `/fix-bug`, so these commits stay behaviour-preserving.

If the work will not fit in one session, follow `to-tickets` for the rest.

## 5. Finish

Follow **Finish** in `docs/agents/workflow.md`.
