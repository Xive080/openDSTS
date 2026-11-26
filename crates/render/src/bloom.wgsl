// Postproceso HDR: umbral suave + cadena de mips (dual filtering) + composición con tonemap filmic y gradación.
struct P {
    // x umbral, y rodilla, z intensidad del bloom, w 1 = filmic / 0 = recorte
    a: vec4<f32>,
    // x saturación, y contraste, z escala de la subida, w sin usar
    b: vec4<f32>,
    tint: vec4<f32>,
    // 1 / tamaño de la textura fuente
    texel: vec4<f32>,
};
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var scene: texture_2d<f32>;

struct O { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex
fn vs(@builtin(vertex_index) i: u32) -> O {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: O;
    o.pos = vec4<f32>(q * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(q.x, 1.0 - q.y);
    return o;
}

fn tap(uv: vec2<f32>, dx: f32, dy: f32) -> vec3<f32> {
    return textureSampleLevel(src, samp, uv + vec2<f32>(dx, dy) * p.texel.xy, 0.0).rgb;
}
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }

// Umbral con rodilla suave sobre el máximo de los canales.
fn thresh(c: vec3<f32>) -> vec3<f32> {
    let br = max(c.r, max(c.g, c.b));
    let knee = max(p.a.y, 1e-4);
    let s = clamp(br - p.a.x + knee, 0.0, 2.0 * knee);
    let soft = s * s / (4.0 * knee);
    let k = max(soft, br - p.a.x) / max(br, 1e-4);
    return c * max(k, 0.0);
}

// 13 taps (Call of Duty: Advanced Warfare). Con `pre` aplica umbral y promedio de Karis (sin luciérnagas).
fn down13(uv: vec2<f32>, pre: bool) -> vec3<f32> {
    var a = tap(uv, -2.0, -2.0); var b = tap(uv, 0.0, -2.0); var c = tap(uv, 2.0, -2.0);
    var d = tap(uv, -2.0, 0.0);  var e = tap(uv, 0.0, 0.0);  var f = tap(uv, 2.0, 0.0);
    var g = tap(uv, -2.0, 2.0);  var h = tap(uv, 0.0, 2.0);  var i = tap(uv, 2.0, 2.0);
    var j = tap(uv, -1.0, -1.0); var k = tap(uv, 1.0, -1.0); var l = tap(uv, -1.0, 1.0); var m = tap(uv, 1.0, 1.0);
    if (pre) {
        a = thresh(a); b = thresh(b); c = thresh(c); d = thresh(d); e = thresh(e); f = thresh(f);
        g = thresh(g); h = thresh(h); i = thresh(i); j = thresh(j); k = thresh(k); l = thresh(l); m = thresh(m);
        let g0 = (a + b + d + e) * 0.25; let g1 = (b + c + e + f) * 0.25; let g2 = (d + e + g + h) * 0.25;
        let g3 = (e + f + h + i) * 0.25; let g4 = (j + k + l + m) * 0.25;
        let w0 = 0.125 / (1.0 + luma(g0)); let w1 = 0.125 / (1.0 + luma(g1)); let w2 = 0.125 / (1.0 + luma(g2));
        let w3 = 0.125 / (1.0 + luma(g3)); let w4 = 0.5 / (1.0 + luma(g4));
        return (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / (w0 + w1 + w2 + w3 + w4);
    }
    return (a + c + g + i) * 0.03125 + (b + d + f + h) * 0.0625 + e * 0.125 + (j + k + l + m) * 0.125;
}

@fragment
fn fs_prefilter(o: O) -> @location(0) vec4<f32> { return vec4<f32>(down13(o.uv, true), 1.0); }
@fragment
fn fs_down(o: O) -> @location(0) vec4<f32> { return vec4<f32>(down13(o.uv, false), 1.0); }

// Subida: filtro de tienda 3x3, se suma (mezcla aditiva) sobre el nivel superior.
@fragment
fn fs_up(o: O) -> @location(0) vec4<f32> {
    let uv = o.uv;
    var s = tap(uv, -1.0, -1.0) + tap(uv, 1.0, -1.0) + tap(uv, -1.0, 1.0) + tap(uv, 1.0, 1.0);
    s += (tap(uv, 0.0, -1.0) + tap(uv, -1.0, 0.0) + tap(uv, 1.0, 0.0) + tap(uv, 0.0, 1.0)) * 2.0;
    s += tap(uv, 0.0, 0.0) * 4.0;
    return vec4<f32>(s * (1.0 / 16.0) * p.b.z, 1.0);
}

fn filmic(x: vec3<f32>) -> vec3<f32> {
    let v = max(x, vec3<f32>(0.0));
    return clamp((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_composite(o: O) -> @location(0) vec4<f32> {
    let hdr = textureSampleLevel(scene, samp, o.uv, 0.0).rgb;
    let bl = textureSampleLevel(src, samp, o.uv, 0.0).rgb;
    var c = hdr + bl * p.a.z;
    if (p.a.w > 0.5) { c = filmic(c); } else { c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)); }
    // gradación (en espacio de pantalla): saturación, contraste alrededor del gris medio, tinte
    let l = luma(c);
    c = mix(vec3<f32>(l), c, p.b.x);
    c = (c - vec3<f32>(0.5)) * p.b.y + vec3<f32>(0.5);
    c = c * p.tint.rgb;
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
