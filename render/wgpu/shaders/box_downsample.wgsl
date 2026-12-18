/// Averages each `factor`×`factor` block of texels of the input into one output pixel.
/// NOTE: `const factor` is prepended to this before compilation.
///
/// The sum is done on integer 8-bit values and rounded once (half up), so the result is
/// exact and doesn't depend on the GPU's filtering or float-to-unorm rounding.

@group(0) @binding(0) var texture: texture_2d<f32>;

@vertex
fn main_vertex(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    // Fullscreen triangle, as in `copy.wgsl`.
    let uv = vec2<f32>(
        f32((vertex_index << 1u) & 2u),
        f32(vertex_index & 2u)
    );
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn main_fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let origin = vec2<u32>(position.xy) * factor;
    var sum = vec4<u32>(0u);
    for (var y = 0u; y < factor; y += 1u) {
        for (var x = 0u; x < factor; x += 1u) {
            let texel = textureLoad(texture, origin + vec2<u32>(x, y), 0);
            sum += vec4<u32>(round(texel * 255.0));
        }
    }
    let count = factor * factor;
    return vec4<f32>((sum + vec4<u32>(count / 2u)) / count) / 255.0;
}
