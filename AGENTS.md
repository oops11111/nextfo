# Nextfo agent instructions

## Default engineering workflow

For Nextfo development, fixes, refactoring, reviews and engineering documentation,
load and apply the installed `software-engineering` skill before starting work if
it is available. Discover it through the environment's skill catalog; do not
assume a machine-specific path. If it is unavailable, use the portable workflow
below and record that fallback in the handoff. Do not install a skill or add a
project dependency just to satisfy this instruction.

These instructions organize work within the current task's authorization. Preserve
higher-priority instructions, user constraints, product decisions, existing work
and task-specific review gates. This file does not authorize live tests, system
changes, installation, external communication, publication, merging or release.
Source checks, fake tests, CI success and historical acceptance do not establish
unobserved runtime behavior, license clearance or release acceptance.

## Portable workflow

Follow `DISCOVER -> DEFINE -> HYPOTHESIZE -> PLAN -> IMPLEMENT -> VERIFY -> REVIEW -> HANDOFF`.
Scale the record to the task, but retain acceptance and evidence. For a plan-only
or read-only task, stop at its authorized boundary rather than proceeding to edits.

1. **DISCOVER:** Read applicable instructions, current plans, relevant source,
   manifests/locks, build configuration and Git status. Establish the exact base
   and existing failures. Separate verified facts, assumptions and unknowns.
2. **DEFINE:** Before implementation, write an explicit acceptance matrix with
   an ID, input/scenario, expected observable result and verification method for
   each item. Include normal, boundary, failure and relevant regression cases.
   State scope, non-goals, resource/security constraints and stop conditions.
3. **HYPOTHESIZE:** State testable explanations or design alternatives and the
   evidence that would distinguish or disprove them. Give concise decision
   reasons; do not present a guess as an observed cause.
4. **PLAN:** Choose the smallest effective change, affected files, verification,
   review/CI requirements and a safe rollback. Reuse existing architecture and
   dependencies; surface any required scope or compatibility change first.
5. **IMPLEMENT:** Make bounded changes and preserve unrelated user work. Add a
   failing regression first when feasible. Do not weaken assertions, suppress
   errors or fabricate output to make a check pass.
6. **VERIFY:** Run authorized focused checks and relevant regressions, then the
   required build/static/CI checks for the change. Follow the repository's
   [check guidance](README.md) and the current stage contract; documentation-only
   work does not require product execution. Record exact commands, environment,
   exit codes, test counts and evidence, including failures and checks not run.
7. **REVIEW:** Compare the actual diff and results with every acceptance item.
   Mark each `PASS`, `FAIL`, `NOT_RUN` or `BLOCKED` with evidence. Check relevant
   resource ownership, failure/late-result behavior, privacy and compatibility.
   A failed check returns to investigation; it is not acceptance.
8. **HANDOFF:** Give the structured YAML below at completion, interruption or
   transfer. Record branch/base/head, changed files, PR/CI evidence, limitations
   and next actions. Recheck inherited claims before relying on them.

Stop the affected operation on missing authority, unexpected concurrent changes,
possible data loss/secret exposure or conflicting requirements. Preserve evidence
and report the concrete blocker. Limit a repeated failure to three materially
different, evidence-supported attempts; stop earlier without new evidence.
Continue only independent, safe work already authorized. Do not silently relax
requirements or promote partial verification to completion.

Keep public artifacts free of secrets, private configuration, unnecessary local
paths and session data. Existing [hardening](docs/plans/rust-core-hardening.md)
and [release](docs/plans/release-and-installer.md) gates remain in force; read
the current stage and task decisions rather than treating this file as clearance.

## Handoff schema

Use `null` for unknown values and `[]` for empty lists. Keep evidence references
useful and sanitized; distinguish actual execution from intended checks.

```yaml
handoff_version: 1
task_id: null
status: IN_PROGRESS # IN_PROGRESS | VERIFIED | PARTIAL | BLOCKED
objective: null
repository:
  branch: null
  base_commit: null
  current_commit: null
  working_tree: null
constraints: []
non_goals: []
facts: []
assumptions: []
decisions: []
changes: []
acceptance: []
verification: []
rejected_hypotheses: []
blockers: []
risks: []
rollback: []
next_actions: []
```
