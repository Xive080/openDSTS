// Efectos de pantalla sobre la escena HDR resuelta: SSR (reflejos del agua marchando en la profundidad, con
// espuma de orilla y absorcion) y TAA (acumulacion temporal con reproyeccion de camara y clamp de vecindad).
// El agua se marca en el alfa de la escena (0.5) desde shader.wgsl cuando Q_SSR esta activo.
struct U {
    inv_vp: mat4x4<f32>,
    vp: mat4x4<f32>,
    prev_vp: mat4x4<f32>,
    eye: vec4<f32>,
    // ancho, alto, tiempo, historial valido
    size: vec4<f32>,
    // fuerza SSR, distancia maxima (m), pasos, peso del historial
    p: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
@group(0) @binding(3) var hist: texture_2d<f32>;
@group(0) @binding(4) var samp: sampler;

struct O { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex
fn vs(@builtin(vertex_index) i: u32) -> O {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: O;
    o.pos = vec4<f32>(q * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(q.x, 1.0 - q.y);
    return o;
}

fn dim() -> vec2<i32> { return vec2<i32>(u.size.xy); }
fn ld(c: vec2<i32>) -> f32 { return textureLoad(depth, clamp(c, vec2<i32>(0), dim() - vec2<i32>(1)), 0); }
fn ls(c: vec2<i32>) -> vec4<f32> { return textureLoad(scene, clamp(c, vec2<i32>(0), dim() - vec2<i32>(1)), 0); }
fn wp(c: vec2<i32>, d: f32) -> vec3<f32> {
    let ndc = vec2<f32>((f32(c.x) + 0.5) / u.size.x * 2.0 - 1.0, 1.0 - (f32(c.y) + 0.5) / u.size.y * 2.0);
    let w = u.inv_vp * vec4<f32>(ndc, d, 1.0);
    return w.xyz / w.w;
}
fn is_water(a: f32) -> bool { return abs(a - 0.5) < 0.12; }
fn hash12(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(0.1031, 0.1030));
    q = q + dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x);
}
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2<f32>(1.0, 0.0)), s.x), mix(hash12(i + vec2<f32>(0.0, 1.0)), hash12(i + vec2<f32>(1.0, 1.0)), s.x), s.y);
}

@fragment
fn fs_ssr(o: O) -> @location(0) vec4<f32> {
    let c = vec2<i32>(o.pos.xy);
    let s = ls(c);
    if (!is_water(s.a)) { return vec4<f32>(s.rgb, 1.0); }
    let d0 = ld(c);
    if (d0 >= 1.0) { return vec4<f32>(s.rgb, 1.0); }
    let P = wp(c, d0);
    let V = normalize(P - u.eye.xyz);
    let t = u.size.z;
    // normal de las ondas (misma escala que el shader principal, aproximada)
    let wx = vnoise(P.xz * 1.3 + vec2<f32>(t * 0.18, t * 0.07)) - vnoise(P.xz * 1.3 + vec2<f32>(0.07 + t * 0.18, t * 0.07));
    let wz = vnoise(P.xz * 1.3 + vec2<f32>(t * 0.18, t * 0.07)) - vnoise(P.xz * 1.3 + vec2<f32>(t * 0.18, 0.07 + t * 0.07));
    let N = normalize(vec3<f32>(wx * 0.9, 1.0, wz * 0.9));
    let nv = clamp(dot(N, -V), 0.0, 1.0);
    let fres = 0.02 + 0.98 * pow(1.0 - nv, 5.0);

    // --- reflejo en espacio de pantalla
    var refl = vec3<f32>(0.0);
    var conf = 0.0;
    var R = reflect(V, N);
    R.y = max(R.y, 0.02);
    R = normalize(R);
    let steps = i32(u.p.z);
    let maxd = u.p.y;
    var tt = 0.15;
    let jit = hash12(o.pos.xy) * 0.5;
    var prev_t = 0.0;
    for (var i = 0; i < steps; i++) {
        let dt = (maxd / f32(steps)) * (0.4 + 1.6 * f32(i) / f32(steps)) * (0.75 + jit);
        tt = tt + dt;
        let Q = P + R * tt;
        let clip = u.vp * vec4<f32>(Q, 1.0);
        if (clip.w <= 0.0) { break; }
        let ndc = clip.xyz / clip.w;
        if (abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0) { break; }
        let px = vec2<i32>(vec2<f32>((ndc.x * 0.5 + 0.5) * u.size.x, (0.5 - ndc.y * 0.5) * u.size.y));
        let sd = ld(px);
        if (sd >= 1.0) { prev_t = tt; continue; }
        let S = wp(px, sd);
        let ray_d = distance(u.eye.xyz, Q);
        let scn_d = distance(u.eye.xyz, S);
        let diff = ray_d - scn_d;
        if (diff > 0.0 && diff < 0.35 + tt * 0.12) {
            // refinamiento binario
            var lo = prev_t;
            var hi = tt;
            for (var k = 0; k < 4; k++) {
                let mid = 0.5 * (lo + hi);
                let Qm = P + R * mid;
                let cm = u.vp * vec4<f32>(Qm, 1.0);
                let nm = cm.xyz / cm.w;
                let pm = vec2<i32>(vec2<f32>((nm.x * 0.5 + 0.5) * u.size.x, (0.5 - nm.y * 0.5) * u.size.y));
                let Sm = wp(pm, ld(pm));
                if (distance(u.eye.xyz, Qm) > distance(u.eye.xyz, Sm)) { hi = mid; } else { lo = mid; }
            }
            let Qh = P + R * hi;
            let ch = u.vp * vec4<f32>(Qh, 1.0);
            let nh = ch.xyz / ch.w;
            let hp = vec2<i32>(vec2<f32>((nh.x * 0.5 + 0.5) * u.size.x, (0.5 - nh.y * 0.5) * u.size.y));
            let hs = ls(hp);
            if (!is_water(hs.a)) {
                refl = hs.rgb;
                let edge = min(min(nh.x * 0.5 + 0.5, 0.5 - nh.x * 0.5), min(nh.y * 0.5 + 0.5, 0.5 - nh.y * 0.5));
                conf = smoothstep(0.0, 0.12, edge) * (1.0 - smoothstep(0.55, 1.0, hi / maxd));
            }
            break;
        }
        prev_t = tt;
    }

    // --- profundidad aparente: distancia en mundo a la orilla mas cercana (la profundidad bajo el agua no se renderiza)
    var shore = 64.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.785398;
        let dir = vec2<f32>(cos(a), sin(a));
        for (var r = 1; r <= 4; r++) {
            let px = c + vec2<i32>(dir * f32(r * r * 3) * (0.6 + 0.4 * hash12(o.pos.xy + f32(k))));
            let sn = ls(px);
            let dn = ld(px);
            if (!is_water(sn.a) && dn < 1.0) {
                let Pn = wp(px, dn);
                if (abs(Pn.y - P.y) < 0.7) { shore = min(shore, distance(Pn.xz, P.xz)); }
            }
        }
    }
    var col = s.rgb;
    // absorcion: trayecto largo (rasante o aguas hondas) oscurece y vira a azul-verde; aguas someras dejan ver el fondo claro
    let deep = 1.0 - exp(-shore * 0.45);
    let path = 1.0 / max(nv, 0.25);
    let absorb = exp(-vec3<f32>(0.34, 0.12, 0.08) * deep * path * 1.6);
    col = col * mix(vec3<f32>(1.15, 1.2, 1.1), absorb, deep);
    // reflejo con Fresnel (el cielo ya esta en `col`; el hit lo sustituye ponderado)
    col = mix(col, refl, clamp(conf * clamp(fres * 1.8 + 0.12, 0.0, 1.0) * u.p.x, 0.0, 1.0));
    // espuma de orilla
    let fn1 = vnoise(P.xz * 6.0 + vec2<f32>(t * 0.6, -t * 0.4));
    let band = 0.22 + 0.2 * sin(t * 1.3 + P.x * 0.7 + P.z * 0.5);
    let foam = (1.0 - smoothstep(band * 0.5, band + 0.25, shore)) * smoothstep(0.30, 0.65, fn1);
    col = mix(col, vec3<f32>(0.92, 0.95, 0.96) * (0.8 + 0.4 * fn1), clamp(foam, 0.0, 0.85));
    return vec4<f32>(col, 1.0);
}

fn rgb2ycc(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(c, vec3<f32>(0.25, 0.5, 0.25)), dot(c, vec3<f32>(0.5, 0.0, -0.5)), dot(c, vec3<f32>(-0.25, 0.5, -0.25)));
}

@fragment
fn fs_taa(o: O) -> @location(0) vec4<f32> {
    let c = vec2<i32>(o.pos.xy);
    let cur = ls(c).rgb;
    if (u.size.w < 0.5) { return vec4<f32>(cur, 1.0); }
    // vecindad 3x3: media y varianza en YCoCg (variance clipping)
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var best = vec2<i32>(0);
    var bd = 2.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = c + vec2<i32>(x, y);
            let s = rgb2ycc(min(ls(q).rgb, vec3<f32>(64.0)));
            m1 = m1 + s;
            m2 = m2 + s * s;
            let dq = ld(q);
            if (dq < bd) { bd = dq; best = vec2<i32>(x, y); }
        }
    }
    let mu = m1 / 9.0;
    let sg = sqrt(max(m2 / 9.0 - mu * mu, vec3<f32>(0.0)));
    // reproyeccion con la profundidad mas cercana de la vecindad (bordes limpios)
    let P = wp(c + best, bd);
    let pc = u.prev_vp * vec4<f32>(P, 1.0);
    if (pc.w <= 0.0) { return vec4<f32>(cur, 1.0); }
    let pn = pc.xy / pc.w;
    let uv = vec2<f32>(pn.x * 0.5 + 0.5, 0.5 - pn.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) { return vec4<f32>(cur, 1.0); }
    let h = textureSampleLevel(hist, samp, uv, 0.0).rgb;
    let hy = rgb2ycc(min(h, vec3<f32>(64.0)));
    let k = 1.25;
    let lo = mu - sg * k;
    let hi = mu + sg * k;
    // recorte de la muestra del historial hacia la caja (por rayo al centro)
    let dv = hy - mu;
    var tmax = 1.0;
    let ext = max(sg * k, vec3<f32>(1e-4));
    let r = abs(dv) / ext;
    let mx = max(r.x, max(r.y, r.z));
    if (mx > 1.0) { tmax = 1.0 / mx; }
    let clipped = mu + dv * tmax;
    // vuelta a RGB
    let yy = clipped.x; let co = clipped.y; let cg = clipped.z;
    let hrgb = vec3<f32>(yy + co - cg, yy + cg, yy - co - cg);
    let w = u.p.w * (1.0 - 0.5 * clamp(1.0 - tmax, 0.0, 1.0));
    return vec4<f32>(mix(cur, max(hrgb, vec3<f32>(0.0)), w), 1.0);
}
