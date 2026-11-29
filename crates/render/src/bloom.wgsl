// Postproceso HDR: umbral suave + cadena de mips (dual filtering) + composición con tonemap filmic y gradación.
struct P {
    // x umbral, y rodilla, z intensidad del bloom, w 1 = filmic / 0 = recorte
    a: vec4<f32>,
    // x saturación, y contraste, z escala de la subida, w 1 = multiplicar por el AO

    b: vec4<f32>,
    // rgb tinte, w 1 = tonemap filmic calibrado + gradación de la foto
    tint: vec4<f32>,
    // 1 / tamaño de la textura fuente
    texel: vec4<f32>,
};
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var scene: texture_2d<f32>;
@group(0) @binding(4) var aotex: texture_2d<f32>;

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

// ---- tonemap filmic calibrado + gradación (calidad 8). Curva ACES-fit aplicada a la luminancia (conserva el tono y la
// saturación) mezclada con la curva por canal (rolloff a blanco en las luces); toe suave para sombras limpias.
fn filmic_cal(c: vec3<f32>) -> vec3<f32> {
    let l = max(luma(c), 1e-5);
    let lt = filmic(vec3<f32>(l)).x;
    var keep = c * (lt / l);
    let m = max(keep.r, max(keep.g, keep.b));
    if (m > 1.0) { keep = mix(keep / m, vec3<f32>(lt), clamp((m - 1.0) * 0.6, 0.0, 1.0)); }
    return clamp(mix(filmic(c), keep, 0.55), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn rgb2hsv(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let d = mx - mn;
    var h = 0.0;
    if (d > 1e-5) {
        if (mx == c.r) { h = ((c.g - c.b) / d) / 6.0; }
        else if (mx == c.g) { h = (2.0 + (c.b - c.r) / d) / 6.0; }
        else { h = (4.0 + (c.r - c.g) / d) / 6.0; }
        h = fract(h);
    }
    return vec3<f32>(h, select(0.0, d / mx, mx > 1e-5), mx);
}
fn hsv2rgb(c: vec3<f32>) -> vec3<f32> {
    let k = vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0);
    let p = abs(fract(vec3<f32>(c.x) + k) * 6.0 - vec3<f32>(3.0));
    return c.z * mix(vec3<f32>(1.0), clamp(p - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}
// Paleta de la foto: hierba oliva apagada (verde -> amarillo, menos saturado, algo más claro/seco) y agua azul petróleo
// (azul -> verdeazulado, más oscuro). Ajustado midiendo medias de clase foto vs. motor (ver informe).
const GAIN: vec3<f32> = vec3<f32>(0.89, 0.865, 0.745);
const LIFT: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
// multiplicadores (espacio de pantalla) aplicados solo a los tonos verdes / azul-cian
const GR_TINT: vec3<f32> = vec3<f32>(0.92, 0.94, 0.85);
const WA_TINT: vec3<f32> = vec3<f32>(0.70, 0.865, 0.90);
fn grade_photo(lin: vec3<f32>) -> vec3<f32> {
    var g = pow(max(lin, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    let s0 = rgb2hsv(clamp(g, vec3<f32>(0.0), vec3<f32>(1.0))).y;
    g = g * mix(vec3<f32>(0.90, 0.88, 0.90), GAIN, smoothstep(0.04, 0.22, s0)) + LIFT * (1.0 - g);
    let h = rgb2hsv(clamp(g, vec3<f32>(0.0), vec3<f32>(1.0)));
    let wg = smoothstep(0.14, 0.20, h.x) * (1.0 - smoothstep(0.38, 0.46, h.x)) * smoothstep(0.05, 0.25, h.y);
    let wb = smoothstep(0.46, 0.52, h.x) * (1.0 - smoothstep(0.66, 0.74, h.x)) * smoothstep(0.05, 0.25, h.y);
    g = g * mix(vec3<f32>(1.0), GR_TINT, wg) * mix(vec3<f32>(1.0), WA_TINT, wb);
    // saturación por tonos (medida contra la foto): marrones/naranjas (roca, casa, tierra) y verdes oscuros (copas) un poco más
    // vivos; el agua menos saturada y algo más clara
    let lg = dot(g, vec3<f32>(0.2126, 0.7152, 0.0722));
    let warm = (1.0 - smoothstep(0.08, 0.14, h.x)) * smoothstep(0.08, 0.25, h.y);
    let dark_green = wg * (1.0 - smoothstep(0.22, 0.42, lg));
    let k = 1.0 - 0.34 * warm * smoothstep(0.38, 0.62, h.y) + 0.0 * dark_green - 0.12 * wb;
    let bright_green = wg * smoothstep(0.30, 0.48, lg);   // hierba abierta (clara), no copas
    g = mix(vec3<f32>(lg), g, k) * (1.0 + 0.24 * wb) * mix(vec3<f32>(1.0), vec3<f32>(1.04, 1.03, 0.99), bright_green);
    return pow(max(g, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// AgX (Sobotka; aproximación polinómica de Wrensch): alternativa al filmic, activada con el bit 8192
const AGX_IN = mat3x3<f32>(vec3<f32>(0.842479062253094, 0.0423282422610123, 0.0423756549057051), vec3<f32>(0.0784335999999992, 0.878468636469772, 0.0784336), vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104));
const AGX_OUT = mat3x3<f32>(vec3<f32>(1.19687900512017, -0.0528968517574562, -0.0529716355144438), vec3<f32>(-0.0980208811401368, 1.15190312990417, -0.0980434501171241), vec3<f32>(-0.0990297440797205, -0.0989611768448433, 1.15107367264116));
fn agx_curve(x: vec3<f32>) -> vec3<f32> {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}
fn agx(c0: vec3<f32>) -> vec3<f32> {
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    var c = AGX_IN * max(c0, vec3<f32>(1e-6));
    c = clamp(log2(c), vec3<f32>(min_ev), vec3<f32>(max_ev));
    c = (c - vec3<f32>(min_ev)) / (max_ev - min_ev);
    c = AGX_OUT * agx_curve(c);
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
}

@fragment
fn fs_composite(o: O) -> @location(0) vec4<f32> {
    var hdr = textureSampleLevel(scene, samp, o.uv, 0.0).rgb;
    if (p.b.w > 0.5) { hdr = hdr * textureSampleLevel(aotex, samp, o.uv, 0.0).r; }
    let bl = textureSampleLevel(src, samp, o.uv, 0.0).rgb;
    var c = hdr + bl * p.a.z;
    let grade = p.tint.w > 0.5;
    if (p.a.w > 0.5) {
        if (p.texel.w > 0.5) { c = agx(c * 1.15); } else if (grade) { c = filmic_cal(c); } else { c = filmic(c); }
    } else { c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)); }
    if (grade) { c = grade_photo(c); }
    // gradación (en espacio de pantalla): saturación, contraste alrededor del gris medio, tinte
    let l = luma(c);
    c = mix(vec3<f32>(l), c, p.b.x);
    c = (c - vec3<f32>(0.5)) * p.b.y + vec3<f32>(0.5);
    c = c * p.tint.rgb;
    if (grade) {
        // negros más profundos en las sombras: punto negro + curva de pie (solo afecta a lo oscuro)
        let bp = 0.015;
        c = max(c - vec3<f32>(bp), vec3<f32>(0.0)) / (1.0 - bp);
        let lw = 1.0 - smoothstep(0.0, 0.45, luma(c));
        c = mix(c, pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.22)), lw);
    }
    if (p.texel.z > 0.5) {
        // viñeteado leve y dithering triangular (evita bandas en degradados oscuros)
        let q = o.uv * 2.0 - vec2<f32>(1.0);
        let vg = 1.0 - 0.16 * smoothstep(0.35, 1.45, dot(q * vec2<f32>(0.9, 1.0), q * vec2<f32>(0.9, 1.0)));
        c = c * vg;
        let px = o.pos.xy;
        let n1 = fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
        let n2 = fract(52.9829189 * fract(dot(px + vec2<f32>(17.0, 31.0), vec2<f32>(0.06711056, 0.00583715))));
        c = c + vec3<f32>((n1 + n2 - 1.0) * (1.0 / 255.0) * 0.5);
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
