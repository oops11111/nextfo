# Windows sidecar version-probe ownership

## Stage contract

Dependencies: main `58a9c9d96e3ca78ddb1af1561392cf8ca694ea05`, [final-session executable probing](release-r2-tun-session-exe-probe.md), and the existing Windows helper Job/process/output owner. Scope is Windows version probing only. Non-Windows probing, banner classification, flag fallback, session preparation and the shared five-second probe deadline remain unchanged. No dependencies or Windows API features are added.

The former Windows path polled a direct child, then called `wait_with_output` after its exit. A descendant retaining an inherited output handle could delay EOF beyond the polling deadline. A `try_wait` error also returned without explicit terminal confirmation. Windows version probing now uses a narrowly scoped entry to the existing owned Windows helper runner. It accepts exactly one `-v` or `--version` argument and caps the current OperationContext at the same caller-supplied deadline for both attempts. Cancellation, earlier deadlines and scope identity are preserved.

The reused runner captures at most 64 KiB per output stream, contains the process tree in its existing Job, and returns output only after root terminal, Job-empty and output closure checks. On failure it retains the existing termination/confirmation ownership behavior. Its ProcessOwner, pipe, drain and runner implementation are unchanged. This is not a guarantee to return within five seconds under exceptional OS failures: safe terminal confirmation may delay return. No raw child output is logged. A runner error fails version verification rather than being interpreted as a rejected version flag.

## Verification and limits

- `cargo fmt --all` and `cargo fmt --all -- --check`: exit 0.
- `cargo test --locked --offline -p nextfo-dataplane --lib version_probe_`: exit 0; 3 passed, 0 failed, 0 ignored on Windows.
- `cargo test --locked --offline -p nextfo-dataplane --lib tun_session_probe`: exit 0; 2 passed, 0 failed, 0 ignored.
- `cargo test --locked --offline -p nextfo-dataplane --lib verified`: exit 0; 6 passed, 0 failed, 0 ignored.
- `cargo clippy --locked --offline -p nextfo-dataplane --all-targets -- -D warnings`: exit 0.
- Relative links, privacy scan and `git diff --check`: passed.

The new tests use an injected runner and synthetic Output values, covering exact argument admission, rejection before work, shared/earlier deadlines, unchanged surrounding scope, cancellation/expiry before work, success on either output stream, nonzero flag rejection, wrong/empty/invalid-UTF-8 banners and runner error propagation. They do not create a Job, call native process APIs or execute a version probe. Adjacent regression tests use synthetic files and fake callbacks only. No real DLL/sidecar, network, service or installation operation was performed.

Acceptance is source wiring and pure/fake contract coverage, subject to Root review and required platform CI. This stage does not independently retest the reused native owner, fix the unchanged non-Windows probe lifecycle, establish artifact provenance or grant distribution permission. [R2 source/API and notice gates](release-r2-wintun-selected-api-map.md), official DLL evidence, R4 and release acceptance remain HOLD.
