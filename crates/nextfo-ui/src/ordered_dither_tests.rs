const FRAGMENT_SHADER: &str =
    include_str!("../../../vendor/egui_glow-0.37.0/src/shader/fragment.glsl");
const PAINTER_SOURCE: &str = include_str!("../../../vendor/egui_glow-0.37.0/src/painter.rs");

const EXPECTED_RANKS: [f32; 4] = [0.0, 2.0, 3.0, 1.0];
const EXPECTED_OFFSETS_ROW_MAJOR: [f32; 4] =
    [-0.375 / 255.0, 0.125 / 255.0, 0.375 / 255.0, -0.125 / 255.0];

fn compact(source: &str) -> String {
    source
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn shader_rank_values() -> Vec<f32> {
    let declaration = FRAGMENT_SHADER
        .lines()
        .find(|line| line.contains("const vec4 ORDERED_DITHER_RANKS"))
        .expect("the production shader must declare the ordered tile");
    let values = declaration
        .split_once("vec4(")
        .and_then(|(_, tail)| tail.split_once(')'))
        .map(|(values, _)| values)
        .expect("the production rank declaration must be a vec4 initializer");
    values
        .split(',')
        .map(|value| value.trim().parse::<f32>().expect("rank is numeric"))
        .collect()
}

fn shader_levels() -> f32 {
    let declaration = FRAGMENT_SHADER
        .lines()
        .find(|line| line.contains("const float ORDERED_DITHER_LEVELS"))
        .expect("the production shader must declare the color level count");
    declaration
        .split_once('=')
        .and_then(|(_, value)| value.split(';').next())
        .map(str::trim)
        .expect("the level declaration must have an initializer")
        .parse::<f32>()
        .expect("level count is numeric")
}

fn cpu_rank(gl_frag_coord: [f32; 2]) -> usize {
    let cell_x = gl_frag_coord[0].floor().rem_euclid(2.0) as usize;
    let cell_y = gl_frag_coord[1].floor().rem_euclid(2.0) as usize;
    match (cell_x, cell_y) {
        (0, 0) => 0,
        (1, 0) => 1,
        (0, 1) => 2,
        (1, 1) => 3,
        _ => unreachable!("modulo two produces only tile coordinates zero or one"),
    }
}

fn cpu_offset(gl_frag_coord: [f32; 2]) -> f32 {
    let rank = EXPECTED_RANKS[cpu_rank(gl_frag_coord)];
    ((rank + 0.5) / 4.0 - 0.5) / (256.0 - 1.0)
}

#[test]
fn production_shader_wires_the_expected_tile_formula_and_rgb_call() {
    assert!(PAINTER_SOURCE.contains("include_str!(\"shader/fragment.glsl\")"));
    assert!(PAINTER_SOURCE.contains("FRAG_SRC"));
    assert_eq!(shader_rank_values(), EXPECTED_RANKS);
    assert_eq!(shader_levels(), 256.0);

    let shader = compact(FRAGMENT_SHADER);
    assert!(shader.contains("vec2cell=mod(floor(frag_coord),vec2(2.0));"));
    assert!(shader.contains(
        "floatrank=cell.y<1.0?(cell.x<1.0?ORDERED_DITHER_RANKS.x:ORDERED_DITHER_RANKS.y):(cell.x<1.0?ORDERED_DITHER_RANKS.z:ORDERED_DITHER_RANKS.w);"
    ));
    assert!(shader.contains("floatoffset=((rank+0.5)/4.0-0.5)/(levels-1.0);"));
    assert!(shader.contains("returnrgb+vec3(offset*alpha);"));

    let enabled_block = FRAGMENT_SHADER
        .split_once("#if DITHERING")
        .and_then(|(_, tail)| tail.split_once("#endif"))
        .map(|(block, _)| compact(block))
        .expect("the production RGB update must remain behind DITHERING");
    assert!(enabled_block.contains(
        "frag_color_gamma.rgb=ordered_dither(frag_color_gamma.rgb,gl_FragCoord.xy,ORDERED_DITHER_LEVELS,frag_color_gamma.a);"
    ));
    assert!(FRAGMENT_SHADER.contains("gl_FragColor = frag_color_gamma;"));
    assert!(FRAGMENT_SHADER.contains("#endif\n    gl_FragColor = frag_color_gamma;"));
    assert!(!shader.contains("frag_color_gamma.a="));
}

#[test]
fn golden_offsets_are_centered_and_below_half_an_eight_bit_step() {
    let coordinates = [[0.5, 0.5], [1.5, 0.5], [0.5, 1.5], [1.5, 1.5]];
    let actual: Vec<f32> = coordinates.into_iter().map(cpu_offset).collect();
    for (actual, expected) in actual.iter().zip(EXPECTED_OFFSETS_ROW_MAJOR) {
        assert!((actual - expected).abs() < 1.0e-9);
        assert!(actual.abs() <= 0.5 / 255.0);
    }
    assert!(actual.iter().sum::<f32>().abs() < 1.0e-9);
}

#[test]
fn each_threshold_occurs_once_and_repeats_every_two_pixels() {
    let mut ranks = Vec::new();
    for y in 0..2 {
        for x in 0..2 {
            let coord = [x as f32 + 0.5, y as f32 + 0.5];
            ranks.push(EXPECTED_RANKS[cpu_rank(coord)]);
            assert_eq!(cpu_offset(coord), cpu_offset([coord[0] + 2.0, coord[1]]));
            assert_eq!(cpu_offset(coord), cpu_offset([coord[0], coord[1] + 2.0]));
        }
    }
    ranks.sort_by(f32::total_cmp);
    assert_eq!(ranks, vec![0.0, 1.0, 2.0, 3.0]);
}

#[test]
fn f32_pixel_centers_cover_signed_and_large_exact_coordinates() {
    let limit = 8_388_608.0_f32;
    let coords = [
        -8_388_607.5_f32,
        -8_388_606.5,
        -3.5,
        -2.5,
        -1.5,
        -0.5,
        0.5,
        1.5,
        2.5,
        3.5,
        8_388_604.5,
        8_388_605.5,
    ];
    for x in coords {
        assert!(x.is_finite() && x.abs() < limit);
        assert!((x + 2.0).abs() < limit);
        assert_eq!(cpu_offset([x, 0.5]), cpu_offset([x + 2.0, 0.5]));
        assert_eq!(cpu_offset([x, 0.5]), cpu_offset([x, 2.5]));
    }
}
