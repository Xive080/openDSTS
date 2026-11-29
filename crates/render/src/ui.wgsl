// Pasada de interfaz: cuadrados instanciados. Modo 0 = textura del atlas (glifos, iconos, nueve-cortes);
// modo 1 = rectangulo redondeado con borde por campo de distancia (sin textura).
struct Screen { size: vec4<f32> };
@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border: vec4<f32>,
    @location(4) params: vec4<f32>, // radio, grosor de borde, modo, -
};
struct VOut {
    @builtin(position) p: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) border: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) local: vec2<f32>,
    @location(5) half: vec2<f32>,
};

@vertex fn vs(i: VIn) -> VOut {
    let c = vec2<f32>(f32(i.vi & 1u), f32((i.vi >> 1u) & 1u));
    let px = i.rect.xy + c * i.rect.zw;
    var o: VOut;
    o.p = vec4<f32>(px.x / screen.size.x * 2.0 - 1.0, 1.0 - px.y / screen.size.y * 2.0, 0.0, 1.0);
    o.uv = mix(i.uv.xy, i.uv.zw, c);
    o.color = i.color;
    o.border = i.border;
    o.params = i.params;
    o.half = i.rect.zw * 0.5;
    o.local = (c - vec2<f32>(0.5)) * i.rect.zw;
    return o;
}

fn sd_box(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - h + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment fn fs(o: VOut) -> @location(0) vec4<f32> {
    if (o.params.z < 0.5) {
        return o.color * textureSample(atlas, samp, o.uv);
    }
    let r = min(o.params.x, min(o.half.x, o.half.y));
    let d = sd_box(o.local, o.half, r);
    let outer = 1.0 - smoothstep(-0.5, 0.5, d);
    let inner = select(1.0, 1.0 - smoothstep(-0.5, 0.5, d + o.params.y), o.params.y > 0.0);
    let col = mix(o.border, o.color, inner);
    return vec4<f32>(col.rgb, col.a * outer);
}
