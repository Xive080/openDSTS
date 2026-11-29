// Shader único del motor (WGSL). Etapas activables por `g.flags.x` (ver `lighting::Stages`):
//   F_PBR     mapa de normales (tangente del vértice), `_RM` (R = rugosidad, G = metal), emisivo, GGX.
//   F_LIGHT   sol HDR + relleno azul + ambiente hemisférico (si no: hemisferio y sol planos antiguos).
//   F_IBL     reflexión del cubemap Env del material.
//   F_SHADOW  sombras en cascada del sol con PCF.
//   F_FOG     niebla exponencial de distancia + altura (si no: niebla suavizada antigua).
//   F_SKY     cielo degradado (entrada fs_sky).
//   F_TONE    exposición + tonemapping filmic.
// Sin ninguna bandera el resultado es idéntico a la versión antigua (albedo x luz plana).

const F_PBR: u32 = 1u;
const F_LIGHT: u32 = 2u;
const F_IBL: u32 = 4u;
const F_SHADOW: u32 = 8u;
const F_FOG: u32 = 16u;
const F_SKY: u32 = 32u;
const F_TONE: u32 = 64u;
const PI: f32 = 3.14159265;
// bits de calidad (flags.z), activados por la directiva `look` del .dmap o `--quality`
const Q_AO: u32 = 1u;
const Q_IBL: u32 = 2u;
const Q_SOFT: u32 = 4u;
const Q_GRADE: u32 = 8u;
const Q_PBR: u32 = 32u;
const Q_PCSS: u32 = 64u;
const Q_FOLIAGE: u32 = 256u;
const Q_WATER: u32 = 512u;
const Q_FOG: u32 = 1024u;
const Q_CONTACT: u32 = 4096u;
const Q_MATTE: u32 = 16384u;
const Q_GRASS_DETAIL: u32 = 32768u;
const Q_SSR: u32 = 65536u;
// Canal verde del mapa de normales: apunta hacia +v (convención D3D), la misma dirección que la bitangente
// cross(N,T)*w de los vértices del juego (verificado, ver informe). +1 = tal cual; -1 invertiría el relieve.
const NORMAL_Y: f32 = 1.0;

struct Globals {
    viewproj: mat4x4<f32>,
    inv_viewproj: mat4x4<f32>,
    casc_vp: array<mat4x4<f32>, 3>,
    // límites de vista (m) de las cascadas 0,1,2 en xyz; w = bias de profundidad
    casc_split: vec4<f32>,
    // tamaño de texel en el mundo de cada cascada (xyz)
    casc_texel: vec4<f32>,
    // dirección HACIA el sol (xyz) e intensidad relativa (w)
    light_dir: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    eye: vec4<f32>,
    // rgb niebla; w = densidad de niebla de altura
    fog: vec4<f32>,
    // inicio, fin, caída con la altura, base de la niebla de altura
    fogp: vec4<f32>,
    // rgb color del sol HDR; w exposición
    sun_color: vec4<f32>,
    // xyz dirección HACIA la luz de relleno; w fuerza de IBL
    fill_dir: vec4<f32>,
    fill_color: vec4<f32>,
    amb_sky: vec4<f32>,
    amb_ground: vec4<f32>,
    sky_h: vec4<f32>,
    sky_z: vec4<f32>,
    // x: etapas (F_*); y: bit 0 = salida HDR (sin tonemap, para el postproceso)
    flags: vec4<u32>,
    // luces: x cantidad, y tiles en X, z lado del tile (px), w 1 = lista por tile / 0 = lista global
    light_info: vec4<u32>,
    // calidad (`look`): armónicos esféricos (L2) del cielo ya cosenizados (radiancia media, HDR previa a exposición)
    sh: array<vec4<f32>, 9>,
    // x: radio de la sombra suave (texels), y: ganancia del especular del cielo, z/w: sin usar
    qp: vec4<f32>,
};
// Luz puntual o foco (ver `lights.rs`)
struct Light {
    // xyz posición, w radio
    pos_r: vec4<f32>,
    // rgb color * intensidad, w = 1 si es foco
    color: vec4<f32>,
    // xyz dirección del foco, w coseno exterior
    dir_cos: vec4<f32>,
    // x = 1 / (cos interior - cos exterior)
    extra: vec4<f32>,
};
struct Material {
    color: vec4<f32>,
    // x: umbral de alpha-test (0 = desactivado), y: modo terreno, z: sin iluminación (cielo), w: material glTF
    params: vec4<f32>,
    // x: especular, y: reflexión de entorno, z: intensidad emisiva
    pbr: vec4<f32>,
    // rgb color emisivo
    emissive: vec4<f32>,
    // x: hay normal, y: hay _RM, z: hay entorno, w: hay emisivo
    has: vec4<f32>,
    // solo glTF (params.w = 1): x rugosidad, y metal (factores), z escala del mapa de normales
    mr: vec4<f32>,
};
struct Palette { rows: array<vec4<f32>, 768>, };

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> lights: array<Light>;
@group(0) @binding(2) var<storage, read> tile_ranges: array<vec2<u32>>;
@group(0) @binding(4) var ao_tex: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> tile_idx: array<u32>;
@group(1) @binding(0) var<uniform> mat: Material;
@group(1) @binding(1) var tex: texture_2d<f32>;
@group(1) @binding(2) var samp: sampler;
@group(1) @binding(3) var tex2: texture_2d<f32>;
@group(1) @binding(4) var tex3: texture_2d<f32>;
@group(1) @binding(5) var ntex: texture_2d<f32>;
@group(1) @binding(6) var rmtex: texture_2d<f32>;
@group(1) @binding(7) var emtex: texture_2d<f32>;
@group(1) @binding(8) var envtex: texture_cube<f32>;
@group(2) @binding(0) var<uniform> pal: Palette;
@group(3) @binding(0) var shadow_tex: texture_depth_2d_array;
@group(3) @binding(1) var shadow_samp: sampler_comparison;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) bones: vec4<u32>,
    @location(4) weights: vec4<f32>,
    // tangente del vértice (xyz) y signo de la bitangente (w); ceros = sin tangente
    @location(5) tangent: vec4<f32>,
    // matriz de modelo de la instancia (3 filas fila-mayor)
    @location(6) i0: vec4<f32>,
    @location(7) i1: vec4<f32>,
    @location(8) i2: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) splat: vec4<f32>,
    @location(4) tangent: vec4<f32>,
};

// Matriz 3x4 fila-mayor i de la paleta aplicada a un punto / dirección.
fn skin_point(i: u32, p: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(dot(pal.rows[i * 3u], p), dot(pal.rows[i * 3u + 1u], p), dot(pal.rows[i * 3u + 2u], p));
}
fn skin_dir(i: u32, n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(pal.rows[i * 3u].xyz, n), dot(pal.rows[i * 3u + 1u].xyz, n), dot(pal.rows[i * 3u + 2u].xyz, n));
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0);
    var t = vec3<f32>(0.0);
    let p4 = vec4<f32>(v.pos, 1.0);
    var ws = v.weights;
    var bs = v.bones;
    if (mat.params.y > 0.5) { ws = vec4<f32>(1.0, 0.0, 0.0, 0.0); bs = vec4<u32>(0u); }
    for (var k = 0; k < 4; k++) {
        let w = ws[k];
        if (w > 0.0) {
            let b = min(bs[k], 255u);
            p += w * skin_point(b, p4);
            n += w * skin_dir(b, v.normal);
            t += w * skin_dir(b, v.tangent.xyz);
        }
    }
    // matriz de instancia (identidad si la malla lleva paleta propia)
    let ip = vec4<f32>(p, 1.0);
    p = vec3<f32>(dot(v.i0, ip), dot(v.i1, ip), dot(v.i2, ip));
    n = vec3<f32>(dot(v.i0.xyz, n), dot(v.i1.xyz, n), dot(v.i2.xyz, n));
    t = vec3<f32>(dot(v.i0.xyz, t), dot(v.i1.xyz, t), dot(v.i2.xyz, t));
    if ((g.flags.z & Q_FOLIAGE) != 0u && mat.mr.w > 1.5) {
        // viento: oscilación de baja frecuencia con fase por posición de mundo; más amplitud cuanto más alta la copa
        let origin_y = pal.rows[1].w + v.i1.w;
        let hgt = clamp((p.y - origin_y) / 6.0, 0.0, 1.0);
        let amp = 0.02 + 0.07 * hgt * hgt;
        let tt = g.qp.z;
        let ph = p.x * 0.45 + p.z * 0.35;
        p.x += amp * (sin(tt * 1.6 + ph) + 0.4 * sin(tt * 3.7 + p.z * 1.9));
        p.z += amp * (sin(tt * 1.3 + ph + 1.7) + 0.4 * sin(tt * 3.1 + p.x * 1.7));
        p.y += amp * 0.3 * sin(tt * 2.2 + ph);
    }
    var o: VsOut;
    o.wpos = p;
    o.normal = n;
    o.uv = v.uv;
    o.splat = v.weights;
    o.tangent = vec4<f32>(t, v.tangent.w);
    o.clip = g.viewproj * vec4<f32>(p, 1.0);
    if (mat.params.z > 0.5) {
        // sin iluminación (ayudas de depuración, cielo): se acerca la PROFUNDIDAD a la cámara una milésima de la
        // distancia (xy y w intactos) para que nunca empate con la geometría que perfila; sin esto el empate se
        // resolvía al azar entre envíos (3 píxeles de borde cambiaban entre fotogramas).
        let d = g.eye.xyz - p;
        // base 1e-3 y 5e-4 más por capa (mat.emissive.w, sin uso en materiales sin iluminación)
        let q = g.viewproj * vec4<f32>(p + d * (1e-3 + 5e-4 * mat.emissive.w), 1.0);
        o.clip.z = q.z / q.w * o.clip.w;
    }
    return o;
}

// ---------------------------------------------------------------- sombras

// Mapa de sombras de las cascadas: pasada de profundidad con el mismo vértice y alpha-test.
@fragment
fn fs_shadow(f: VsOut) {
    if (mat.params.x > 0.0) {
        let a = textureSample(tex, samp, f.uv).a * mat.color.a;
        if (a < mat.params.x) { discard; }
    }
}

// Visibilidad del sol (1 = iluminado) con PCF de 3x3 sobre la cascada que corresponde a la distancia de vista.
// ruido de gradiente entrelazado (Jimenez): 0..1 por píxel
fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn shadow_visibility(wpos: vec3<f32>, ng: vec3<f32>, ndl: f32, view_depth: f32, frag: vec2<f32>) -> f32 {
    var c = 0;
    if (view_depth > g.casc_split.x) { c = 1; }
    if (view_depth > g.casc_split.y) { c = 2; }
    if (view_depth > g.casc_split.z) { return 1.0; }
    let texel = g.casc_texel[c];
    // desplazamiento por la normal: más fuerte en rasante
    let slope = 1.0 - clamp(ndl, 0.0, 1.0);
    let soft = (g.flags.z & Q_SOFT) != 0u;
    let p = wpos + ng * texel * (1.5 + 2.5 * slope + select(0.0, g.qp.x * 0.6, soft));
    let ls = g.casc_vp[c] * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(ls.x * 0.5 + 0.5, 0.5 - ls.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ls.z > 1.0) { return 1.0; }
    let dref = ls.z - g.casc_split.w;
    let ts = 1.0 / f32(textureDimensions(shadow_tex).x);
    var sum = 0.0;
    if ((g.flags.z & Q_SOFT) != 0u) {
        // penumbra suave: disco de Vogel de 16 taps girado por ruido de pantalla (la comparación hardware ya filtra bilineal)
        var rad = g.qp.x * ts;
        let ang = ign(frag) * 6.2831853;
        if ((g.flags.z & Q_PCSS) != 0u) {
            // PCSS: búsqueda de oclusores -> penumbra proporcional a la distancia al oclusor (tamaño angular del sol)
            let dim = vec2<f32>(textureDimensions(shadow_tex));
            let zscale = max(abs(g.casc_vp[c][2][2]), 1e-6);
            let search = 10.0 * ts;
            var bsum = 0.0;
            var bn = 0.0;
            for (var i = 0; i < 12; i++) {
                let r = sqrt((f32(i) + 0.5) / 12.0);
                let th = f32(i) * 2.3999632 + ang;
                let suv = uv + vec2<f32>(cos(th), sin(th)) * r * search;
                let z = textureLoad(shadow_tex, vec2<i32>(clamp(suv, vec2<f32>(0.0), vec2<f32>(0.9999)) * dim), c, 0);
                if (z < dref - 0.0005) { bsum += z; bn += 1.0; }
            }
            if (bn > 0.0) {
                let dz_world = (dref - bsum / bn) / zscale;
                let pen_world = dz_world * 0.035;
                rad = clamp(pen_world / max(g.casc_texel[c], 1e-5), g.qp.x, 12.0) * ts;
            }
        }
        for (var i = 0; i < 16; i++) {
            let r = sqrt((f32(i) + 0.5) / 16.0);
            let th = f32(i) * 2.3999632 + ang;
            sum += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(cos(th), sin(th)) * r * rad, c, dref);
        }
        sum = sum / 16.0;
    } else {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                sum += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(f32(x), f32(y)) * ts, c, dref);
            }
        }
        sum = sum / 9.0;
    }
    let vis = sum;
    // desvanecer al final del alcance de la última cascada
    let fade = clamp((g.casc_split.z - view_depth) / (0.15 * g.casc_split.z), 0.0, 1.0);
    return mix(1.0, vis, fade);
}

fn hash21(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

// ---------------------------------------------------------------- BRDF

fn d_ggx(nh: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d + 1e-6);
}
fn v_smith(nl: f32, nv: f32, a: f32) -> f32 {
    let a2 = a * a;
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    return 0.5 / (gv + gl + 1e-5);
}
fn fresnel(f0: vec3<f32>, vh: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
}
// Aproximación de Karis de la integral DFG del IBL (sin textura LUT).
fn env_brdf(f0: vec3<f32>, rough: f32, nv: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}
// Términos (escala, sesgo) de la integral DFG; para la compensación de multi-dispersión.
fn env_dfg(rough: f32, nv: f32) -> vec2<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return vec2<f32>(-1.04, 1.04) * a004 + r.zw;
}
fn filmic(x: vec3<f32>) -> vec3<f32> {
    let v = max(x, vec3<f32>(0.0));
    return clamp((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Inversa de `filmic` (para llevar colores ya "de pantalla" al espacio HDR previo al tonemap).
fn inv_filmic(c: vec3<f32>) -> vec3<f32> {
    let y = clamp(c, vec3<f32>(0.0), vec3<f32>(0.995));
    let a = 2.43 * y - vec3<f32>(2.51);
    let b = 0.59 * y - vec3<f32>(0.03);
    let cc = 0.14 * y;
    return (-b - sqrt(b * b - 4.0 * a * cc)) / (2.0 * a);
}

// ---- IBL del cielo (calidad): irradiancia por armónicos esféricos y especular prefiltrado analítico
fn sh_irradiance(n: vec3<f32>) -> vec3<f32> {
    let x = n.x; let y = n.y; let z = n.z;
    var e = 0.886227 * g.sh[0].rgb - 0.247708 * g.sh[6].rgb;
    e += 0.743125 * g.sh[6].rgb * z * z + 0.429043 * g.sh[8].rgb * (x * x - y * y);
    e += 2.0 * 0.429043 * (g.sh[4].rgb * x * y + g.sh[7].rgb * x * z + g.sh[5].rgb * y * z);
    e += 2.0 * 0.511664 * (g.sh[3].rgb * x + g.sh[1].rgb * y + g.sh[2].rgb * z);
    return max(e, vec3<f32>(0.0));
}
// Radiancia del cielo en la dirección d (misma función que `lighting::sky_radiance`), HDR previa a exposición.
fn sky_ibl(d: vec3<f32>) -> vec3<f32> {
    let up = clamp(d.y, 0.0, 1.0);
    var col = mix(g.sky_h.rgb, g.sky_z.rgb, pow(up, 0.55));
    if (d.y < 0.0) { col = mix(g.sky_h.rgb, g.ground.rgb * 0.6, clamp(-d.y * 3.0, 0.0, 1.0)); }
    let c = inv_filmic(col);
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let n = (vec3<f32>(l) + (c - vec3<f32>(l)) * 0.55) * vec3<f32>(1.05, 1.0, 0.95);
    return n * g.qp.y / max(g.sun_color.w, 1e-3);
}

// Aporte de una luz puntual/foco: GGX + difuso, atenuación inverse-square con ventana de radio.
fn light_contrib(L: Light, wpos: vec3<f32>, n: vec3<f32>, v: vec3<f32>, diffuse_col: vec3<f32>, f0: vec3<f32>, alpha: f32, nv: f32, pbr: bool) -> vec3<f32> {
    let d = L.pos_r.xyz - wpos;
    let d2 = dot(d, d);
    let r = L.pos_r.w;
    if (d2 >= r * r) { return vec3<f32>(0.0); }
    let l = d * inverseSqrt(max(d2, 1e-8));
    let ndl = max(dot(n, l), 0.0);
    if (ndl <= 0.0) { return vec3<f32>(0.0); }
    let x = d2 / (r * r);
    let win = clamp(1.0 - x * x, 0.0, 1.0);
    var att = win * win / (d2 + 0.25);
    if (L.color.w > 0.5) {
        let t = clamp((dot(-l, L.dir_cos.xyz) - L.dir_cos.w) * L.extra.x, 0.0, 1.0);
        att = att * t * t * (3.0 - 2.0 * t);
    }
    if (att <= 0.0) { return vec3<f32>(0.0); }
    var spec = vec3<f32>(0.0);
    if (pbr) {
        let h = normalize(l + v);
        let a = max(alpha, 0.04);
        spec = d_ggx(max(dot(n, h), 0.0), a) * v_smith(ndl, nv, a) * fresnel(f0, max(dot(v, h), 0.0)) * PI;
    }
    return (diffuse_col + spec) * L.color.rgb * (att * ndl);
}

@fragment
fn fs_main(f: VsOut) -> @location(0) vec4<f32> {
    let fl = g.flags.x;
    var t = textureSample(tex, samp, f.uv);
    if (mat.params.y > 0.5) {
        let dirt = textureSample(tex2, samp, f.uv * 1.3);
        let sand = textureSample(tex3, samp, f.uv * 1.3);
        t = mix(t, dirt, clamp(f.splat.x, 0.0, 1.0));
        t = mix(t, vec4<f32>(sand.rgb * vec3<f32>(1.15, 0.95, 0.70), 1.0), clamp(f.splat.y, 0.0, 1.0));
        // pendientes fuertes: gris pardo (roca) sin textura propia
        let lum = dot(t.rgb, vec3<f32>(0.33, 0.33, 0.33));
        t = mix(t, vec4<f32>(vec3<f32>(lum) * vec3<f32>(0.95, 0.9, 0.85) * 0.8, 1.0), clamp(f.splat.w, 0.0, 1.0));
        t = vec4<f32>(t.rgb * f.splat.z, 1.0);
        if ((g.flags.z & Q_FOLIAGE) != 0u) {
            // variación de tono de la hierba por ruido de mundo: parches secos suaves y manchas de luminancia a dos escalas
            let n1 = vnoise(f.wpos.xz * 0.11);
            let n2 = vnoise(f.wpos.xz * 0.9 + vec2<f32>(7.0, 3.0));
            let dry = smoothstep(0.55, 0.85, n1) * (1.0 - clamp(f.splat.x + f.splat.y, 0.0, 1.0));
            t = vec4<f32>(t.rgb * mix(vec3<f32>(1.0), vec3<f32>(1.10, 1.0, 0.78), dry * 0.7) * (0.92 + 0.16 * n2), 1.0);
        }
    }
    t = t * mat.color;
    if (mat.params.x > 0.0) {
        // alpha-test suavizado: con alpha-to-coverage (pipelines opacos) el alfa de salida es la cobertura
        let aa = clamp((t.a - mat.params.x) / max(fwidth(t.a), 1e-3) + 0.5, 0.0, 1.0);
        if (aa <= 0.0) { discard; }
        t.a = aa;
    }

    // --- normal geométrica (de vértice o de cara por derivadas)
    var ng = f.normal;
    if (dot(ng, ng) < 1e-6) {
        ng = cross(dpdx(f.wpos), dpdy(f.wpos));
    }
    ng = normalize(ng);
    let v = normalize(g.eye.xyz - f.wpos);
    // doble cara: orientar hacia el observador
    var side = 1.0;
    if (dot(ng, v) < 0.0) { side = -1.0; }
    ng = ng * side;
    var n = ng;

    // --- etapa 1: mapa de normales con la tangente del vértice (o base por derivadas si no hay)
    var rough = 0.65;
    var metal = 0.0;
    var emissive = vec3<f32>(0.0);
    if ((fl & F_PBR) != 0u && mat.params.z < 0.5) {
        if (mat.has.x > 0.5) {
            var ts = textureSample(ntex, samp, f.uv).xyz * 2.0 - 1.0;
            ts.y = ts.y * NORMAL_Y;
            if (mat.params.w > 0.5) { ts = vec3<f32>(ts.xy * mat.mr.z, ts.z); }
            ts.z = max(ts.z, 0.05);
            var tv = f.tangent.xyz;
            var bv: vec3<f32>;
            if (dot(tv, tv) > 1e-8) {
                tv = normalize(tv - ng * dot(ng, tv));
                // la bitangente se construye con la normal original (antes de orientar a doble cara)
                bv = cross(ng, tv) * select(1.0, -1.0, f.tangent.w < 0.0) * side;
            } else {
                // base de tangentes por derivadas de pantalla (Schüler)
                let dp1 = dpdx(f.wpos);
                let dp2 = dpdy(f.wpos);
                let du1 = dpdx(f.uv);
                let du2 = dpdy(f.uv);
                let dp2perp = cross(dp2, ng);
                let dp1perp = cross(ng, dp1);
                var tt = dp2perp * du1.x + dp1perp * du2.x;
                var bb = dp2perp * du1.y + dp1perp * du2.y;
                let inv = inverseSqrt(max(max(dot(tt, tt), dot(bb, bb)), 1e-12));
                // el eje Y de pantalla va invertido respecto a las derivadas: se niega para que T apunte a +u y B a +v
                // (verificado contra las tangentes del vértice: coinciden con este signo)
                tv = -tt * inv;
                bv = -bb * inv;
            }
            n = normalize(tv * ts.x + bv * ts.y + ng * ts.z);
        }
        if (mat.has.y > 0.5) {
            let rm = textureSample(rmtex, samp, f.uv);
            if (mat.params.w > 0.5) {
                // glTF metallicRoughness: G = rugosidad, B = metal (x factores)
                rough = rm.g * mat.mr.x;
                metal = rm.b * mat.mr.y;
            } else {
                rough = rm.r;
                metal = rm.g;
            }
        }
        if (mat.has.w > 0.5) {
            emissive = textureSample(emtex, samp, f.uv).rgb * mat.emissive.rgb * mat.pbr.z;
        }
    }
    rough = clamp(rough, 0.05, 1.0);
    // detalle fino de hierba (grano de 1-2 cm en mundo): la textura horneada del suelo no llega a esa escala; se desvanece
    // con la huella del píxel para no parpadear a distancia
    if ((g.flags.z & Q_GRASS_DETAIL) != 0u && mat.mr.w > 2.5 && mat.mr.w < 3.5) {
        // proyección triplanar: en pendientes el grano no se estira (antes solo se proyectaba desde arriba)
        let ng = normalize(f.normal);
        var wt = pow(abs(ng), vec3<f32>(4.0));
        wt = wt / (wt.x + wt.y + wt.z);
        let slope = 1.0 - smoothstep(0.78, 0.95, abs(ng.y));
        // la textura horneada está proyectada desde arriba: en laderas se estira; se sustituye su detalle por su color medio
        let lowc = textureSampleLevel(tex, samp, f.uv, 3.5);
        t = vec4<f32>(mix(t.rgb, lowc.rgb, slope * 0.9), t.a);
        let pa1 = f.wpos.zy * 38.0;
        let pb1 = f.wpos.xy * 38.0;
        let pc1 = f.wpos.xz * 38.0;
        let pa2 = f.wpos.zy * 22.0 + vec2<f32>(17.3, 5.1);
        let pb2 = f.wpos.xy * 22.0 + vec2<f32>(17.3, 5.1);
        let pc2 = f.wpos.xz * 22.0 + vec2<f32>(17.3, 5.1);
        let p1 = pc1;
        let p2 = pc2;
        let fw = max(length(fwidth(p1)), 1e-4);
        let amp = 0.40 * (1.0 - smoothstep(0.65, 1.6, fw));
        let n1 = vnoise(pa1) * wt.x + vnoise(pb1) * wt.z + vnoise(pc1) * wt.y;
        let n2 = vnoise(pa2) * wt.x + vnoise(pb2) * wt.z + vnoise(pc2) * wt.y;
        let gn = (n1 - 0.5) * 0.6 + (n2 - 0.5) * 0.4;
        let hn = (vnoise(pa2 * 1.9 + vec2<f32>(3.7, 8.2)) * wt.x + vnoise(pb2 * 1.9 + vec2<f32>(3.7, 8.2)) * wt.z + vnoise(pc2 * 1.9 + vec2<f32>(3.7, 8.2)) * wt.y) - 0.5;
        t = vec4<f32>(t.rgb * (1.0 + gn * amp * 4.6) * (vec3<f32>(1.0) + hn * amp * vec3<f32>(0.9, 0.2, -0.8)), t.a);
    }
    let matte = (g.flags.z & Q_MATTE) != 0u && !(mat.mr.w > 0.5 && mat.mr.w < 1.5);
    if (matte) { rough = max(rough, 0.62 + 0.38 * rough); }
    let water = (g.flags.z & Q_WATER) != 0u && mat.mr.w > 0.5 && mat.mr.w < 1.5;
    if (water) {
        // agua: normales de ondas a dos octavas (ruido de mundo), rugosidad mínima para que el sol no queme y color de fondo oscuro
        // ondas: dos octavas que se desplazan en direcciones distintas con el tiempo
        let tt = g.qp.z;
        let pa = f.wpos.xz * 1.3 + vec2<f32>(tt * 0.18, tt * 0.07);
        let pb = f.wpos.xz * 4.1 + vec2<f32>(3.0 - tt * 0.31, 9.0 + tt * 0.22);
        let e = 0.05;
        let h0 = vnoise(pa) * 0.6 + vnoise(pb) * 0.4;
        let hx = vnoise(pa + vec2<f32>(e * 1.3, 0.0)) * 0.6 + vnoise(pb + vec2<f32>(e * 4.1, 0.0)) * 0.4;
        let hz = vnoise(pa + vec2<f32>(0.0, e * 1.3)) * 0.6 + vnoise(pb + vec2<f32>(0.0, e * 4.1)) * 0.4;
        n = normalize(n + vec3<f32>(-(hx - h0), 0.0, -(hz - h0)) * (1.0 / e) * 0.10);
        rough = max(rough, 0.16);
        t = vec4<f32>(t.rgb * vec3<f32>(0.75, 0.85, 0.9), t.a);
    }
    // antialiasing del especular (Tokuyoshi-Kaplanyan): ensancha la rugosidad con la varianza de la normal en el píxel
    if ((g.flags.z & Q_PBR) != 0u) {
        let dnx = dpdx(n);
        let dny = dpdy(n);
        let var_n = 0.25 * (dot(dnx, dnx) + dot(dny, dny));
        rough = sqrt(min(rough * rough + min(2.0 * var_n, 0.18), 1.0));
    }
    let alpha = rough * rough;
    let nv = max(dot(n, v), 1e-3);
    let diffuse_col = t.rgb * (1.0 - metal);
    let f0 = mix(vec3<f32>(0.04 * mat.pbr.x * select(1.0, 0.45, matte)), t.rgb * select(1.0, 0.5, matte), metal * select(1.0, 0.6, matte));

    var col: vec3<f32>;
    var sun_vis = 1.0;
    let l = normalize(g.light_dir.xyz);
    let ndl_g = dot(ng, l);
    if (mat.params.z > 0.5) {
        // sin iluminación (cielo, etc.): solo el color del material
        col = t.rgb * select(1.0, 1.6, (fl & F_LIGHT) != 0u);
    } else if ((fl & F_LIGHT) != 0u) {
        // --- etapa 2: sol HDR + relleno + hemisferio
        var ndl = max(dot(n, l), 0.0);
        let foliage = (g.flags.z & Q_FOLIAGE) != 0u && (mat.params.x > 0.0 || mat.mr.w > 1.5);
        if (foliage) { ndl = clamp((dot(n, l) + 0.4) / 1.4, 0.0, 1.0); } // wrap lighting
        if ((fl & F_SHADOW) != 0u && ndl_g > -0.2) {
            var vdepth = 1.0 / f.clip.w;
            if (g.qp.w > 0.5) { // ortografica: clip.w = 1, la profundidad de vista sale de la fila z de viewproj
                let fwd = normalize(vec3<f32>(g.viewproj[0][2], g.viewproj[1][2], g.viewproj[2][2]));
                vdepth = dot(f.wpos - g.eye.xyz, fwd);
            }
            sun_vis = shadow_visibility(f.wpos, ng, ndl_g, vdepth, f.clip.xy);
        }
        let sun_e = g.sun_color.rgb * g.light_dir.w;
        let h = normalize(l + v);
        var spec = vec3<f32>(0.0);
        if ((fl & F_PBR) != 0u) {
            let nh = max(dot(n, h), 0.0);
            spec = d_ggx(nh, alpha) * v_smith(ndl, nv, alpha) * fresnel(f0, max(dot(v, h), 0.0)) * PI;
        }
        var ms = vec3<f32>(1.0);
        if ((g.flags.z & Q_PBR) != 0u) {
            // compensación de energía por multi-dispersión (Fdez-Agüera)
            let dfg = env_dfg(rough, nv);
            ms = vec3<f32>(1.0) + f0 * (1.0 / max(dfg.x + dfg.y, 1e-3) - 1.0);
        }
        var direct = (diffuse_col + min(spec * ms, vec3<f32>(select(1.0e4, 2.5, water)))) * sun_e * ndl * sun_vis;
        if (foliage) {
            // translucidez: la luz atraviesa la hoja cuando el sol queda detrás respecto al observador
            let back = pow(clamp(dot(v, -l), 0.0, 1.0), 2.5) * clamp(-dot(n, l) * 0.5 + 0.5, 0.0, 1.0);
            direct = direct + diffuse_col * vec3<f32>(0.95, 1.0, 0.30) * sun_e * back * 1.1 * sun_vis;
            // hojas iluminadas: tono más cálido/amarillo y borde luminoso por rasante (fresnel del cielo)
            direct = direct + diffuse_col * vec3<f32>(0.22, 0.14, -0.04) * sun_e * ndl * sun_vis * 0.5;
            let rim = pow(1.0 - clamp(nv, 0.0, 1.0), 3.0);
            direct = direct + diffuse_col * vec3<f32>(0.9, 1.0, 0.55) * (sun_e * 0.35 * sun_vis + vec3<f32>(0.12)) * rim * 0.8;
        }
        let q = g.flags.z;
        var amb: vec3<f32>;
        if ((q & Q_IBL) != 0u) {
            // cielo como luz: irradiancia (SH) para el difuso y reflejo prefiltrado para el especular
            amb = diffuse_col * sh_irradiance(n);
            let r = reflect(-v, n);
            let rr = normalize(mix(r, n, rough * rough * 0.6));
            let envc = mix(sky_ibl(rr), sh_irradiance(n), rough * rough);
            var occ = clamp(r.y * 0.5 + 0.6, 0.0, 1.0) * (0.35 + 0.65 * sun_vis);
            var sp_e = env_brdf(f0, rough, nv);
            if ((q & Q_PBR) != 0u) {
                // horizon occlusion: el reflejo que apunta bajo la superficie geométrica no ve cielo
                let hz = clamp(1.0 + 1.2 * dot(r, ng), 0.0, 1.0);
                occ = occ * hz * hz;
                let dfg = env_dfg(rough, nv);
                sp_e = sp_e * (vec3<f32>(1.0) + f0 * (1.0 / max(dfg.x + dfg.y, 1e-3) - 1.0));
            }
            amb = amb + envc * sp_e * mat.pbr.y * occ;
        } else {
            let hemi = mix(g.amb_ground.rgb, g.amb_sky.rgb, n.y * 0.5 + 0.5);
            let fl_dir = normalize(g.fill_dir.xyz);
            let fill = g.fill_color.rgb * 0.04 * clamp(dot(n, fl_dir) * 0.5 + 0.5, 0.0, 1.0);
            amb = diffuse_col * (hemi + fill);
            // etapa 2b: reflexión de entorno (cubemap del material)
            if ((fl & F_IBL) != 0u && mat.has.z > 0.5) {
                let r = reflect(-v, n);
                let lod = rough * f32(textureNumLevels(envtex) - 1u);
                let envc = textureSampleLevel(envtex, samp, r, lod).rgb;
                // oclusión de especular: nada de cielo desde abajo; las zonas en sombra reflejan menos
                let occ = clamp(r.y * 0.5 + 0.6, 0.0, 1.0) * (0.35 + 0.65 * sun_vis);
                amb = amb + envc * env_brdf(f0, rough, nv) * g.fill_dir.w * mat.pbr.y * occ;
            }
        }
        // AO (solo ambiente) y sombras de contacto (solo luz directa), precalculados a media resolución
        if ((q & Q_AO) != 0u) {
            let ad = vec2<i32>(textureDimensions(ao_tex));
            if (ad.x > 1) {
                let aov = textureLoad(ao_tex, min(vec2<i32>(f.clip.xy * 0.5), ad - vec2<i32>(1)), 0).rg;
                amb = amb * aov.r;
                direct = direct * aov.g;
            }
        }
        // --- luces puntuales y focos (lista por tile o global)
        var lamps = vec3<f32>(0.0);
        let pbr_on = (fl & F_PBR) != 0u;
        if (g.light_info.x > 0u) {
            if (g.light_info.w == 1u) {
                let tl = vec2<u32>(f.clip.xy) / g.light_info.z;
                let rg = tile_ranges[tl.y * g.light_info.y + tl.x];
                for (var i = 0u; i < rg.y; i++) {
                    lamps += light_contrib(lights[tile_idx[rg.x + i]], f.wpos, n, v, diffuse_col, f0, alpha, nv, pbr_on);
                }
            } else {
                for (var i = 0u; i < g.light_info.x; i++) {
                    lamps += light_contrib(lights[i], f.wpos, n, v, diffuse_col, f0, alpha, nv, pbr_on);
                }
            }
        }
        col = direct + amb + lamps + emissive * 4.0;
    } else {
        // iluminación plana antigua (hemisferio + sol Lambert), con especular GGX si hay etapa PBR
        let hemi = mix(g.ground.rgb, g.sky.rgb, n.y * 0.5 + 0.5);
        let sun = max(dot(n, l), 0.0) * g.light_dir.w;
        var spec = vec3<f32>(0.0);
        if ((fl & F_PBR) != 0u) {
            let h = normalize(l + v);
            spec = d_ggx(max(dot(n, h), 0.0), alpha) * v_smith(max(dot(n, l), 0.0), nv, alpha) * fresnel(f0, max(dot(v, h), 0.0)) * PI * 0.5;
        }
        col = diffuse_col * (hemi + vec3<f32>(sun)) + spec * sun + emissive;
        if ((fl & F_PBR) == 0u) { col = t.rgb * (hemi + vec3<f32>(sun)); }
    }

    // --- etapa 4: exposición + tonemapping
    // Con salida HDR el tonemap lo hace la composición del postproceso (tras el bloom).
    let hdr = (g.flags.y & 1u) != 0u;
    if ((fl & F_TONE) != 0u) {
        let ex = select(1.0, g.sun_color.w, (fl & F_LIGHT) != 0u);
        col = col * ex;
        if (!hdr) { col = filmic(col); }
    } else if ((fl & F_LIGHT) != 0u) {
        col = col * g.sun_color.w;
        if (!hdr) { col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)); }
    }

    // --- niebla (en espacio de pantalla lineal, tras el tonemapping)
    let dist = distance(f.wpos, g.eye.xyz);
    // en HDR la niebla se mezcla antes del tonemap: su color se lleva al espacio previo al tonemap
    let fog_rgb = select(g.fog.rgb, inv_filmic(g.fog.rgb), hdr && (fl & F_TONE) != 0u);
    if ((fl & F_FOG) != 0u) {
        let k = 3.0 / max(g.fogp.y - g.fogp.x, 1e-3);
        let fd = 1.0 - exp(-max(dist - g.fogp.x, 0.0) * k);
        let fh = (1.0 - exp(-dist * g.fog.w)) * exp(-max(f.wpos.y - g.fogp.w, 0.0) * g.fogp.z);
        let fk = 1.0 - (1.0 - fd) * (1.0 - fh);
        var fogc = fog_rgb;
        if ((g.flags.z & Q_FOG) != 0u) {
            // dispersión hacia el sol: la niebla se calienta y aclara en la dirección del sol
            let rd = normalize(f.wpos - g.eye.xyz);
            let sd = pow(clamp(dot(rd, normalize(g.light_dir.xyz)), 0.0, 1.0), 6.0);
            let sun_tint = normalize(g.sun_color.rgb + vec3<f32>(0.05)) * 1.6;
            fogc = fog_rgb * (vec3<f32>(1.0) + sun_tint * sd * 0.55);
        }
        col = mix(col, fogc, clamp(fk, 0.0, 1.0));
    } else {
        let fk = clamp((dist - g.fogp.x) / max(g.fogp.y - g.fogp.x, 1e-3), 0.0, 1.0);
        col = mix(col, fog_rgb, fk * fk * (3.0 - 2.0 * fk));
    }
    // el agua opaca se marca en el alfa (0.5) para que la pasada SSR la reconozca
    let water_mark = (g.flags.z & Q_SSR) != 0u && water && t.a > 0.99;
    return vec4<f32>(col, select(t.a, 0.5, water_mark));
}

// ---------------------------------------------------------------- cielo

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    // triángulo a pantalla completa en el plano lejano
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: SkyOut;
    o.clip = vec4<f32>(p, 1.0, 1.0);
    o.ndc = p;
    return o;
}

@fragment
fn fs_sky(s: SkyOut) -> @location(0) vec4<f32> {
    let w = g.inv_viewproj * vec4<f32>(s.ndc, 1.0, 1.0);
    let d = normalize(w.xyz / w.w - g.eye.xyz);
    let up = clamp(d.y, 0.0, 1.0);
    var col = mix(g.sky_h.rgb, g.sky_z.rgb, pow(up, 0.55));
    if (d.y < 0.0) { col = mix(g.sky_h.rgb, g.fog.rgb, clamp(-d.y * 4.0, 0.0, 1.0)); }
    let l = normalize(g.light_dir.xyz);
    let sd = max(dot(d, l), 0.0);
    col = col + g.sun_color.rgb * 0.12 * (pow(sd, 700.0) * 4.0 + pow(sd, 12.0) * 0.12);
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    if ((g.flags.y & 1u) != 0u && (g.flags.x & F_TONE) != 0u) { col = inv_filmic(col); }
    return vec4<f32>(col, 1.0);
}
