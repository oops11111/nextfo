#ifdef GL_ES
    // To avoid weird distortion issues when rendering text etc, we want highp if possible.
    // But apparently some devices don't support it, so we have to check first.
    #if defined(GL_FRAGMENT_PRECISION_HIGH) && GL_FRAGMENT_PRECISION_HIGH == 1
        precision highp float;
    #else
        precision mediump float;
    #endif
#endif

uniform sampler2D u_sampler;

#if NEW_SHADER_INTERFACE
    in vec4 v_rgba_in_gamma;
    in vec2 v_tc;
    out vec4 f_color;
    // a dirty hack applied to support webGL2
    #define gl_FragColor f_color
    #define texture2D texture
#else
    varying vec4 v_rgba_in_gamma;
    varying vec2 v_tc;
#endif

/*
 * Copyright 2026 Nextfo contributors.
 * SPDX-License-Identifier: Apache-2.0
 * Nextfo-authored ordered-threshold dither for the local egui_glow override.
 */
const vec4 ORDERED_DITHER_RANKS = vec4(0.0, 2.0, 3.0, 1.0);
const float ORDERED_DITHER_LEVELS = 256.0;

vec3 ordered_dither(vec3 rgb, vec2 frag_coord, float levels, float alpha) {
    vec2 cell = mod(floor(frag_coord), vec2(2.0));
    float rank = cell.y < 1.0
        ? (cell.x < 1.0 ? ORDERED_DITHER_RANKS.x : ORDERED_DITHER_RANKS.y)
        : (cell.x < 1.0 ? ORDERED_DITHER_RANKS.z : ORDERED_DITHER_RANKS.w);
    float offset = ((rank + 0.5) / 4.0 - 0.5) / (levels - 1.0);
    // rgb is premultiplied by alpha: scale the offset by alpha so a
    // transparent pixel is left exactly transparent and the
    // premultiplied invariant (rgb <= alpha) is preserved (U-8).
    return rgb + vec3(offset * alpha);
}
void main() {
    vec4 texture_in_gamma = texture2D(u_sampler, v_tc);

    // We multiply the colors in gamma space, because that's the only way to get text to look right.
    vec4 frag_color_gamma = v_rgba_in_gamma * texture_in_gamma;

    // Dither the float color down to eight bits to reduce banding.
    // This step is optional for egui backends.
#if DITHERING
    frag_color_gamma.rgb = ordered_dither(frag_color_gamma.rgb, gl_FragCoord.xy, ORDERED_DITHER_LEVELS, frag_color_gamma.a);
#endif
    gl_FragColor = frag_color_gamma;
}
