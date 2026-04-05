#import bevy_sprite::{
    mesh2d_vertex_output::VertexOutput,
    mesh2d_view_bindings::globals,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var nebula_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var nebula_sampler: sampler;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    let t = globals.time;

    // Multi-frequency wave distortion
    let uv = mesh.uv;
    let distorted = vec2<f32>(
        uv.x + sin(uv.y * 10.0 + t * 1.2) * 0.012
             + sin(uv.y * 25.0 - t * 0.8) * 0.005,
        uv.y + cos(uv.x * 8.0  + t * 0.9) * 0.010
             + cos(uv.x * 20.0 + t * 1.5) * 0.004,
    );

    let color = textureSample(nebula_texture, nebula_sampler, distorted);
    return vec4<f32>(color.rgb, color.a * 0.35);
}
