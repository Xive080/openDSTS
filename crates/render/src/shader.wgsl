struct Globals {
    viewproj: mat4x4<f32>,
    light_dir: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    eye: vec4<f32>,
    fog: vec4<f32>,
    fogp: vec4<f32>,
};
struct Material {
    color: vec4<f32>,
    // x: umbral de alpha-test (0 = desactivado)
    params: vec4<f32>,
};
struct Palette { rows: array<vec4<f32>, 768>, };

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var<uniform> mat: Material;
@group(1) @binding(1) var tex: texture_2d<f32>;
@group(1) @binding(2) var samp: sampler;
@group(1) @binding(3) var tex2: texture_2d<f32>;
@group(1) @binding(4) var tex3: texture_2d<f32>;
@group(2) @binding(0) var<uniform> pal: Palette;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) bones: vec4<u32>,
    @location(4) weights: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) wpos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) splat: vec4<f32>,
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
        }
    }
    var o: VsOut;
    o.wpos = p;
    o.normal = n;
    o.uv = v.uv;
    o.splat = v.weights;
    o.clip = g.viewproj * vec4<f32>(p, 1.0);
    return o;
}

@fragment
fn fs_main(f: VsOut) -> @location(0) vec4<f32> {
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
    }
    t = t * mat.color;
    if (mat.params.x > 0.0 && t.a < mat.params.x) { discard; }
    var n = f.normal;
    if (dot(n, n) < 1e-6) {
        // sin normal en el vértice: normal de cara por derivadas
        n = cross(dpdx(f.wpos), dpdy(f.wpos));
    }
    n = normalize(n);
    // doble cara: orientar la normal hacia la cámara no es posible sin ojo; usar |.| hemisférico
    let hemi = mix(g.ground.rgb, g.sky.rgb, n.y * 0.5 + 0.5);
    let sun = max(dot(n, normalize(g.light_dir.xyz)), 0.0) * g.light_dir.w;
    var col = t.rgb * (hemi + vec3<f32>(sun));
    let dist = distance(f.wpos, g.eye.xyz);
    let fk = clamp((dist - g.fogp.x) / max(g.fogp.y - g.fogp.x, 1e-3), 0.0, 1.0);
    col = mix(col, g.fog.rgb, fk * fk * (3.0 - 2.0 * fk));
    return vec4<f32>(col, t.a);
}
