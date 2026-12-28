---
name: fix-bug
description: Take a bug from report to reviewed fix, covering reproduction, cause, regression test and review.
argument-hint: "What goes wrong? Or an issue number"
disable-model-invocation: true
---

# Fix a bug

Read `docs/agents/workflow.md` first: it defines **run**, **follow**, **checks** and **finish**.

## 1. Pin down the symptom

Read the issue if given a number. Establish what the user did, what happened and what they expected; ask only for what the report and the code cannot tell you.

Done when you can state the symptom in one sentence.

## 2. Diagnose and fix

Run `diagnosing-bugs` through all its phases. In DevPilot:

- Many bugs come from the output of `wsl.exe`, `winget` or `ssh`. Capture the real output and replay it through the parser in a test.
- When the bug only shows on Windows and you are not on it, ask the user to run one command or script and paste the output.
- Run `dotnet-testability` when a process, file or clock call blocks the regression test, and `dotnet-pinvoke` when the cause is in a Windows API call.

Keep the diff to the fix and its test.

Done when the regression test covers the symptom, or you have stated why no test can reach it.

## 3. Look for siblings

Search for the same mistake elsewhere in the code. Fix identical cases in a separate commit; list anything less certain for the user.

## 4. Finish

Follow **Finish** in `docs/agents/workflow.md`. State the cause in the commit message. If the code's structure is what let the bug in, suggest `/improve-code` with the area to look at.
