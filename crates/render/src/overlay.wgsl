// Superposicion 2D: cuadrados con instancias (rectangulos y glifos de un atlas bitmap).
struct Screen { size: vec4<f32> };
@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,   // x, y, ancho, alto en pixeles (origen arriba a la izquierda)
    @location(1) uv: vec4<f32>,     // u0, v0, u1, v1
    @location(2) color: vec4<f32>,  // lineal, alfa recta
};
struct VOut {
    @builtin(position) p: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex fn vs(i: VIn) -> VOut {
    let c = vec2<f32>(f32(i.vi & 1u), f32((i.vi >> 1u) & 1u)); // tira de 4 vertices
    let px = i.rect.xy + c * i.rect.zw;
    var o: VOut;
    o.p = vec4<f32>(px.x / screen.size.x * 2.0 - 1.0, 1.0 - px.y / screen.size.y * 2.0, 0.0, 1.0);
    o.uv = mix(i.uv.xy, i.uv.zw, c);
    o.color = i.color;
    return o;
}

@fragment fn fs(o: VOut) -> @location(0) vec4<f32> {
    let a = textureSample(atlas, samp, o.uv).a;
    return vec4<f32>(o.color.rgb, o.color.a * a);
}
