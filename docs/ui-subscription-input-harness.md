# Fixed subscription input aid

The `subscription-input-harness` feature includes an input aid only in Windows
libtests (`cfg(test)`). Default builds and production binaries have no hook.
The ignored `subscription_fixed_input_native` entry requires the exact
child-only `NEXTFO_SUBSCRIPTION_INPUT_ACK=FIXED_PUBLIC_SUBSCRIPTION_INPUT_ONLY`
before constructing any window, worker or profile. No URL/path/command is read
from environment. It must not be run without separately reviewed recovery,
profile/config preservation and explicit live authorization.

The entry uses the production constructor, tray, profile, worker and PipeBackend.
It does not skip first run or open the subscription panel. Once the operator
opens that panel, it fills the pinned public success corpus, then the pinned
HTTP-200 broken corpus after actual success, then empty input after actual
failure. Each phase fills once. Every request still requires a real Update
button click; node selection and exit remain separate explicit actions.
After the three expected replies (success, failure, success) and no pending
panel/command work, an explicit window Close uses the same `exit_ui` as tray
Exit in this isolated harness only. It never closes automatically or enables
this on an unexpected result. Before completion the existing close behavior
remains. Production binaries retain their window-to-tray behavior unchanged.
The harness exit check runs after drawing, so an Update release in the same
frame has already created pending work and prevents the harness from queuing Stop.
An unexpected result/input stops the aid without replay. It does not intercept
or change the production request/WinHTTP path. A window return is not evidence
of worker join, subscription success, configuration preservation or safe cleanup.

Offline tests use the existing test-owned App and real egui pointer frames;
they perform no service/network/native-window/elevation/product-profile I/O.
The existing configured font setup is reused. This delivery's validation is
offline only. The historical K93 v10 group separately recorded explicit test-window
Close and actual exit 0; it does not prove the default production window or tray
Exit behavior. D is accepted by the operator's 2026-12-03 decision; uncovered
boundaries and the original Finish failure remain in the [D index](reports/rust-hardening-d-acceptance-index.md).
