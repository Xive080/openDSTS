"""Plaza de circuitos nitida (textura 4096 px + normal + ORM) y malla que se apoya en el terreno.

Sustituye la plaza horneada borrosa de `claro_terreno.glb`: se rectifica la foto de referencia al suelo, se detectan por umbral
las lineas beige, se esqueletizan (plaza_trace.py) y se REDIBUJAN con ancho constante y relieve (normal map) sobre hormigon
con grano procedural; las manchas de la foto (paso bajo) y el musgo (detectado en la foto) se reproducen nitidos; el borde de
tierra rosada se redibuja con grano. La malla es una rejilla (0,25 m) que sigue el terreno del GLB +3 cm; alpha MASK.

Uso (Blender headless, ver docs/BLENDER.md):
  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=<tmp> org.blender.Blender -b \
     -P tools/blender/obj_plaza.py -- [out=/home/deck/DSTS-textures/maps/obj] [stage=tex|mesh|all] [ppm=160] [dump=<carpeta preview>]
Salida: out/plaza.glb (en coordenadas de mundo, origen 0,0,0) + out/plaza_{albedo,normal,orm}.png.
"""
import json
import math
import os
import struct
import sys
import time
import zlib

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import photo_ref as PR  # noqa: E402
import plaza_trace as PT  # noqa: E402

ARGS = dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)
OUT = ARGS.get("out", "/home/deck/DSTS-textures/maps/obj")
STAGE = ARGS.get("stage", "all")
PPM_HI = float(ARGS.get("ppm", 160))
DUMP = ARGS.get("dump", "")
REF = "/home/deck/.claude/uploads/05277c64-bdc4-43b0-91e1-95442a9ed3e9/768fc779-image.webp"
TERRAIN = "/home/deck/DSTS-textures/maps/claro_terreno.glb"
PPM_R = 48                      # rectificacion de la foto
RX0, RX1, RZ0, RZ1 = -13.0, 13.0, -19.0, 7.5
HW = 0.043                      # semiancho de las lineas (m): medido 4,96 px / 48 ppm = 0,103 m
LINE_H = 0.014                  # relieve de las lineas (m)
SEED = 11
COVER_C = PR.remap_old(0.115, -1.085, "S")       # centro de la tapa (m), medido (camara v1) en la foto rectificada y migrado a la camara actual
# el albedo del suelo horneado de claro_terreno.glb esta ~0,81x por debajo del valor de la foto (calibrado contra el render del motor: luz plana
# da 127,130,125 con el terreno y 155,160,155 con la foto sin escalar); se aplica el mismo factor para que la plaza nueva quede igual de clara
GAIN = np.array([float(v) for v in ARGS.get('gain', '0.82,0.81,0.806').split(',')], np.float32)
LOW_T, HIGH_T = float(ARGS.get('low', 9)), float(ARGS.get('high', 16))
os.makedirs(OUT, exist_ok=True)


def log(*a):
    print("[plaza]", *a, flush=True)


# ------------------------------------------------------------------------------------------------------------- ruido
class Noise:
    def __init__(self, seed, n=512):
        self.t = np.random.default_rng(seed).random((n, n)).astype(np.float32)
        self.n = n

    def __call__(self, x, z):
        x = np.asarray(x, np.float32)
        z = np.asarray(z, np.float32)
        x0, z0 = np.floor(x), np.floor(z)
        fx, fz = x - x0, z - z0
        fx, fz = fx * fx * (3 - 2 * fx), fz * fz * (3 - 2 * fz)
        xi, zi = x0.astype(np.int32) % self.n, z0.astype(np.int32) % self.n
        x1, z1 = (xi + 1) % self.n, (zi + 1) % self.n
        t = self.t
        return (t[zi, xi] * (1 - fx) + t[zi, x1] * fx) * (1 - fz) + (t[z1, xi] * (1 - fx) + t[z1, x1] * fx) * fz


NZ = [Noise(SEED + 17 * i) for i in range(8)]


def fbm(x, z, k, oct=4):
    a, s, t = 0.5, 1.0, 0.0
    for o in range(oct):
        t = t + a * NZ[(k + o) % 8](x * s + 31.7 * o, z * s - 17.3 * o)
        a *= 0.5
        s *= 2.0
    return t / (1 - 0.5 ** oct)


def sstep(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


def bilin(a, u, v):
    """Muestreo bilineal de a (H,W[,C]) en coordenadas de pixel continuas (centros en +0,5)."""
    H, W = a.shape[:2]
    u = np.clip(u - 0.5, 0, W - 1.001)
    v = np.clip(v - 0.5, 0, H - 1.001)
    u0, v0 = np.floor(u).astype(int), np.floor(v).astype(int)
    fu, fv = u - u0, v - v0
    if a.ndim == 3:
        fu, fv = fu[..., None], fv[..., None]
    return (a[v0, u0] * (1 - fu) + a[v0, u0 + 1] * fu) * (1 - fv) + (a[v0 + 1, u0] * (1 - fu) + a[v0 + 1, u0 + 1] * fu) * fv


def write_png(path, arr):
    h, w, c = arr.shape
    raw = np.concatenate([np.zeros((h, 1), np.uint8), arr.reshape(h, w * c)], 1).tobytes()
    ct = {3: 2, 4: 6}[c]

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, ct, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 4)) + chunk(b"IEND", b""))


# ------------------------------------------------------------------------------------------------------------- foto
def load_photo():
    import bpy
    im = bpy.data.images.load(REF)
    im.colorspace_settings.name = "Non-Color"       # valores sRGB tal cual (el albedo del motor esta en el espacio de la foto)
    w, h = im.size
    a = np.empty(w * h * 4, np.float32)
    im.pixels.foreach_get(a)
    bpy.data.images.remove(im)
    ref = a.reshape(h, w, 4)[::-1, :, :3].copy()
    return ref[PR.S_ROW0:PR.S_ROW0 + PR.HN]


def rectify(S):
    nx, nz = int((RX1 - RX0) * PPM_R), int((RZ1 - RZ0) * PPM_R)
    xs = RX0 + (np.arange(nx) + .5) / PPM_R
    zs = RZ0 + (np.arange(nz) + .5) / PPM_R
    X, Z = np.meshgrid(xs, zs)
    px, _ = PR.project(np.stack([X, np.zeros_like(X), Z], -1), (0, 0, 0))
    u, v = px[..., 0], px[..., 1]
    ok = (u >= 3) & (u < PR.W - 4) & (v >= 3) & (v < PR.HN - 4)
    rgb = PR.bilinear(S, u, v)
    rgb[~ok] = 0
    return rgb, ok


def extract(rgb, ok):
    """Mascaras en la rejilla rectificada (PPM_R) y polilineas de los circuitos."""
    c = PR.classes(rgb)
    r, g, b = [rgb[..., i] * 255 for i in range(3)]
    lum = c["lum"]
    gb = PT.box(c["gray"], 12)
    okm = PT.box(ok, 5) > 0.999
    plaza = (gb > 0.36) & okm
    plaza = PT.box(plaza, 6) > 0.5
    interior = PT.box(plaza, 7) > 0.97
    # tapa central: fuera de la deteccion de lineas
    cx, cz, cr = COVER_C[0], COVER_C[1], 1.14
    X = RX0 + (np.arange(rgb.shape[1]) + .5) / PPM_R
    Z = RZ0 + (np.arange(rgb.shape[0]) + .5) / PPM_R
    XX, ZZ = np.meshgrid(X, Z)
    cover = np.hypot(XX - cx, ZZ - cz) < cr
    dirt = ((r > g + 6) & (g > b - 4) & ((r - b) > 38) & (lum > 110))
    # lineas: cresta (DoG) del canal "amarillez" (r+g)/2-b + algo de luminancia; histeresis (bajo 5 / alto 10) dentro de la plaza
    Y = (r + g) / 2 - b
    def erode(a, rad):
        o = a
        for ax in (0, 1):
            for k in range(1, rad + 1):
                o = np.minimum(o, np.minimum(np.roll(a, k, ax), np.roll(a, -k, ax)))
        return o
    def tophat(a, rad):      # a - apertura(a): conserva lo mas estrecho que 2*rad+1 px (las lineas), ignora el fondo y los vecinos
        e = erode(a, rad)
        o = e
        for ax in (0, 1):
            for k in range(1, rad + 1):
                o = np.maximum(o, np.maximum(np.roll(e, k, ax), np.roll(e, -k, ax)))
        return a - o
    Ys = PT.box(Y, 1)
    Rr = tophat(Ys, 5) + 0.35 * tophat(PT.box(lum, 1), 5)
    near_dirt = PT.box(dirt, 5) > 0.15
    low = (Rr > LOW_T) & interior & ~cover & ~near_dirt
    high = Rr > HIGH_T
    _, comps = PT.components(low, 1)
    line = np.zeros(low.shape, bool)
    for p in comps:
        if high[p[:, 0], p[:, 1]].any():
            line[p[:, 0], p[:, 1]] = True
    polys, sk, dt, lm = PT.vectorize(line, min_comp=8)
    cover_m = np.hypot(XX - cx, ZZ - cz) < 1.04
    moss = ((g - r) > 10) & ((g - b) > 14) & (PT.box(plaza, 3) > 0.5) & ~cover_m & (lum > 40)
    plaza = plaza | cover
    return dict(plaza=plaza, interior=interior, line=lm, polys=polys, sk=sk, dt=dt, moss=moss, dirt=dirt, cover=cover, okm=okm, XX=XX, ZZ=ZZ)


# ------------------------------------------------------------------------------------------------------------- textura
def px2world(p):
    return np.stack([RX0 + (p[:, 0] + .5) / PPM_R, RZ0 + (p[:, 1] + .5) / PPM_R], 1)


def seg_list(polys, dt, sk):
    """Segmentos en metros (x0,z0,x1,z1) y almohadillas (x,z,radio) en los extremos ensanchados."""
    segs, pads = [], []
    S = np.pad(sk, 1)
    deg = sum(np.roll(np.roll(S, dy, 0), dx, 1) for dy, dx in PT.NB)[1:-1, 1:-1] * sk
    for p in polys:
        w = px2world(p)
        for a, b in zip(w[:-1], w[1:]):
            segs.append((a[0], a[1], b[0], b[1]))
        for e in (p[0], p[-1]):
            x, y = int(round(e[0])), int(round(e[1]))
            if 0 <= y < dt.shape[0] and 0 <= x < dt.shape[1] and deg[y, x] <= 1 and dt[y, x] >= 3:
                wp = px2world(e[None])[0]
                pads.append((wp[0], wp[1], min(dt[y, x] / PPM_R * 1.0, 0.085)))
    return np.array(segs, np.float64), pads


def sdf_band(segs, pads, X0, Z0, ppm, r0, r1, W, margin):
    """Distancia con signo (m, negativa dentro) a la union de capsulas, para las filas r0..r1 del lienzo."""
    sd = np.full((r1 - r0, W), 9.0, np.float32)
    M = int(margin * ppm) + 2

    def put(x0, z0, x1, z1, rad):
        ax, az, bx, bz = (x0 - X0) * ppm, (z0 - Z0) * ppm - r0, (x1 - X0) * ppm, (z1 - Z0) * ppm - r0
        xa, xb = int(max(0, min(ax, bx) - M)), int(min(W, max(ax, bx) + M + 1))
        ya, yb = int(max(0, min(az, bz) - M)), int(min(r1 - r0, max(az, bz) + M + 1))
        if xa >= xb or ya >= yb:
            return
        yy, xx = np.mgrid[ya:yb, xa:xb]
        px, pz = xx + .5, yy + .5
        dx, dz = bx - ax, bz - az
        L2 = dx * dx + dz * dz
        t = np.clip(((px - ax) * dx + (pz - az) * dz) / L2, 0, 1) if L2 > 1e-9 else 0.0
        d = (np.hypot(px - (ax + t * dx), pz - (az + t * dz)) / ppm - rad).astype(np.float32)
        sub = sd[ya:yb, xa:xb]
        np.minimum(sub, d, out=sub)
    for s in segs:
        put(s[0], s[1], s[2], s[3], HW)
    for (x, z, rad) in pads:
        put(x, z, x, z, rad)
    return sd


def tufts_from(moss_mask):
    """Manchas de musgo (centro m, radio m, semilla) detectadas en la foto."""
    m, comps = PT.components(PT.box(moss_mask, 1) > 0.4, 5)
    out = []
    for p in comps:
        cy, cx = p.mean(0)
        r = math.sqrt(len(p) / math.pi) / PPM_R
        out.append((RX0 + (cx + .5) / PPM_R, RZ0 + (cy + .5) / PPM_R, min(max(r, 0.022), 0.075)))
    return out


def build_texture(S, E, dump=""):
    t0 = time.time()
    rgb, ok = S
    segs, pads = seg_list(E["polys"], E["dt"], E["sk"])
    tufts = tufts_from(E["moss"])
    log(f"{len(segs)} segmentos, {len(pads)} almohadillas, {len(tufts)} manchas de musgo")
    # --- region del suelo que cubre la plaza: plaza + tierra pegada
    plaza = E["plaza"]
    dirt_near = E["dirt"] & (PT.box(plaza, 16) > 0.03)
    dirt_b = PT.box(dirt_near, 3)
    region = np.maximum(PT.box(plaza, 4), np.where(dirt_b > 0.5, 1.0, 0.0)).astype(np.float32)
    region = PT.box(region, 3)
    region[~E["okm"]] = 0
    ys, xs = np.nonzero(region > 0.3)
    bx0, bx1 = RX0 + xs.min() / PPM_R - 0.5, RX0 + (xs.max() + 1) / PPM_R + 0.5
    bz0, bz1 = RZ0 + ys.min() / PPM_R - 0.5, RZ0 + (ys.max() + 1) / PPM_R + 0.5
    ppm = PPM_HI
    W, H = int(round((bx1 - bx0) * ppm)), int(round((bz1 - bz0) * ppm))
    W, H = (W + 3) // 4 * 4, (H + 3) // 4 * 4
    log(f"lienzo {W}x{H} px, {ppm:.0f} px/m, mundo x {bx0:.2f}..{bx1:.2f} z {bz0:.2f}..{bz1:.2f}")
    # --- base de hormigon: paso bajo de la foto en las zonas sin lineas, musgo ni tapa (convolucion normalizada)
    r_, g_, b_ = [rgb[..., i] * 255 for i in range(3)]
    lineb = PT.box(E["line"], 3) > 0.02
    mossb = PT.box(E["moss"], 3) > 0.02
    wgt = (E["interior"] & ~lineb & ~mossb & ~E["cover"] & ~E["dirt"]).astype(np.float32)
    rad = 14
    base = np.stack([PT.box(rgb[..., i] * wgt, rad) for i in range(3)], -1) / np.maximum(PT.box(wgt, rad), 1e-3)[..., None]
    base = np.where((PT.box(wgt, rad) > 0.02)[..., None], base, np.array([0.51, 0.52, 0.48], np.float32))
    base = np.stack([PT.box(base[..., i], 3) for i in range(3)], -1)
    gm = rgb[wgt > 0.5].mean(0)
    # color medio de las lineas (solo pixeles centrales) y de la tierra
    core = (E["dt"] >= 2) & E["line"]
    lp = rgb[core]
    ll = lp.sum(1)
    lc = lp[ll >= np.quantile(ll, 0.5)].mean(0) * np.array([1.0, 0.985, 0.93], np.float32)
    dc = rgb[E["dirt"] & (dirt_b > 0.8)].mean(0)
    sc = rgb[(E["moss"]) & (PT.box(E["moss"], 2) > 0.9)].mean(0) if E["moss"].any() else np.array([0.3, 0.42, 0.15])
    log("hormigon", np.round(gm * 255), "linea", np.round(lc * 255), "tierra", np.round(dc * 255), "musgo", np.round(sc * 255))
    # fuentes bajas a hi-res
    dirt_f = PT.box(E["dirt"] & (dirt_b > 0.3), 1)
    dirt_rgb_w = (E["dirt"] & (dirt_b > 0.5)).astype(np.float32)
    dirt_low = np.stack([PT.box(rgb[..., i] * dirt_rgb_w, 6) for i in range(3)], -1) / np.maximum(PT.box(dirt_rgb_w, 6), 1e-3)[..., None]
    dirt_low = np.where((PT.box(dirt_rgb_w, 6) > 0.02)[..., None], dirt_low, dc)
    core_m = PT.box(E["interior"], 2)
    albedo = np.zeros((H, W, 4), np.uint8)
    nrm = np.zeros((H, W, 3), np.uint8)
    orm = np.zeros((H, W, 3), np.uint8)
    band = 256
    tuft_arr = np.array(tufts, np.float64) if tufts else np.zeros((0, 3))
    for r0 in range(0, H, band):
        r1 = min(H, r0 + band)
        a0, a1 = max(0, r0 - 2), min(H, r1 + 2)          # filas extra para derivar el normal
        n = a1 - a0
        xs_ = bx0 + (np.arange(W) + .5) / ppm
        zs_ = bz0 + (np.arange(a0, a1) + .5) / ppm
        X, Z = np.meshgrid(xs_, zs_)
        u = (X - RX0) * PPM_R
        v = (Z - RZ0) * PPM_R
        # distancia a las lineas (m)
        sd = sdf_band(segs, pads, bx0, bz0, ppm, a0, a1, W, 0.16)
        # --- region/alfa (borde irregular con ruido)
        reg = bilin(region, u, v)
        edge_n = (fbm(X / 0.18, Z / 0.18, 2, 3) - 0.5) * 0.55 + (fbm(X / 0.05, Z / 0.05, 4, 2) - 0.5) * 0.25
        alpha = sstep((reg - 0.5 + edge_n) / 0.12 + 0.5)
        # --- hormigon: color de la foto (paso bajo) con grano nitido
        bc = bilin(base, u, v)
        grain_f = NZ[5](X / 0.006, Z / 0.006) - 0.5
        grain_m = NZ[6](X / 0.02, Z / 0.02) - 0.5
        grain_l = fbm(X / 0.12, Z / 0.12, 0, 3) - 0.5
        pits = sstep((NZ[7](X / 0.03, Z / 0.03) - 0.84) / 0.08)
        conc = bc * (1 + 0.09 * grain_f + 0.07 * grain_m + 0.08 * grain_l)[..., None]
        conc = conc * (1 - 0.14 * pits)[..., None]
        # --- linea: color beige + variacion
        lm = sstep((-sd) / (1.6 / ppm) + 0.5)            # cobertura con antialias de ~1,6 px
        d_in = np.clip(-sd, 0, None)
        prof = sstep(-sd / 0.020)                      # 0 en el borde, 1 a 2 cm hacia dentro
        lvar = 1 + 0.16 * (NZ[3](X / 0.012, Z / 0.012) - 0.5) + 0.12 * (fbm(X / 0.25, Z / 0.25, 1, 3) - 0.5)
        lcol = np.array(lc, np.float32)[None, None, :] * lvar[..., None]
        lcol = lcol * (0.80 + 0.20 * prof)[..., None]    # borde algo mas oscuro (bisel en sombra)
        # --- musgo en las juntas: manchas detectadas + ruido pegado al borde de la linea
        moss_w = np.zeros(sd.shape, np.float32)
        if len(tuft_arr):
            for (tx, tz, tr) in tuft_arr:
                ax, az = (tx - bx0) * ppm, (tz - bz0) * ppm - a0
                rr = int((tr * 1.9) * ppm) + 2
                if az + rr < 0 or az - rr >= n or ax + rr < 0 or ax - rr >= W:
                    continue
                ya, yb = int(max(0, az - rr)), int(min(n, az + rr + 1))
                xa, xb = int(max(0, ax - rr)), int(min(W, ax + rr + 1))
                yy, xx = np.mgrid[ya:yb, xa:xb]
                dd = np.hypot(xx + .5 - ax, yy + .5 - az) / ppm
                wob = 0.65 + 0.7 * NZ[2](X[ya:yb, xa:xb] / 0.035, Z[ya:yb, xa:xb] / 0.035)
                blob = sstep((tr * wob - dd) / (tr * 0.5 + 1e-3) + 0.5)
                sub = moss_w[ya:yb, xa:xb]
                np.maximum(sub, blob, out=sub)
        edge_moss = sstep(1 - np.abs(sd) / 0.025) * sstep((NZ[1](X / 0.22, Z / 0.22) - 0.62) / 0.12) * (1 - moss_w)
        mw = np.clip(moss_w + edge_moss * 0.8, 0, 1)
        mcol = np.array([0.24, 0.35, 0.12], np.float32)[None, None, :] * (0.55 + 0.9 * NZ[4](X / 0.008, Z / 0.008))[..., None]
        mcol = mcol + (np.array([0.40, 0.50, 0.20], np.float32) - mcol) * sstep((NZ[6](X / 0.02, Z / 0.02) - 0.62) / 0.25)[..., None] * 0.6
        # --- tierra rosada del borde (grano)
        dw = bilin(dirt_f, u, v)
        dn = (fbm(X / 0.07, Z / 0.07, 3, 3) - 0.5) * 0.5 + (NZ[5](X / 0.01, Z / 0.01) - 0.5) * 0.25
        dm = sstep((dw - 0.45 + dn) / 0.18 + 0.5) * (1 - bilin(core_m, u, v) ** 2 * 0.0)
        dm = dm * (1 - sstep(bilin(core_m, u, v) * 1.4 - 0.55))       # la tierra no invade el interior
        dcol = bilin(dirt_low, u, v) * (1 + 0.28 * (NZ[5](X / 0.008, Z / 0.008) - 0.5) + 0.18 * (NZ[4](X / 0.05, Z / 0.05) - 0.5))[..., None]
        # --- composicion
        col = conc
        col = col + (dcol - col) * dm[..., None]
        col = col + (mcol - col) * (mw * (1 - lm * 0.3))[..., None] * (1 - dm[..., None] * 0.6)
        col = col + (lcol - col) * (lm * (1 - mw * 0.6))[..., None]
        sl = slice(r0 - a0, r0 - a0 + (r1 - r0))
        albedo[r0:r1, :, :3] = np.clip(col[sl] * GAIN * 255 + 0.5, 0, 255).astype(np.uint8)
        albedo[r0:r1, :, 3] = np.clip(alpha[sl] * 255 + 0.5, 0, 255).astype(np.uint8)
        # --- altura (m) y normal
        hgt = 0.0007 * (NZ[5](X / 0.005, Z / 0.005) - 0.5) + 0.0012 * (fbm(X / 0.04, Z / 0.04, 3, 3) - 0.5) - 0.0015 * pits
        hgt = hgt + LINE_H * sstep(-sd / 0.014 + 0.5) + 0.0006 * lm * (NZ[3](X / 0.006, Z / 0.006) - 0.5)
        hgt = hgt + 0.006 * mw * (0.5 + 0.5 * NZ[2](X / 0.012, Z / 0.012)) + 0.002 * dm * (NZ[4](X / 0.006, Z / 0.006) - 0.5)
        hp = np.pad(hgt, 1, mode="edge")
        gx = (hp[1:-1, 2:] - hp[1:-1, :-2]) * (ppm / 2)
        gz = (hp[2:, 1:-1] - hp[:-2, 1:-1]) * (ppm / 2)
        # OpenGL: +X derecha, +Y arriba de la imagen (= -Z del mundo, las filas crecen con Z); n = (-dh/dx, -dh/dy_arriba, 1)
        nx_, ny_ = -gx, gz
        ln = np.sqrt(nx_ * nx_ + ny_ * ny_ + 1)
        n3 = np.stack([nx_ / ln, ny_ / ln, 1 / ln], -1)
        nrm[r0:r1] = np.clip((n3[sl] * 0.5 + 0.5) * 255 + 0.5, 0, 255).astype(np.uint8)
        # --- ORM: AO (contacto junto a las lineas, poros), rugosidad (hormigon seco/humedo, linea, musgo), sin metal
        ao = 1 - 0.40 * np.exp(-np.clip(sd, 0, None) / 0.012) * (sd > 0) - 0.35 * pits - 0.15 * mw
        stain = sstep((fbm(X / 0.6, Z / 0.6, 5, 3) - 0.55) / 0.2)
        rough = 0.90 - 0.18 * stain + 0.05 * (NZ[6](X / 0.01, Z / 0.01) - 0.5)
        rough = rough + (0.95 - rough) * lm * 0.6 + (0.78 - rough) * mw * 0.7
        orm[r0:r1, :, 0] = np.clip(ao[sl] * 255, 0, 255).astype(np.uint8)
        orm[r0:r1, :, 1] = np.clip(rough[sl] * 255, 0, 255).astype(np.uint8)
        orm[r0:r1, :, 2] = 0
        log(f"banda {r0}/{H} ({time.time() - t0:.0f}s)")
    return albedo, nrm, orm, (bx0, bx0 + W / ppm, bz0, bz0 + H / ppm)


def main_tex():
    S = load_photo()
    rgb, ok = rectify(S)
    E = extract(rgb, ok)
    alb, nrm, orm, ext = build_texture((rgb, ok), E, DUMP)
    write_png(f"{OUT}/plaza_albedo.png", alb)
    write_png(f"{OUT}/plaza_normal.png", nrm)
    write_png(f"{OUT}/plaza_orm.png", orm)
    json.dump(dict(ext=ext, size=[alb.shape[1], alb.shape[0]]), open(f"{OUT}/plaza_ext.json", "w"))
    if DUMP:
        os.makedirs(DUMP, exist_ok=True)
        write_png(f"{DUMP}/albedo_small.png", np.ascontiguousarray(alb[::4, ::4]))
    log("texturas escritas", alb.shape)




# ------------------------------------------------------------------------------------------------------------- Blender
def B(v):
    return (v[0], -v[2], v[1])


def patch_glb_alpha(path, mask_names):
    with open(path, "rb") as f:
        data = f.read()
    ln, _ = struct.unpack_from("<II", data, 12)
    js = json.loads(data[20:20 + ln])
    changed = False
    for m in js.get("materials", []):
        if any(m.get("name", "").startswith(n) for n in mask_names) and m.get("alphaMode") != "MASK":
            m["alphaMode"] = "MASK"
            m["alphaCutoff"] = 0.5
            changed = True
    if not changed:
        return
    nb = json.dumps(js, separators=(",", ":")).encode()
    nb += b" " * (-len(nb) % 4)
    rest = data[20 + ln:]
    with open(path, "wb") as f:
        f.write(data[:8] + struct.pack("<I", 12 + 8 + len(nb) + len(rest)) + struct.pack("<II", len(nb), 0x4E4F534A) + nb + rest)


def clear_scene():
    import bpy
    for o in list(bpy.data.objects):
        bpy.data.objects.remove(o)
    for m in list(bpy.data.meshes):
        bpy.data.meshes.remove(m)


def load_img(path, srgb):
    import bpy
    im = bpy.data.images.load(path)
    im.colorspace_settings.name = "sRGB" if srgb else "Non-Color"
    return im


def make_mat(name, albedo, orm, nrm, alpha=False, rough=1.0, metal=1.0):
    import bpy
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = load_img(albedo, True)
    nt.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
    if alpha:
        nt.links.new(t.outputs["Alpha"], bsdf.inputs["Alpha"])
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = load_img(orm, False)
    sp = nt.nodes.new("ShaderNodeSeparateColor")
    nt.links.new(t.outputs["Color"], sp.inputs["Color"])
    nt.links.new(sp.outputs["Green"], bsdf.inputs["Roughness"])
    nt.links.new(sp.outputs["Blue"], bsdf.inputs["Metallic"])
    t = nt.nodes.new("ShaderNodeTexImage")
    t.image = load_img(nrm, False)
    nm = nt.nodes.new("ShaderNodeNormalMap")
    nt.links.new(t.outputs["Color"], nm.inputs["Color"])
    nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    m.use_backface_culling = False
    return m


def make_obj(name, verts, faces, uvs, mat, coll=None):
    """verts (N,3) en coordenadas del motor; faces (F,3|4); uvs (N,2) por vertice (v de Blender, 1 = arriba)."""
    import bpy
    v = np.asarray(verts, np.float64)
    bv = np.stack([v[:, 0], -v[:, 2], v[:, 1]], 1)
    me = bpy.data.meshes.new(name)
    me.from_pydata(bv.tolist(), [], [list(map(int, f)) for f in faces])
    me.update()
    me.materials.append(mat)
    uvl = me.uv_layers.new(name="UVMap")
    u = np.asarray(uvs, np.float32)
    idx = np.array([l.vertex_index for l in me.loops])
    uvl.data.foreach_set("uv", u[idx].ravel())
    for p in me.polygons:
        p.use_smooth = True
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    return ob


def export_glb(path, objs, mask=()):
    import bpy
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=False, export_yup=True, export_texcoords=True,
                              export_normals=True, export_tangents=True, export_materials="EXPORT", export_image_format="AUTO", export_cameras=False,
                              export_lights=False, export_extras=True)
    patch_glb_alpha(path, mask)
    log(f"{os.path.basename(path)}: {os.path.getsize(path) // 1024} KB")


def terrain_height_fn():
    """Altura del terreno del GLB del mapa (rayos contra la malla 'terreno')."""
    import bpy
    from mathutils import Vector
    from mathutils.bvhtree import BVHTree
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=TERRAIN)
    new = [o for o in bpy.data.objects if o not in before]
    tr = [o for o in new if o.type == "MESH" and o.data.name.startswith("terreno") and not o.name.startswith("COL")]
    assert tr, [o.name for o in new][:10]
    ob = tr[0]
    mw = ob.matrix_world
    verts = [mw @ v.co for v in ob.data.vertices]
    tris = [tuple(p.vertices) for p in ob.data.polygons if len(p.vertices) == 3]
    bvh = BVHTree.FromPolygons([tuple(v) for v in verts], [list(p.vertices) for p in ob.data.polygons])
    for o in new:
        bpy.data.objects.remove(o)

    def h(x, z):
        hit = bvh.ray_cast(Vector((x, -z, 60.0)), Vector((0, 0, -1)), 120.0)
        return hit[0].z if hit[0] is not None else 0.0
    return h


def build_plaza_glb():
    import bpy
    clear_scene()
    ext = json.load(open(f"{OUT}/plaza_ext.json"))
    bx0, bx1, bz0, bz1 = ext["ext"]
    hf = terrain_height_fn()
    step = 0.25
    nx, nz = int(math.ceil((bx1 - bx0) / step)), int(math.ceil((bz1 - bz0) / step))
    xs = np.linspace(bx0, bx1, nx + 1)
    zs = np.linspace(bz0, bz1, nz + 1)
    verts, uvs = [], []
    for z in zs:
        for x in xs:
            verts.append((x, hf(x, z) + 0.03, z))
            uvs.append(((x - bx0) / (bx1 - bx0), 1 - (z - bz0) / (bz1 - bz0)))
    faces = []
    for j in range(nz):
        for i in range(nx):
            a = j * (nx + 1) + i
            faces.append((a, a + 1, a + 1 + nx + 1, a + nx + 1))     # a-b-c-d (z crece)
    mat = make_mat("plaza_suelo", f"{OUT}/plaza_albedo.png", f"{OUT}/plaza_orm.png", f"{OUT}/plaza_normal.png", alpha=True)
    ob = make_obj("plaza", verts, faces, uvs, mat)
    # normales hacia arriba: orientar caras (Blender: normal = +Z tras B()); si salen al reves se invierten
    bpy.context.view_layer.objects.active = ob
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    for f in bm.faces:
        if f.normal.z < 0:
            f.normal_flip()
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(ob.data)
    bm.free()
    export_glb(f"{OUT}/plaza.glb", [ob], mask=("plaza_suelo",))
    return hf



# ------------------------------------------------------------------------------------------------------------- tapa de alcantarilla
COVER_R = 1.06
COVER_TOP = 0.022
GR = [  # (radio, semiancho, profundidad, amplitud(theta))
    (0.945, 0.022, 0.014, lambda th: 1.0 + 0 * th),
    (0.665, 0.026, 0.015, lambda th: 0.45 + 0.55 * np.abs(np.sin(th)) ** 4),
    (0.320, 0.024, 0.014, lambda th: 0.55 + 0.45 * np.cos(th - 3.9)),
]
SEAMS = np.radians([48.0, 132.0, 228.0, 312.0])


def cover_h(r, th):
    """Altura (m) de la tapa en (r, theta): placa, borde biselado, anillos concentricos en relieve y juntas radiales de la corona."""
    h = np.full(np.broadcast(r, th).shape, COVER_TOP, np.float64)
    h = h + 0.006 * ((r > 0.955) & (r < 1.0))                     # corona exterior algo mas alta
    t = np.clip((r - 1.0) / 0.06, 0, 1)
    h = h - 0.03 * t * t                                          # bisel redondeado del borde
    for (c, w, d, amp) in GR:
        h = h - d * amp(th) * np.exp(-(((r - c) / w) ** 2))
    # anillo central elevado (disco interior)
    h = h + 0.004 * sstep((0.32 - r) / 0.02)
    for s0 in SEAMS:
        dth = np.angle(np.exp(1j * (th - s0)))
        h = h - 0.012 * np.exp(-((dth * r / 0.006) ** 2)) * ((r > 0.945) & (r < 1.0))
    return h


def cover_tex(S=2048, out=None):
    ppm = S / (2 * COVER_R)
    xs = (np.arange(S) + .5) / ppm - COVER_R
    X, Z = np.meshgrid(xs, xs)
    R = np.hypot(X, Z)
    TH = np.arctan2(Z, X)
    hgt = cover_h(R, TH)
    cav = np.zeros_like(hgt)
    # microrelieve de fundicion + rayas
    nz = lambda k, sc: NZ[k](X / sc + 7.3 * k, Z / sc - 3.1 * k)
    micro = 0.00035 * (nz(5, 0.004) - 0.5) + 0.0007 * (fbm(X / 0.03, Z / 0.03, 2, 3) - 0.5)
    sc1 = np.abs(np.sin(TH * 40 + 6 * nz(3, 0.2))) ** 40 * (nz(6, 0.08) > 0.62) * 0.0004     # rayas radiales
    pit = sstep((nz(7, 0.012) - 0.80) / 0.1)
    H = hgt + micro - sc1 - 0.0008 * pit
    hp = np.pad(H, 1, mode="edge")
    gx = (hp[1:-1, 2:] - hp[1:-1, :-2]) * ppm / 2
    gz = (hp[2:, 1:-1] - hp[:-2, 1:-1]) * ppm / 2
    nx_, ny_ = -gx, gz
    ln = np.sqrt(nx_ ** 2 + ny_ ** 2 + 1)
    normal = np.stack([nx_ / ln, ny_ / ln, 1 / ln], -1)
    # cavidad (AO): altura menos su paso bajo
    blur = PT.box(H, 7)
    cav = np.clip((blur - H) * 90, 0, 1)
    # albedo: hierro envejecido (gris pardo) con oxido, desgaste claro en lo elevado, suciedad/musgo en los surcos
    low = fbm(X / 0.25, Z / 0.25, 1, 4)
    rust = sstep((fbm(X / 0.12, Z / 0.12, 4, 4) - 0.55) / 0.2)
    base = np.array([0.30, 0.285, 0.265], np.float32)[None, None, :] * (0.88 + 0.28 * low)[..., None]
    base = base + (np.array([0.47, 0.32, 0.22], np.float32) - base) * (0.45 * rust)[..., None]
    sector = np.floor(((TH - SEAMS[0]) % (2 * math.pi)) / (math.pi / 2)) % 4
    base = base * (1 + 0.04 * (sector - 1.5))[..., None] * np.where(R > 0.945, 1.0, 1.0)[..., None]
    edge = sstep((np.clip(H - (COVER_TOP - 0.004), 0, 1) * 0 + (H - (COVER_TOP - 0.002))) / 0.004) * 0
    wear = sstep((nz(2, 0.02) - 0.55) / 0.3) * (0.4 + 0.6 * sstep((R - 0.9) / 0.1))
    base = base + (np.array([0.56, 0.53, 0.49], np.float32) - base) * (0.55 * wear)[..., None]
    base = base * (1 + 0.10 * (nz(5, 0.006) - 0.5))[..., None]
    dirtw = np.clip(cav * 1.5 + 0.5 * sstep((COVER_TOP - H - 0.012) / 0.01), 0, 1)
    gcol = np.array([0.09, 0.085, 0.07], np.float32)[None, None, :] * (0.7 + 0.6 * nz(4, 0.01))[..., None]
    gcol = gcol + (np.array([0.20, 0.26, 0.10], np.float32) - gcol) * (sstep((nz(1, 0.1) - 0.6) / 0.2) * 0.6)[..., None]
    base = base + (gcol - base) * (dirtw * 0.85)[..., None]
    base = base * (1 + 0.5 * np.clip(0.5 - np.clip(R, 0, 1), 0, 0.0))[..., None]
    alb = np.clip(base * np.array([1.0, 1.0, 1.0], np.float32)[None, None, :], 0, 1)
    rough = np.clip(0.62 + 0.25 * rust + 0.1 * (nz(6, 0.02) - 0.5) - 0.2 * wear + 0.15 * dirtw, 0.25, 0.95)
    metal = np.clip(0.30 * wear * (1 - rust) + 0.05, 0, 1)
    ao = np.clip(1 - 0.7 * cav - 0.2 * pit, 0, 1)
    k = GAIN[None, None, :] * 1.0
    rgba = np.zeros((S, S, 4), np.uint8)
    rgba[..., :3] = np.clip(alb * k * 255 + 0.5, 0, 255).astype(np.uint8)
    rgba[..., 3] = 255
    orm = np.stack([ao, rough, metal], -1)
    write_png(f"{OUT}/alcantarilla_albedo.png", rgba)
    write_png(f"{OUT}/alcantarilla_normal.png", np.clip((normal * 0.5 + 0.5) * 255 + 0.5, 0, 255).astype(np.uint8))
    write_png(f"{OUT}/alcantarilla_orm.png", np.clip(orm * 255 + 0.5, 0, 255).astype(np.uint8))
    log("textura de la tapa", S)


def build_cover_glb():
    import bpy
    clear_scene()
    hf = terrain_height_fn()
    cover_tex()
    NA = 192
    rad = np.unique(np.concatenate([np.linspace(0, COVER_R, 70)] + [np.linspace(c - 0.04, c + 0.04, 20) for (c, w, d, a) in GR] + [np.linspace(0.93, 1.0, 30), np.linspace(1.0, COVER_R, 12)]))
    rad = rad[(rad >= 0) & (rad <= COVER_R)]
    verts, uvs, faces = [], [], []

    def add(x, y, z):
        verts.append((x, y, z))
        uvs.append(((x + COVER_R) / (2 * COVER_R), 1 - (z + COVER_R) / (2 * COVER_R)))
        return len(verts) - 1
    c0 = add(0.0, float(cover_h(0.0, 0.0)), 0.0)
    ring = []
    ths = np.linspace(0, 2 * math.pi, NA, endpoint=False)
    for r in rad[1:]:
        ring.append([add(r * math.cos(t), float(cover_h(r, t)), r * math.sin(t)) for t in ths])
    for i in range(NA):
        faces.append((c0, ring[0][(i + 1) % NA], ring[0][i]))
    for k in range(len(ring) - 1):
        for i in range(NA):
            j = (i + 1) % NA
            faces.append((ring[k][i], ring[k][j], ring[k + 1][j], ring[k + 1][i]))
    # pared hasta 3 cm bajo el suelo
    low = [add(COVER_R * math.cos(t), -0.03, COVER_R * math.sin(t)) for t in ths]
    for i in range(NA):
        j = (i + 1) % NA
        faces.append((ring[-1][i], ring[-1][j], low[j], low[i]))
    mat = make_mat("alcantarilla_metal", f"{OUT}/alcantarilla_albedo.png", f"{OUT}/alcantarilla_orm.png", f"{OUT}/alcantarilla_normal.png")
    ob = make_obj("alcantarilla", verts, faces, uvs, mat)
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(ob.data)
    bm.free()
    export_glb(f"{OUT}/alcantarilla.glb", [ob])
    y = hf(COVER_C[0], COVER_C[1]) + 0.03
    log(f"alcantarilla: pos {COVER_C[0]:.3f} {y:.3f} {COVER_C[1]:.3f}")
    PR.emit_entity("alcantarilla", "obj/alcantarilla.glb", (COVER_C[0], y, COVER_C[1]))


# ------------------------------------------------------------------------------------------------------------- discos (macetas / tapas)
DISC_R = 0.37
DISC_H = 0.14
DISC_POS = [PR.remap_old(x, z, "S") for (x, z) in [(-4.30, -10.65), (-5.40, -6.55), (7.20, -5.30), (2.52, 5.55)]]    # medidos con la camara v1


def disc_profile():
    """(radio, altura) de la maceta: pared roja ligeramente conica, borde biselado, cara blanca hundida 1,5 cm."""
    return [(0.0, DISC_H - 0.016), (0.28, DISC_H - 0.016), (0.292, DISC_H - 0.002), (0.318, DISC_H), (0.345, DISC_H - 0.006), (0.356, DISC_H - 0.025),
            (0.364, DISC_H * 0.55), (DISC_R, 0.02), (DISC_R + 0.002, -0.03)]


def disc_tex(S=1024):
    ppm = S / (2 * DISC_R * 1.02)
    xs = (np.arange(S) + .5) / ppm - DISC_R * 1.02
    X, Z = np.meshgrid(xs, xs)
    R = np.hypot(X, Z)
    nz = lambda k, sc: NZ[k](X / sc + 5.1 * k, Z / sc - 2.9 * k)
    red = np.array([0.70, 0.20, 0.14], np.float32)
    white = np.array([0.88, 0.85, 0.78], np.float32)
    face = sstep((0.296 - R) / 0.006)
    col = red[None, None, :] * (0.85 + 0.3 * nz(1, 0.08))[..., None]
    col = col + (np.array([0.78, 0.30, 0.22], np.float32) - col) * (sstep((nz(2, 0.03) - 0.65) / 0.2) * 0.5)[..., None]     # desgaste claro
    wcol = white[None, None, :] * (0.92 + 0.14 * nz(3, 0.05))[..., None]
    col = col + (wcol - col) * face[..., None]
    # dos ranuras oscuras (capsulas) inclinadas ~ 15 grados respecto a la vertical, como la foto
    def capsule(cx, cz, ang, L, w):
        ca, sa = math.cos(ang), math.sin(ang)
        u = (X - cx) * ca + (Z - cz) * sa
        v = -(X - cx) * sa + (Z - cz) * ca
        d = np.hypot(np.clip(np.abs(u) - L / 2, 0, None), v) - w / 2
        return d
    ang = math.radians(-70)
    d1 = np.minimum(capsule(0.095, -0.115, ang, 0.20, 0.040), capsule(-0.105, 0.085, ang, 0.20, 0.040))
    slot = sstep(-d1 / 0.003 + 0.5)
    col = col + (np.array([0.20, 0.18, 0.17], np.float32) - col) * slot[..., None] * 0.9
    # suciedad en la base y moteado
    col = col * (0.9 + 0.2 * nz(4, 0.01))[..., None]
    col = col * (1 - 0.25 * sstep((R - 0.34) / 0.03))[..., None]
    h = -0.003 * slot + 0.0006 * (nz(5, 0.006) - 0.5)
    hp = np.pad(h, 1, mode="edge")
    gx = (hp[1:-1, 2:] - hp[1:-1, :-2]) * ppm / 2
    gz = (hp[2:, 1:-1] - hp[:-2, 1:-1]) * ppm / 2
    ln = np.sqrt(gx * gx + gz * gz + 1)
    normal = np.stack([-gx / ln, gz / ln, 1 / ln], -1)
    rough = np.clip(0.55 + 0.2 * (nz(6, 0.02) - 0.5) + 0.2 * (1 - face), 0.3, 0.95)
    rgba = np.zeros((S, S, 4), np.uint8)
    rgba[..., :3] = np.clip(np.clip(col, 0, 1) * GAIN * 255 + 0.5, 0, 255).astype(np.uint8)
    rgba[..., 3] = 255
    write_png(f"{OUT}/disco_albedo.png", rgba)
    write_png(f"{OUT}/disco_normal.png", np.clip((normal * 0.5 + 0.5) * 255 + 0.5, 0, 255).astype(np.uint8))
    write_png(f"{OUT}/disco_orm.png", np.clip(np.stack([np.ones_like(rough) * 0.95, rough, np.zeros_like(rough)], -1) * 255 + 0.5, 0, 255).astype(np.uint8))


def build_disc_glb():
    import bpy
    clear_scene()
    disc_tex()
    NA = 64
    prof = disc_profile()
    verts, uvs, faces = [], [], []
    S2 = DISC_R * 1.02

    def add(x, y, z):
        verts.append((x, y, z))
        uvs.append(((x + S2) / (2 * S2), 1 - (z + S2) / (2 * S2)))
        return len(verts) - 1
    ths = np.linspace(0, 2 * math.pi, NA, endpoint=False)
    c0 = add(0.0, prof[0][1], 0.0)
    rings = [[add(r * math.cos(t), h, r * math.sin(t)) for t in ths] for (r, h) in prof[1:]]
    for i in range(NA):
        faces.append((c0, rings[0][(i + 1) % NA], rings[0][i]))
    for k in range(len(rings) - 1):
        for i in range(NA):
            j = (i + 1) % NA
            faces.append((rings[k][i], rings[k][j], rings[k + 1][j], rings[k + 1][i]))
    mat = make_mat("disco_maceta", f"{OUT}/disco_albedo.png", f"{OUT}/disco_orm.png", f"{OUT}/disco_normal.png")
    ob = make_obj("disco", verts, faces, uvs, mat)
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(ob.data)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(ob.data)
    bm.free()
    export_glb(f"{OUT}/disco.glb", [ob])
    hf = terrain_height_fn()
    for i, (x, z) in enumerate(DISC_POS):
        log(f"disco_{i + 1}: pos {x:.3f} {hf(x, z):.3f} {z:.3f}")
        PR.emit_entity(f"disco_{i + 1}", "obj/disco.glb", (x, hf(x, z), z))


if STAGE in ("tex", "all"):
    main_tex()
if STAGE in ("mesh", "all"):
    build_plaza_glb()
if STAGE in ("cover", "all"):
    build_cover_glb()
if STAGE in ("discs", "all"):
    build_disc_glb()
