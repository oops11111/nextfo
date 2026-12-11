# SR3 owned graphics fixture

Status: first bounded owned graphics run passed on the observed GL 3.3 / GLSL
140 profile. This is a profile-specific SR3 result; it does not accept SR6 or
the broader shader, product, or release gates.

## Scope

The Windows-only unit module is behind `cfg(all(test, windows))`; its single
graphics entry is ignored by default. It creates an owned hidden eframe Glow
context in a child test process and renders the actual patched `egui_glow`
`Painter` into a fixture-owned RGBA8 framebuffer. It uses manually specified
full-quad meshes and two owned 1×1 textures, without Nextfo app constructors,
fonts, services, configuration, IPC, external network, elevation, installed
files, or desktop capture. Pixel readback remains in memory.

The parent invokes the exact ignored test filter once with painter dithering off
and once on. It supervises only the returned `Child` handle. Each child has a
45-second deadline; timeout or status-read failure requests termination and
polls that same handle for at most five more seconds. Any such cleanup path
fails the case; if exit is not observed, cleanup is unconfirmed. Fixed-function
`GL_DITHER` is disabled and restored around the owned framebuffer checks.
Hardware acceleration is preferred, not required. A passing run prints only a
sanitized GLSL profile label, numeric GL version, and dither mode.

## Checks represented

- **Shader and caller path:** eframe's actual Glow painter is initialized and a
  second `Painter::new` compiles the patched fragment shader with each dither
  toggle. Compile, link, context, or framebuffer setup errors fail the child.
- **2×2 tile:** forward and reverse byte gradients plus a fractional
  vertex-color × texture sample pin the shader's `[0,2;3,1]` rank pattern at
  half-pixel centers. The on-mode readback goldens are forward top
  `[128,128]`, bottom `[127,128]`; reverse top `[128,127]`, bottom
  `[127,127]`; fractional top `[128,127]`, bottom `[127,128]`. The pure byte
  reference also checks each pixel against every alternative rank using at
  least one stimulus.
- **Full painter behavior:** multichannel gradient and premultiplied overlay
  checkpoints traverse the real painter, and a transparent-clear pass checks
  `[64,32,16,128]` with exact alpha 128. This covers the fragment alpha path
  separately from the opaque blend result.
- **Ownership:** painter resources and the FBO are explicitly destroyed on
  the normal path while the context is current. The child must return normally
  before the parent accepts that mode; the second mode is not started after a
  failure.

## Verification

Executed locally with Rust 1.99.1:

| Command | Result |
| --- | --- |
| `cargo +1.99.1 test --locked --offline -p nextfo-ui --lib independent_byte_goldens_cover_each_rank_and_the_texture_product` | PASS, 1 passed |
| `cargo +1.99.1 test --locked --offline -p nextfo-ui --lib --no-run` | PASS, test executable compiled; ignored graphics entry was not executed |
| `cargo +1.99.1 clippy --locked --offline -p nextfo-ui --all-targets -- -D warnings` | PASS |
| `cargo +1.99.1 fmt --all -- --check` | PASS |

After source review, Root ran the exact ignored graphics entry with
`--ignored --exact --test-threads=1`. The parent test exited 0; both off and on
children exited normally (no timeout, kill, or retry). Both reported only the
sanitized profile `gl140`, GL `3.3`, and their dither mode. Shader creation,
FBO completeness, all three 2×2 golden stimuli, gradient/overlay checkpoints,
exact transparent-pass RGBA `[64,32,16,128]`, and final `glGetError()==NO_ERROR`
passed. No product, network, service, or system-state behavior was exercised.

Root also independently ran the package's five pure ordered-dither tests: PASS,
5 passed, 0 failed. The local focused reference test remains separately
reported above.

A preliminary pure-golden run exposed an incorrect expected OFF array in the
new reference; correcting that expected value made the focused test pass. An
initial compile-only iteration also exposed an unavailable Glow type name; the
code now uses eframe's `GlowConfiguration`. Neither was an executed graphics
failure.

## Limits

The result covers only the observed GL 3.3 / GLSL 140 profile. It does not
establish ES behavior, other drivers, a VM, subjective visual quality, shader
permission coverage, final payload notices, signing, installation, or P0-2
acceptance.
