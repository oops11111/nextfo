# P0-1 Rust owner-launcher: source-only stage contract

Date: 2026-12-08 (Perth). Base main `828d4f5f967a3887e54b282f981a34eacd693a9d`
(PR #288 merged). Dependency: [production binding plan](front-quality-p0-1-production-binding.md)
and its source-preparation fixture; Phase C/P0-1 remain NOT ACCEPTED.

## Scope and deliverables

A separate workspace tool crate, `tools/p01-owner-launcher`, provides a fixed
service-test launcher and pure/fake lifecycle tests. It is not a service product
binary or production request entry. Reuse only already locked workspace packages
(including windows-sys, serde/serde_json and sha2); no new external package or
production feature. Workspace/member/lock changes are limited to this local tool
and the fixture's test-only binding. No Core/SessionHost/WFP/install changes.

The same stage updates Phase C source/executable/manifest/review/release pins
for the owner tool and includes workspace Cargo.toml/lock in source identity.
An ephemeral inherited handle is a runtime fact, not a number a pre-launch
approval can predict: carry it through the restricted inherited-handle list and
private environment, then bind its validated same-run observation into prepared
identity. The owner's actual executable and compiled source must match the
Root-approved identities before the child is created. No grant is generated or
consumed during this source stage.

## Acceptance matrix

| ID | Scenario | Required observable result | Offline verification |
| --- | --- | --- | --- |
| L1 | Missing/extra CLI arguments, foreign harness/filter | Fixed refusal; no native backend call. Only the fixed nextfo-service unit-test executable/filter and bounded private descriptor are accepted. | Pure argument/path/command-line tests; normal tests use fake backend. |
| L2 | Job creation/configuration/read-back failure or flag deviation | Refuse unless read-back flags equal KILL_ON_JOB_CLOSE exactly; neither breakaway bit allowed. | Fake API order and each failed step. |
| L3 | Zero/multiple/unmarked inherited handles | Refuse; native STARTUPINFOEX handle list contains exactly the inherited Job. CREATE_SUSPENDED/CREATE_NO_WINDOW and fixed Unicode environment/arguments only. | Pure list/flags/quoting/environment tests; compile native code without executing it. |
| L4 | Create/Assign/member/Resume failure | Never resume before exact assignment/member confirmation; one bounded abort/terminal confirmation keeps unknown as failure. | Fake trace and failures at every transition. |
| L5 | Normal wait, timeout, wait/terminate/query uncertainty | Success requires process terminal AND Job active count zero; timeout requests Job termination once then performs bounded confirmation. RAII owns process/thread/Job/attribute list. | Fake timeouts, errors, active descendants, drop counters; no real Job/process. |
| L6 | Missing/mismatched owner source/executable/workspace binding | Preparation/manifest/review/release refuse; no unreviewed launcher identity can be substituted in the reviewed path. | Pure schema and hash-link negative cases. |
| L7 | Default fmt/clippy/tests/build | No launcher, ignored test, socket, sidecar, WinHTTP or authorization operation runs; Windows native implementation only compiles. | Locked/offline targeted tests, strict Clippy, build and required CI. |
| L8 | Any result/error | Only fixed enums and bounded counts on stdout/stderr, never paths, argv, handles, hashes or raw OS text. | Pure formatter/error tests and source review. |

## Plan and stops

1. Verify exact base and write this contract before code. Keep all work in a new
   writable source snapshot; preserve other worktrees/private runtime evidence.
2. Implement a pure fail-closed lifecycle driver with injected backend first,
   then a Windows-only RAII backend and a default-refusing tool main.
3. Bind the tool's immutable source and executable identities into the existing
   private Phase C schema; do not create approvals/releases or repair old ones.
4. Run only pure/fake tests, formatting, strict Clippy and compilation. Record
   failures honestly; compare production service normal/build graph unchanged.
5. Root reviews fixed diff and required CI before squash merge. No second
   implementation PR and no native execution is authorized here.

Any new external crate, needed production feature, actual launcher/native/Job
execution, sidecar/WinHTTP/socket activity, authorization creation/consumption,
installation/system/K93 action or changed product direction stops this stage.
Compilation and fake success are not Windows Job/runtime acceptance. A later
exact fresh pre-run review and explicit release remain mandatory.

The child also observes its unique parent PID via documented Toolhelp32, opens
only that parent with limited query/synchronization rights, verifies creation
time predates the child and the parent remains live, then queries/locks/hashes
the actual process image. Environment strings are cross-checks, never the image
source. Only the tool's Windows dependency adds ToolHelp support; no new package
or production feature is added. PID absence/duplicates/zero, reuse-time inversion
and image-hash mismatch have pure projection cases. This is parent-image binding,
not a claim of cryptographic execution-flow or anti-administrator attestation.

## Future-only owner wait amendment (2026-12-10)

For future separately authorized Phase-C groups after this source change, the child-process observation wait limit is 120 seconds. The existing process identity, held-handle terminal observation, one termination attempt, bounded confirmation, exact Job membership, and zero-active-process success gate are unchanged. Earlier 60-second groups remain historical and are not reclassified. A source change does not establish runtime behavior.
This bounds only child-process observation, not total owner lifetime; process creation and Job operations are outside this wait timeout.
