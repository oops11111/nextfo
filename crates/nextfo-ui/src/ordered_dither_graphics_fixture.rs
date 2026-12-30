//! Default-off, owned-context validation for the patched egui_glow painter.
//!
//! This fixture only uses synthetic geometry, textures, and an in-memory FBO.
//! It does not enter the Nextfo application or touch external product state.

use std::{
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use eframe::{
    egui::{self, Color32, Pos2, Rect, ViewportCommand},
    egui_glow::{GlowConfiguration, HardwareAcceleration, Painter},
    glow::{self, HasContext as _},
    App, NativeOptions,
};

const CHILD_MODE: &str = "NEXTFO_ORDERED_DITHER_FIXTURE_CHILD";
const TEST_FILTER: &str = "ordered_dither_graphics_fixture::owned_graphics_fixture";
const CHILD_DEADLINE: Duration = Duration::from_secs(45);
const REAP_DEADLINE: Duration = Duration::from_secs(5);
const WIDTH: u32 = 16;
const HEIGHT: u32 = 4;
const TILE_X: u32 = 8;
const TILE_WIDTH: f32 = 2.0;
const TILE_HEIGHT: f32 = 2.0;

/// Explicitly launch with `--ignored`; the test always supervises its context-owning child.
#[test]
#[ignore = "requires an explicitly requested owned desktop GL context"]
fn owned_graphics_fixture() {
    match std::env::var(CHILD_MODE).as_deref() {
        Ok("off") => run_graphics_child(false),
        Ok("on") => run_graphics_child(true),
        _ => {
            supervise_child("off");
            supervise_child("on");
        }
    }
}

#[derive(Clone, Copy)]
enum TileStimulus {
    ForwardGradient,
    ReverseGradient,
    FractionalTexture,
}

const RANKS: [[u8; 2]; 2] = [[0, 2], [3, 1]];
const OFFSET_BYTES: [f32; 4] = [-0.375, -0.125, 0.125, 0.375];

fn byte_reference(
    stimulus: TileStimulus,
    rank_override: Option<u8>,
    x: u32,
    readback_y: u32,
    dither: bool,
) -> u8 {
    let gl_x = x as f32 + 0.5;
    let gl_y = HEIGHT as f32 - (readback_y as f32 + 0.5);
    let rank = rank_override.unwrap_or(RANKS[gl_y.floor() as usize % 2][gl_x.floor() as usize % 2]);
    let input = match stimulus {
        TileStimulus::ForwardGradient => 127.0 + (x as f32 - TILE_X as f32 + 0.5) / TILE_WIDTH,
        TileStimulus::ReverseGradient => 128.0 - (x as f32 - TILE_X as f32 + 0.5) / TILE_WIDTH,
        TileStimulus::FractionalTexture => 128.0 * 254.0 / 255.0,
    };
    let value = if dither {
        input + OFFSET_BYTES[rank as usize]
    } else {
        input
    };
    value.round().clamp(0.0, 255.0) as u8
}

fn reference_tile(stimulus: TileStimulus, dither: bool) -> [[u8; 2]; 2] {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            byte_reference(stimulus, None, TILE_X + column as u32, row as u32, dither)
        })
    })
}

#[test]
fn independent_byte_goldens_cover_each_rank_and_the_texture_product() {
    assert_eq!(
        reference_tile(TileStimulus::ForwardGradient, false),
        [[127, 128], [127, 128]]
    );
    assert_eq!(
        reference_tile(TileStimulus::ForwardGradient, true),
        [[128, 128], [127, 128]]
    );
    assert_eq!(
        reference_tile(TileStimulus::ReverseGradient, false),
        [[128, 127], [128, 127]]
    );
    assert_eq!(
        reference_tile(TileStimulus::ReverseGradient, true),
        [[128, 127], [127, 127]]
    );
    assert_eq!(
        reference_tile(TileStimulus::FractionalTexture, false),
        [[127, 127], [127, 127]]
    );
    assert_eq!(
        reference_tile(TileStimulus::FractionalTexture, true),
        [[128, 127], [127, 128]]
    );

    for gl_y in 0..2 {
        for gl_x in 0..2 {
            let readback_y = 1 - gl_y;
            let x = TILE_X + gl_x;
            let actual_rank = RANKS[gl_y as usize][gl_x as usize];
            for alternative_rank in (0..4).filter(|rank| *rank != actual_rank) {
                assert!(
                    [
                        TileStimulus::ForwardGradient,
                        TileStimulus::ReverseGradient,
                        TileStimulus::FractionalTexture,
                    ]
                    .into_iter()
                    .any(|stimulus| {
                        byte_reference(stimulus, Some(alternative_rank), x, readback_y, true)
                            != byte_reference(stimulus, Some(actual_rank), x, readback_y, true)
                    }),
                    "every pixel/rank substitution must be distinguished by a stimulus"
                );
            }
        }
    }
}

fn supervise_child(mode: &str) {
    let executable = std::env::current_exe().expect("test executable path is available");
    let mut child = Command::new(executable)
        .args([
            "--ignored",
            "--exact",
            TEST_FILTER,
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD_MODE, mode)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("owned graphics child starts");

    let deadline = Instant::now() + CHILD_DEADLINE;
    loop {
        match child.try_wait() {
            Err(error) => {
                let kill_result = child.kill();
                let reap_deadline = Instant::now() + REAP_DEADLINE;
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => panic!(
                            "owned graphics child status read failed ({error}); exit observed during cleanup, case fails"
                        ),
                        Ok(None) if Instant::now() < reap_deadline => {
                            thread::sleep(Duration::from_millis(20));
                        }
                        Ok(None) | Err(_) => panic!(
                            "owned graphics child status read failed ({error}); kill={kill_result:?}; exit/cleanup unconfirmed"
                        ),
                    }
                }
            }
            Ok(Some(status)) => {
                assert!(status.success(), "owned graphics child failed");
                return;
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            Ok(None) => break,
        }
    }

    let kill_result = child.kill();
    let reap_deadline = Instant::now() + REAP_DEADLINE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => panic!(
                "owned graphics child exceeded its deadline and exited during cleanup; the case fails"
            ),
            Ok(None) if Instant::now() < reap_deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(None) | Err(_) => {
                panic!(
                    "owned graphics child exceeded its deadline; kill={kill_result:?}; exit/cleanup unconfirmed"
                );
            }
        }
    }
}

fn run_graphics_child(dithering: bool) {
    use winit::platform::windows::EventLoopBuilderExtWindows as _;

    let options = NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([32.0, 32.0])
            .with_visible(false),
        renderer: eframe::Renderer::Glow,
        dithering,
        glow_options: GlowConfiguration {
            shader_version: None,
            hardware_acceleration: HardwareAcceleration::Preferred,
            vsync: false,
        },
        run_and_return: true,
        persist_window: false,
        persistence_path: None,
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..NativeOptions::default()
    };

    eframe::run_native(
        "nextfo-ordered-dither-graphics-fixture",
        options,
        Box::new(move |creation| {
            let gl = creation
                .gl
                .as_ref()
                .cloned()
                .expect("Glow renderer provides an owned GL context");
            render_and_check(&gl, dithering);
            creation
                .egui_ctx
                .send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            Ok(Box::new(CloseAfterFirstUi))
        }),
    )
    .unwrap_or_else(|error| {
        panic!(
            "owned graphics stage={}",
            crate::fixture_window_error(&error)
        )
    });
}

struct CloseAfterFirstUi;

impl App for CloseAfterFirstUi {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
}

struct FixedFunctionDitherGuard {
    gl: Arc<glow::Context>,
    was_enabled: bool,
}

impl FixedFunctionDitherGuard {
    fn disable(gl: Arc<glow::Context>) -> Self {
        // SAFETY: the context is current and remains owned by the child until run_native returns.
        let was_enabled = unsafe { gl.is_enabled(glow::DITHER) };
        // SAFETY: this changes only the child-owned context state, restored by Drop.
        unsafe { gl.disable(glow::DITHER) };
        Self { gl, was_enabled }
    }
}

impl Drop for FixedFunctionDitherGuard {
    fn drop(&mut self) {
        // SAFETY: this guard is created and dropped while the child's context is current.
        unsafe {
            if self.was_enabled {
                self.gl.enable(glow::DITHER);
            } else {
                self.gl.disable(glow::DITHER);
            }
        }
    }
}

struct OwnedFramebuffer {
    gl: Arc<glow::Context>,
    framebuffer: glow::Framebuffer,
    color_texture: glow::Texture,
    previous: Option<glow::Framebuffer>,
}

impl OwnedFramebuffer {
    fn new(gl: Arc<glow::Context>) -> Result<Self, &'static str> {
        // SAFETY: called from AppCreator while eframe's GL context is current.
        let previous = std::num::NonZeroU32::new(unsafe {
            gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING) as u32
        })
        .map(glow::NativeFramebuffer);
        // SAFETY: texture creation/binding is limited to this owned child context.
        let color_texture = unsafe { gl.create_texture().map_err(|_| "create FBO texture")? };
        // SAFETY: all operations target a texture created above in the current context.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(color_texture));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                WIDTH as i32,
                HEIGHT as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
        }

        // SAFETY: the texture is cleaned up if framebuffer creation fails.
        let framebuffer = match unsafe { gl.create_framebuffer() } {
            Ok(framebuffer) => framebuffer,
            Err(_) => {
                // SAFETY: the current context owns this newly created texture.
                unsafe { gl.delete_texture(color_texture) };
                return Err("create owned framebuffer");
            }
        };

        // SAFETY: attach only the fixture's RGBA8 texture to its owned FBO.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color_texture),
                0,
            );
        }
        // SAFETY: status query reads the currently bound owned framebuffer.
        let complete =
            unsafe { gl.check_framebuffer_status(glow::FRAMEBUFFER) } == glow::FRAMEBUFFER_COMPLETE;
        if !complete {
            // SAFETY: restore the prior binding and destroy only resources created above.
            unsafe {
                gl.bind_framebuffer(glow::FRAMEBUFFER, previous);
                gl.delete_framebuffer(framebuffer);
                gl.delete_texture(color_texture);
            }
            return Err("owned RGBA8 framebuffer is incomplete");
        }

        Ok(Self {
            gl,
            framebuffer,
            color_texture,
            previous,
        })
    }

    fn bind(&self) {
        // SAFETY: this is the fixture's live framebuffer in its current context.
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer))
        };
    }
}

impl Drop for OwnedFramebuffer {
    fn drop(&mut self) {
        // SAFETY: these handles were created by this child and its GL context is still current.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, self.previous);
            self.gl.delete_framebuffer(self.framebuffer);
            self.gl.delete_texture(self.color_texture);
        }
    }
}

fn render_and_check(gl: &Arc<glow::Context>, dithering: bool) {
    // SAFETY: the eframe-owned child GL context is current in AppCreator.
    let shading_language = unsafe { gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION) };
    let shader_profile = sanitized_shader_profile(&shading_language);
    // SAFETY: the same current context supports these core version queries.
    let gl_version = unsafe { gl.get_parameter_string(glow::VERSION) };
    let (gl_major, gl_minor) =
        parse_version_pair(&gl_version).expect("GL version has a numeric major/minor prefix");
    assert_ne!(shader_profile, "unparsed", "GLSL profile is classifiable");
    println!(
        "owned graphics fixture profile={shader_profile} gl={gl_major}.{gl_minor} dithering={dithering}"
    );
    let _fixed_function_dither = FixedFunctionDitherGuard::disable(gl.clone());
    let framebuffer = OwnedFramebuffer::new(gl.clone())
        .unwrap_or_else(|_| panic!("owned RGBA8 framebuffer setup failed"));
    let mut painter = Painter::new(gl.clone(), "", None, dithering)
        .unwrap_or_else(|_| panic!("patched painter compile/link failed"));

    let white_id = painter.register_native_texture(
        create_rgba_texture(gl, [255, 255, 255, 255])
            .unwrap_or_else(|_| panic!("white synthetic texture creation failed")),
    );
    let fractional_id = painter.register_native_texture(
        create_rgba_texture(gl, [254, 254, 254, 255])
            .unwrap_or_else(|_| panic!("fractional synthetic texture creation failed")),
    );

    for stimulus in [
        TileStimulus::ForwardGradient,
        TileStimulus::ReverseGradient,
        TileStimulus::FractionalTexture,
    ] {
        let primitive = tile_primitive(stimulus, white_id, fractional_id);
        let image = render_primitives(&mut painter, &framebuffer, vec![primitive]);
        assert_tile(&image, stimulus, dithering);
    }

    let pipeline = render_primitives(&mut painter, &framebuffer, pipeline_primitives(white_id));
    assert_pixel_close(&pipeline, 2, 1, [64, 73, 64, 255], 1);
    let overlay_expected = if dithering {
        [127, 92, 79, 255]
    } else {
        [128, 92, 80, 255]
    };
    assert_pixel_close(&pipeline, 10, 1, overlay_expected, 1);

    let alpha = render_primitives(
        &mut painter,
        &framebuffer,
        vec![transparent_alpha_primitive(white_id)],
    );
    // The whole 2x2 dither tile (and the full 4x4 quad): the offset is
    // scaled by alpha (U-8), so no tile position may push a channel
    // across a rounding boundary or break premultiplication.
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(
                image_pixel(&alpha, x, y),
                [64, 32, 16, 128],
                "at ({x}, {y})"
            );
        }
    }

    // SAFETY: painter resources are explicitly destroyed while this context is current.
    painter.destroy();
    drop(painter);
    drop(framebuffer);
    // SAFETY: the context remains current until eframe exits the owned child.
    assert_eq!(unsafe { gl.get_error() }, glow::NO_ERROR);
}

fn parse_version_pair(value: &str) -> Option<(u32, u32)> {
    value.split_whitespace().find_map(|part| {
        let (major, rest) = part.split_once('.')?;
        let minor = rest.split('.').next()?;
        Some((major.parse().ok()?, minor.parse().ok()?))
    })
}

fn sanitized_shader_profile(value: &str) -> &'static str {
    let Some((major, minor)) = parse_version_pair(value) else {
        return "unparsed";
    };
    let first_digit = value.find(|character: char| character.is_ascii_digit());
    let is_embedded = first_digit.is_some_and(|index| value[..index].contains(" ES "));
    if is_embedded {
        if major >= 3 {
            "es300"
        } else {
            "es100"
        }
    } else if major > 1 || (major == 1 && minor >= 40) {
        "gl140"
    } else {
        "gl120"
    }
}

fn create_rgba_texture(gl: &glow::Context, rgba: [u8; 4]) -> Result<glow::Texture, &'static str> {
    // SAFETY: the child owns the current context and this texture handle.
    let texture = unsafe { gl.create_texture().map_err(|_| "create sample texture")? };
    // SAFETY: upload one synthetic RGBA8 texel and set complete sampling parameters.
    unsafe {
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::NEAREST as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::NEAREST as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            1,
            1,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&rgba)),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
    Ok(texture)
}

fn tile_primitive(
    stimulus: TileStimulus,
    white_id: egui::TextureId,
    fractional_id: egui::TextureId,
) -> egui::ClippedPrimitive {
    let (texture_id, left, right) = match stimulus {
        TileStimulus::ForwardGradient => (white_id, 127, 128),
        TileStimulus::ReverseGradient => (white_id, 128, 127),
        TileStimulus::FractionalTexture => (fractional_id, 128, 128),
    };
    let rect = Rect::from_min_max(
        Pos2::new(TILE_X as f32, 0.0),
        Pos2::new(TILE_X as f32 + TILE_WIDTH, TILE_HEIGHT),
    );
    let left_color = Color32::from_rgba_premultiplied(left, left, left, 255);
    let right_color = Color32::from_rgba_premultiplied(right, right, right, 255);
    let colors = [left_color, right_color, left_color, right_color];
    clipped_quad(rect, texture_id, colors)
}

fn pipeline_primitives(white_id: egui::TextureId) -> Vec<egui::ClippedPrimitive> {
    let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(WIDTH as f32, HEIGHT as f32));
    let base = clipped_quad(
        full,
        white_id,
        [
            Color32::from_rgb(32, 40, 48),
            Color32::from_rgb(160, 136, 112),
            Color32::from_rgb(64, 88, 64),
            Color32::from_rgb(192, 184, 128),
        ],
    );
    let overlay_rect = Rect::from_min_max(Pos2::new(8.0, 0.0), Pos2::new(16.0, 4.0));
    let overlay_color = Color32::from_rgba_premultiplied(64, 32, 32, 128);
    let overlay = clipped_quad(overlay_rect, white_id, [overlay_color; 4]);
    vec![base, overlay]
}

fn transparent_alpha_primitive(white_id: egui::TextureId) -> egui::ClippedPrimitive {
    let rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(4.0, 4.0));
    let color = Color32::from_rgba_premultiplied(64, 32, 16, 128);
    clipped_quad(rect, white_id, [color; 4])
}

fn clipped_quad(
    rect: Rect,
    texture_id: egui::TextureId,
    colors: [Color32; 4],
) -> egui::ClippedPrimitive {
    let top_left = rect.left_top();
    let top_right = rect.right_top();
    let bottom_left = rect.left_bottom();
    let bottom_right = rect.right_bottom();
    let uv = Pos2::new(0.5, 0.5);
    let mesh = egui::epaint::Mesh {
        indices: vec![0, 1, 2, 1, 3, 2],
        vertices: vec![
            egui::epaint::Vertex {
                pos: top_left,
                color: colors[0],
                uv,
            },
            egui::epaint::Vertex {
                pos: top_right,
                color: colors[1],
                uv,
            },
            egui::epaint::Vertex {
                pos: bottom_left,
                color: colors[2],
                uv,
            },
            egui::epaint::Vertex {
                pos: bottom_right,
                color: colors[3],
                uv,
            },
        ],
        texture_id,
    };
    egui::ClippedPrimitive {
        clip_rect: rect,
        primitive: egui::epaint::Primitive::Mesh(mesh),
    }
}

fn render_primitives(
    painter: &mut Painter,
    framebuffer: &OwnedFramebuffer,
    primitives: Vec<egui::ClippedPrimitive>,
) -> egui::ColorImage {
    framebuffer.bind();
    painter.clear([WIDTH, HEIGHT], [0.0, 0.0, 0.0, 0.0]);
    painter.paint_and_update_textures(
        [WIDTH, HEIGHT],
        1.0,
        &primitives,
        &mut egui::TexturesDelta::default(),
    );
    painter.read_screen_rgba([WIDTH, HEIGHT])
}

fn image_pixel(image: &egui::ColorImage, x: u32, y: u32) -> [u8; 4] {
    let color = image.pixels[(y * image.size[0] as u32 + x) as usize];
    [color.r(), color.g(), color.b(), color.a()]
}

fn assert_tile(image: &egui::ColorImage, stimulus: TileStimulus, dithering: bool) {
    let x0 = TILE_X;
    let expected = reference_tile(stimulus, dithering);
    for (row, expected_row) in expected.iter().enumerate() {
        for (column, byte) in expected_row.iter().enumerate() {
            assert_eq!(
                image_pixel(image, x0 + column as u32, row as u32),
                [*byte, *byte, *byte, 255],
                "actual painter tile golden mismatch"
            );
        }
    }
}

fn assert_pixel_close(image: &egui::ColorImage, x: u32, y: u32, expected: [u8; 4], tolerance: u8) {
    let actual = image_pixel(image, x, y);
    for channel in 0..4 {
        assert!(
            actual[channel].abs_diff(expected[channel]) <= tolerance,
            "actual painter pipeline pixel mismatch"
        );
    }
}
