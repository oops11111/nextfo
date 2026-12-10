# P0-1 Phase C: source-preparation and TLS fixture dependency evidence

Date: 2026-12-08 (Perth). Base main `2a6c451a079943050e87da1f54593ac76f96c188`.

**Source/offline preparation only. The ignored native entry has not run. No preparation approval, one-shot release or consumption file was created or consumed. P0-1 remains NOT ACCEPTED.**

## Stage contract

- Dependencies: [production binding plan](../plans/front-quality-p0-1-production-binding.md), merged Phase B shared engine, existing workspace dependencies, and the exact dev-only TLS fixture versions below.
- Scope: service unit-test fixture, pure binding validation, the narrowly amended dev-dependency exception and lock. No production request/Core/SessionHost/sidecar policy change.
- Deliverables: ignored, dual-opt-in fixture using the existing private `Case/get`, `Native`, callback and async machine; exact preparation/manifest/review/release binding gates; offline checks and dependency facts.
- Acceptance: production normal/build graph unchanged, declared/material license facts inspected for the selected fixture closure, pure tests/fmt/strict clippy/build pass, no native run. Unknown or inconsistent identity, other dependency/feature change, broad TLS bypass or missing owner evidence stops the stage.

## Authorization and runtime boundaries

The old attempt records may agree with each other while referring to a different run. Their internal consistency does not bind the later prepared marker; no old grant is reused. The new test refuses missing/mismatched same-case source, test-executable, sidecar or prepared pins and missing content-hash links between manifest, review and release. A separate preparation approval precedes certificate/listener preparation. Final release consumption, if separately authorized in the future, must be CreateNew and occur before child launch. None of this code was executed during this stage.

The ignored entry requires both fixed opt-ins plus Root-authored private approvals. Opt-ins are not authority. It requires the exact inherited external Job handle, inheritance flag, exact membership, KILL_ON_JOB_CLOSE and no breakaway flags; it closes its duplicate before fixture creation so it cannot hold the Job alive after the external owner closes its handle. These native checks were compiled only, not exercised. Root must separately bind and retain the external owner.

A read-only IPv4 OWNER_PID_LISTENER query must independently find exactly the held Child PID on the proxy port, with the Child still live before/after query. Wrong PID, duplicate, wildcard or unknown evidence refuses before WinHTTP; address equality with the config is not attestation. This native query was not executed.

The fixture uses only owned loopback listeners, two fixed synthetic SOCKS hops, an in-memory generated leaf and fixed response. It reaches the original Phase-B `Case/get` rather than a second WinHTTP client. Production TLS remains unchanged; the existing test-only UNKNOWN_CA exception and exact leaf check precede response-body reads, without CN/date/wrong-usage exceptions. Source inventory includes Native/async/fixture/parser/context source, service manifest and workspace lock; the test executable hash additionally binds the compiled artifact.

The code retains unknown spawn/terminal and configuration ownership states, attempts child termination once, bounds worker waits, and checks each owned listener port independently. It does not turn a termination request, Drop or missing process name into confirmed cleanup. The external Job owner and independent cleanup still require pre-run review and real evidence. **The dynamic entry is NOT_EXECUTABLE for acceptance yet:** this PR does not provide a reviewed owner launcher. The next bounded stage must implement/review a Rust launcher using CreateProcessW suspended, restricted exact inherited handles, the precise kill-on-close/no-breakaway Job, AssignJob/Resume and held-handle bounded terminal confirmation; neither the old supervisor nor an unknown Codex host Job is a substitute. No Phase-C/native/installation/release acceptance is inferred here.

## Locked production graph and exact dev roots

Windows x64 service `normal,build` tree before/after is byte-identical: SHA-256 `a66073fbb9c88bbcb12962ee8b9433a7d3463cd2693ed84aee5403e4186ae9e6`. Root independently confirmed the same value. All pre-existing package name/version/source/checksum identities remain unchanged; lock additions and dependency-name disambiguation are dev-only.

- `rcgen =0.14.10`: defaults disabled; selected `crypto,ring`.
- `rustls =0.23.46`: defaults disabled; selected `ring,std,tls12`.
- Windows x64 normal/build union below the two dev edges: 20 unique registry packages; 20/20 existing local archive SHA-256 values equal lock checksums; 38 root material files inventoried. No source/archive download or third-party script execution was performed by this audit. Cargo build scripts ran only as part of the authorized offline checks.
- The workspace lock adds 32 identities across targets, not 32 selected Windows fixture packages. Inventory/resolve reachability is not itself a target closure. The remaining lock-only identities are separately listed below.

SPDX expressions are retained rather than searched for substrings: OR permits a stated alternative; AND requires both branches. `ring` requires Apache-2.0 AND ISC; `rustls` offers Apache-2.0 OR ISC OR MIT (MIT is an available review path). The selected closure also has MIT/Apache alternatives, ISC and BSD-3-Clause. Legacy `MIT/Apache-2.0` is recorded literally in lock-only metadata. The `wasi` expression offers MIT/Apache alternatives, including an Apache LLVM-exception alternative. Existing workspace expressions such as self_cell/r-efi can contain a GPL OR alternative without making every permitted choice GPL. This report does not claim the whole workspace has no GPL text or has been legally cleared.

### Selected Windows TLS closure

| Package | Lock/archive SHA-256 | Selected features | License expression | Root materials |
| --- | --- | --- | --- | --- |
| cc 1.12.0 | `95e45cf2980b2d467be49a9ed942c9179b701063a7ca3d037de7ee9bd67f8d66` | (none) | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| cfg-if 1.0.5 | `4e7648175b45a9a48536d676f68d918270699102aa8dab5496df06904c914600` | (none) | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| deranged 0.5.9 | `9e9de72ce2ad1f90dc62fa25f0f430ef85eb4b0d8fa0be4f30373bc40a21d28e` | default | MIT OR Apache-2.0 | LICENSE-Apache, LICENSE-MIT |
| find-msvc-tools 0.1.16 | `3e44f110d1777dc6559a51e7d45083945ded4f1bf3305494350f693b6d20b9c8` | (none) | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| getrandom 0.2.17 | `ff2abc00be7fca6ebc474524697ae276ad847ad0a6b3faa4bcb027e9a4614ad0` | (none) | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| num-conv 0.2.2 | `521739c6d2bac4aa25192232afe6841231376b2b26d4d9fae5ecf8ca5772e441` | (none) | MIT OR Apache-2.0 | LICENSE-Apache, LICENSE-MIT |
| once_cell 1.21.4 | `9f7c3e4beb33f85d45ae3e3a1792185706c8e16d043238c593331cc7cd313b50` | alloc, race, std | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| powerfmt 0.2.1 | `4a6394b9e965e73d0a289ee54f589087e2c676aedf60885baf52c76b771e4958` | (none) | MIT OR Apache-2.0 | LICENSE-Apache, LICENSE-MIT |
| rcgen 0.14.10 | `8774e05a7d0de114588e6a28fe7e71694b82614ed569d86d8b389dfbc98b8ad8` | crypto, ring | MIT OR Apache-2.0 | LICENSE |
| ring 0.17.14 | `a4689e6c2294d81e88dc6261c768b63bc4fcdb852be6d1352498b114f61383b7` | alloc, default, dev_urandom_fallback | Apache-2.0 AND ISC | LICENSE, LICENSE-BoringSSL, LICENSE-other-bits |
| rustls 0.23.46 | `48e13bd8c0e9365c43cfa5c9e8f9ad49d3c8444926c9aac819e0e4dc503c8fdf` | ring, std, tls12 | Apache-2.0 OR ISC OR MIT | LICENSE-APACHE, LICENSE-ISC, LICENSE-MIT |
| rustls-pki-types 1.16.0 | `102f35f7de7b06d8c61f1cff6592f5253e0dea431c74867aad5dfd70f44663fb` | alloc, default, std | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| rustls-webpki 0.103.17 | `e3a0760a887c14823fca5a1c970b01d47c328c696c0c64829d1df50e8f853fd5` | alloc, ring, std | ISC | LICENSE |
| shlex 2.0.1 | `f8fadd59c855ef2080decdef8ff161eb6661b86933c9d82e5ba29dc602a55aba` | default, std | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| subtle 2.6.1 | `13c2bddecc57b384dee18652358fb23172facb8a2c51ccc10d74c157bdea3292` | (none) | BSD-3-Clause | LICENSE |
| time 0.3.55 | `cdb87b95ec50ddfa440816d227a17b2ccbdda963a316a727fda0fc4334f7d134` | alloc, std | MIT OR Apache-2.0 | LICENSE-Apache, LICENSE-MIT |
| time-core 0.1.9 | `9e1c906769ad99c88eaa54e728060edef082f8e358ff32030cb7c7d315e81109` | (none) | MIT OR Apache-2.0 | LICENSE-Apache, LICENSE-MIT |
| untrusted 0.9.0 | `8ecb6da28b8a351d773b68d5825ac39017e680750f980f3a1a85cd8dd28a47c1` | (none) | ISC | LICENSE.txt |
| yasna 0.6.0 | `b5f6765e852b9b4dc8e2a76843e4d64d1cea8e79bcde0b6901aea8e7c7f08282` | default, std, time | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| zeroize 1.9.2 | `85ccff8a4805aba1eaa4cd4afcd49f7557dd2cf5fd79ffc37f8959466effc5aa` | alloc, default | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |

### Root material byte inventory

These are exact archived-package root-material identities, not copied license text or a claim of complete final NOTICE/payload mapping. The cache archive identity was hash-gated before treating its extracted root materials as that package; extracted-file/archive member matching is covered below.

| Package / material | Bytes | SHA-256 |
| --- | --- | --- |
| cc 1.12.0 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| cc 1.12.0 / LICENSE-MIT | 1057 | `378f5840b258e2779c39418f3f2d7b2ba96f1c7917dd6be0713f88305dbda397` |
| cfg-if 1.0.5 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| cfg-if 1.0.5 / LICENSE-MIT | 1057 | `378f5840b258e2779c39418f3f2d7b2ba96f1c7917dd6be0713f88305dbda397` |
| deranged 0.5.9 / LICENSE-Apache | 11349 | `edd65bdd88957a205c47d53fa499eed8865a70320f0f03f6391668cb304ea376` |
| deranged 0.5.9 / LICENSE-MIT | 1062 | `231c837c45eb53f108fb48929e488965bc4fcc14e9ea21d35f50e6b99d98685b` |
| find-msvc-tools 0.1.16 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| find-msvc-tools 0.1.16 / LICENSE-MIT | 1057 | `378f5840b258e2779c39418f3f2d7b2ba96f1c7917dd6be0713f88305dbda397` |
| getrandom 0.2.17 / LICENSE-APACHE | 10849 | `aaff376532ea30a0cd5330b9502ad4a4c8bf769c539c87ffe78819d188a18ebf` |
| getrandom 0.2.17 / LICENSE-MIT | 1130 | `42fa16951ce7f24b5a467a40e5b449a1d41e662f97ca779864f053f39e097737` |
| num-conv 0.2.2 / LICENSE-Apache | 10174 | `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594` |
| num-conv 0.2.2 / LICENSE-MIT | 1050 | `e2e245f2b566d0bfafb0f6a04c16b82d710c4e6e7d799e39bb4ef6e541b85b98` |
| once_cell 1.21.4 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| once_cell 1.21.4 / LICENSE-MIT | 1023 | `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3` |
| powerfmt 0.2.1 / LICENSE-Apache | 11349 | `155420c6403d4e0fca34105e3c03fdd6939b64c393c7ec6f95f5b72c5474eab0` |
| powerfmt 0.2.1 / LICENSE-MIT | 1062 | `070dbc7dda03a29296f2d58bdb9b7331af90f2abc9f31df22875d1eabaf29852` |
| rcgen 0.14.10 / LICENSE | 11670 | `debe6fed7ac143217c7f533759c54b14f18cd01d5fe195c51d83c2ae2d136cb4` |
| ring 0.17.14 / LICENSE | 499 | `b3d734001a94efff3579978d953391aa7115f877657d25eb54037a43875d078a` |
| ring 0.17.14 / LICENSE-BoringSSL | 14870 | `005fc765ddc5115da796cca915baa9557abae13ff35e0a47c47affc56f6c414d` |
| ring 0.17.14 / LICENSE-other-bits | 731 | `f025ccfb7dfb6bdfedc75ca0f67acc69e6fb4998143d834f7c2f38a29989680f` |
| rustls 0.23.46 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| rustls 0.23.46 / LICENSE-ISC | 775 | `7cfafc877eccc46c0e346ccbaa5c51bb6b894d2b818e617d970211e232785ad4` |
| rustls 0.23.46 / LICENSE-MIT | 1082 | `709e3175b4212f7b13aa93971c9f62ff8c69ec45ad8c6532a7e0c41d7a7d6f8c` |
| rustls-pki-types 1.16.0 / LICENSE-APACHE | 10835 | `45fd05c4865e7c350b98ad7ac50e1b15462d49af4a91e9b0c9dd933dc9a69742` |
| rustls-pki-types 1.16.0 / LICENSE-MIT | 1080 | `9117d922e667125508dde62b02c1f57ed22f5ad21eb536aa2e2d99e1c796e639` |
| rustls-webpki 0.103.17 / LICENSE | 916 | `5b698ca13897be3afdb7174256fa1574f8c6892b8bea1a66dd6469d3fe27885a` |
| shlex 2.0.1 / LICENSE-APACHE | 566 | `553fffcd9b1cb158bc3e9edc35da85ca5c3b3d7d2e61c883ebcfa8a65814b583` |
| shlex 2.0.1 / LICENSE-MIT | 1092 | `4455bf75a91154108304cb283e0fea9948c14f13e20d60887cf2552449dea3b1` |
| subtle 2.6.1 / LICENSE | 1582 | `d1fc1bc0d155df60b2e7705b6b2ae02a05c96f948e1cec6e2fb86360b09f346b` |
| time 0.3.55 / LICENSE-Apache | 10174 | `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594` |
| time 0.3.55 / LICENSE-MIT | 1057 | `2537228d9a1b44a5dc595241349cae7090b326c8de165aaf89bfddef4a00d0fc` |
| time-core 0.1.9 / LICENSE-Apache | 10174 | `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594` |
| time-core 0.1.9 / LICENSE-MIT | 1057 | `2537228d9a1b44a5dc595241349cae7090b326c8de165aaf89bfddef4a00d0fc` |
| untrusted 0.9.0 / LICENSE.txt | 769 | `7abd9b6960dcf7d4d0a48606a5b71bfe37d472db68d70637f3a58a56785f1621` |
| yasna 0.6.0 / LICENSE-APACHE | 10847 | `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2` |
| yasna 0.6.0 / LICENSE-MIT | 1055 | `2a7df90e60fd5512b8bca35d3ce90e068f21c52d962855053fd1d9e2e7ca0f16` |
| zeroize 1.9.2 / LICENSE-APACHE | 11358 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| zeroize 1.9.2 / LICENSE-MIT | 1082 | `8c7516d4b27b1e495be5e38b612298b63de48d05f49cdac94f70f3cd70f8864b` |

### Other added lock identities (not selected Windows TLS inputs)

| Package | License metadata |
| --- | --- |
| asn1-rs 0.7.2 | MIT OR Apache-2.0 |
| asn1-rs-derive 0.6.0 | MIT OR Apache-2.0 |
| asn1-rs-impl 0.2.0 | MIT/Apache-2.0 |
| bit-vec 0.9.1 | Apache-2.0 OR MIT |
| data-encoding 2.11.1 | MIT |
| der-parser 10.0.0 | MIT OR Apache-2.0 |
| lazy_static 1.5.1 | MIT OR Apache-2.0 |
| minimal-lexical 0.2.1 | MIT/Apache-2.0 |
| nom 7.1.3 | MIT |
| num-bigint 0.4.8 | MIT OR Apache-2.0 |
| num-integer 0.1.47 | MIT OR Apache-2.0 |
| oid-registry 0.8.1 | MIT OR Apache-2.0 |
| rusticata-macros 4.1.0 | MIT/Apache-2.0 |
| synstructure 0.13.2 | MIT |
| time-macros 0.2.32 | MIT OR Apache-2.0 |
| wasi 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| x509-parser 0.18.1 | MIT OR Apache-2.0 |

## Offline verification / remaining gate

Commands use Cargo 1.99.1, `--locked --offline`, isolated build output, debug information disabled and incremental compilation disabled. No fixture/native entry or authorization file operation is executed by the pure checks.

- Initial pure binding tests: 6 passed; following the exact Job and PID/listener tightening, 8 passed / 0 failed. These are successive versions, not cumulative results.
- Before that tightening, WinHTTP default regression was 28 passed / 3 ignored, strict service all-target Clippy passed, and service library build passed. Final frozen source: fmt/check exit 0; eight pure binding tests passed; default WinHTTP regression 30 passed / 3 ignored (includes the eight, not cumulative); strict service all-target Clippy exit 0; service library product build exit 0. Earlier results are not relabeled as final-head results.
- No dynamic test, real WinHTTP, socket bind, Child launch, source release or one-shot consumption was executed.

Source preparation, CI and this dependency inventory do not grant a runtime attempt. A future exact fresh assembly needs Root review, complete owner/source/artifact/input binding, explicit preparation permission and separate one-shot release. P0-2/N1–N4, R2/R4 and release HOLDs remain unchanged.

Preparation failures retained: an initial ownership-patch adaptation assertion
rejected before writing source; checks that followed on unchanged source were
not counted as ownership-fix validation. The new ownership source then passed
eight pure tests but strict Clippy rejected a manual range check (exit 101).
The check was replaced with the equivalent inclusive-range contains expression,
without an allow; final same-filter/regression/fmt/Clippy/build checks follow.
No failed round caused a native run or authorization-file operation.

Readiness socket review correction: the temporary TCP readiness stream is not
inserted into the long-lived socket ledger. It is synchronously shut down and
dropped in that block, avoiding a second cleanup shutdown of an already settled
clone. Long-lived protocol/relay sockets retain their existing ledger behavior.
This is source/fake evidence only; no readiness connection was executed.

## Future-only review timing update (2026-12-10)

A subsequent source change extends the Root approval window to 60 seconds and the child-process observation wait to 120 seconds for future separately authorized groups. The fixture run, I/O, and readiness budgets remain 10, 4, and 3 seconds. Prior groups retain their original timing, outcome, and evidence; this source-only update does not retry or reclassify them and provides no new runtime acceptance.
The 120-second value bounds child-process observation only; it does not bound total owner lifetime or blocking native process/Job operations.
