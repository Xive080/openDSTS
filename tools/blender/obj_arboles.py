"""Arboles y vegetacion del mapa claro_completo (replica de la foto, sin alfa).

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/uploads \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_arboles.py -- [clave=valor ...]
Claves (las de make_map.py: out= ref= seed= ...) y  only=forest|veg  (por defecto, ambos).
Salidas: claro_bosque.glb (arboles: copa de hojas opacas + tronco + aro rojo de mulch + COL_troncos)
         claro_vegetacion.glb (arbustos y matas de relleno).

Por que sin alfa: las copas del juego eran tarjetas con alfa (alpha-test + alpha-to-coverage); el borde de las tarjetas dejaba
motas blancas/ruido de pixel (RGB blanco del fondo de la textura mezclado por los mips y alfa suavizado por fwidth).
Aqui la copa es geometria opaca: ~3000 hojas de 4 triangulos sobre una superficie de lobulos (campo suave), 4 capas de
profundidad (las interiores oscuras = oclusion), normales de copa = mezcla de la normal de la hoja con la normal radial de la
copa (sombreado suave de cupula) y color de hoja por paleta (atlas 16 variantes x 8 niveles de brillo, vena + punta
amarillenta = translucidez falsa). Sin dientes: el contorno lo da la geometria, no un recorte de textura.
Reutiliza el mundo/foto de make_map.py (import, sin editarlo).
"""
import math
import os
import sys

import bpy
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import make_map as MM  # noqa: E402  (solo import: el bloque __main__ de make_map no se ejecuta)

PR, W, B = MM.PR, MM.W, MM.B
ARGS = MM.ARGS
ONLY = ARGS.get("only", "")
LEAF_N = int(ARGS.get("leaves", 2600))
LEAF_TINT = np.array([float(v) for v in ARGS.get("tint", "0.80,0.78,0.60").split(",")], np.float32)      # correccion por canal frente a la foto (medias de copa 47,63,31)
GREEN = float(ARGS.get("green", 2.1))       # factor de brillo global de la paleta (ajuste frente a la foto)

# ---------------------------------------------------------------------------------------------------------------
# Paleta de hojas: atlas NV variantes (columnas) x NL niveles de brillo (filas); cada celda es una hoja con vena y punta
# ---------------------------------------------------------------------------------------------------------------
NV, NL, TS = 16, 8, 32


def make_palette(seed=3, tint=(1.0, 1.0, 1.0)):
    rg = np.random.default_rng(seed)
    atlas = np.zeros((NL * TS, NV * TS, 4), np.float32)
    atlas[..., 3] = 1
    yy, xx = np.mgrid[0:TS, 0:TS]
    x = (xx + 0.5) / TS - 0.5
    y = (yy + 0.5) / TS
    base_rgb = np.array([0.135, 0.22, 0.045]) * GREEN * 0.78 * LEAF_TINT       # sRGB: verde medio oscuro (mediana foto 51,71,34 con luz)
    for j in range(NV):
        hue = rg.uniform(-1, 1)
        col = base_rgb * np.array([1 + 0.28 * hue, 1 + 0.10 * rg.uniform(-1, 1), 1 - 0.30 * hue]) * np.array(tint)
        for i in range(NL):
            lv = i / (NL - 1)
            br = 0.45 + 1.05 * lv ** 1.25                    # niveles: interior muy oscuro -> hoja soleada clara
            vein = np.exp(-(x / 0.05) ** 2) * (0.25 + 0.75 * y)
            edge = np.clip(np.abs(x) * 2.0, 0, 1) ** 2
            shade = 1.0 + 0.16 * vein - 0.20 * edge + 0.18 * y ** 2
            c = col[None, None, :] * br * shade[..., None]
            # translucidez falsa: punta/borde amarillento en los niveles claros
            c = c + np.array([0.05, 0.055, -0.01]) * (y ** 2 * lv ** 1.5)[..., None]
            atlas[i * TS:(i + 1) * TS, j * TS:(j + 1) * TS, :3] = np.clip(c, 0, 1)
    return atlas


def tile_uv(var, lvl, lx, ly):
    """UV (u,v) dentro de la celda (var,lvl) para coordenadas locales de hoja lx in [-.5,.5], ly in [0,1]."""
    inset = 2.0 / TS
    u = (var + inset + (lx + 0.5) * (1 - 2 * inset)) / NV
    v = (lvl + inset + ly * (1 - 2 * inset)) / NL
    return u, v



# ---------------------------------------------------------------------------------------------------------------
# Textura de follaje denso (nucleo de la copa): hojas pequenas solapadas, pintadas en 3 capas, con mapa de normales
# ---------------------------------------------------------------------------------------------------------------
def foliage_tex(size=512, seed=21, nleaves=(1100, 900, 800), llen=(26, 42), tint=(1.0, 1.0, 1.0)):
    rg = np.random.default_rng(seed)
    col = np.zeros((size, size, 3), np.float32)
    col[:] = np.array([0.035, 0.06, 0.02])           # huecos oscuros entre hojas
    hgt = np.zeros((size, size), np.float32)
    base = np.array([0.15, 0.245, 0.05]) * GREEN * np.array(tint) * LEAF_TINT
    for layer, nl in enumerate(nleaves):
        lb = 0.40 + 0.42 * layer                     # capas superiores mas claras
        for _ in range(nl):
            cx, cy = rg.uniform(0, size, 2)
            th = rg.uniform(0, 2 * np.pi)
            L = rg.uniform(*llen)
            Wd = L * rg.uniform(0.50, 0.68)
            R = int(L * 0.75) + 2
            ix = (np.arange(-R, R + 1) + int(cx)) % size
            iy = (np.arange(-R, R + 1) + int(cy)) % size
            gx, gy = np.meshgrid(np.arange(-R, R + 1) - (cx - int(cx)), np.arange(-R, R + 1) - (cy - int(cy)))
            ca, sa = math.cos(th), math.sin(th)
            u = gx * ca + gy * sa            # a lo largo de la hoja (0 base .. L punta)
            v = -gx * sa + gy * ca
            t = (u + L * 0.5) / L
            hw = 0.5 * Wd * np.sin(np.pi * np.clip(t, 0, 1) ** 0.8)
            inside = (t > 0) & (t < 1) & (np.abs(v) < hw)
            if not inside.any():
                continue
            vein = np.exp(-(v / 1.1) ** 2)
            shade = (0.80 + 0.50 * t ** 1.5 + 0.25 * vein - 0.40 * (np.abs(v) / np.maximum(hw, 1e-3)) ** 2) * lb * rg.uniform(0.7, 1.3)
            jit = np.array([1 + 0.22 * rg.uniform(-1, 1), 1 + 0.06 * rg.uniform(-1, 1), 1 - 0.25 * rg.uniform(-1, 1)])
            c = base[None, None, :] * jit * shade[..., None]
            h = (layer * 0.5 + 0.35 * (1 - (np.abs(v) / np.maximum(hw, 1e-3)) ** 2) + 0.2 * t) * 1.0
            sub = np.ix_(iy, ix)
            cc = col[sub]
            hh = hgt[sub]
            cc[inside] = c[inside]
            hh[inside] = h[inside]
            col[sub] = cc
            hgt[sub] = hh
    # mapa de normales (OpenGL, tileable) desde la altura
    k = 1.6
    dx = (np.roll(hgt, -1, 1) - np.roll(hgt, 1, 1)) * 0.5 * k * 6
    dy = (np.roll(hgt, -1, 0) - np.roll(hgt, 1, 0)) * 0.5 * k * 6
    nn = np.stack([-dx, -dy, np.ones_like(dx)], -1)
    nn /= np.linalg.norm(nn, axis=-1, keepdims=True)
    nrm = np.ones((size, size, 4), np.float32)
    nrm[..., :3] = nn * 0.5 + 0.5
    alb = np.ones((size, size, 4), np.float32)
    alb[..., :3] = np.clip(col, 0, 1)
    return alb, nrm

# ---------------------------------------------------------------------------------------------------------------
# Copa: campo suave de lobulos
# ---------------------------------------------------------------------------------------------------------------
class Crown:
    def __init__(self, seed, nlobes=8, spread=0.46, rmin=0.45, rmax=0.62, squash=0.86, cy=0.0):
        rg = np.random.default_rng(seed)
        self.rg = rg
        a = rg.uniform(0, 2 * np.pi, nlobes)
        d = spread * np.sqrt(rg.uniform(0.05, 1, nlobes))
        self.c = np.stack([d * np.cos(a), rg.uniform(-0.12, 0.42, nlobes) + cy, d * np.sin(a)], 1)
        self.c[0] = (0, 0.18 + cy, 0)
        self.r = rg.uniform(rmin, rmax, nlobes)
        self.r[0] = rmax * 1.5
        self.sq = squash
        self.k = 9.0

    def field(self, p):
        q = (p[:, None, :] - self.c[None]) * np.array([1, 1 / self.sq, 1])
        d = np.linalg.norm(q, axis=2) - self.r[None]
        return -np.log(np.exp(-self.k * d).sum(1)) / self.k

    def normal(self, p, e=0.01):
        g = np.stack([(self.field(p + np.eye(3)[i] * e) - self.field(p - np.eye(3)[i] * e)) for i in range(3)], 1)
        return g / np.maximum(np.linalg.norm(g, axis=1, keepdims=True), 1e-9)

    def sample_surface(self, n):
        """n puntos sobre la superficie f=0 (rechazo sobre las esferas de los lobulos) y su normal."""
        out = []
        have = 0
        while have < n:
            m = n * 3
            i = self.rg.integers(0, len(self.r), m)
            dr = self.rg.normal(size=(m, 3))
            dr /= np.linalg.norm(dr, axis=1, keepdims=True)
            dr[:, 1] *= self.sq
            p = self.c[i] + dr * self.r[i][:, None]
            f = self.field(p)
            ok = (np.abs(f) < 0.05) & (p[:, 1] > -0.66)
            p = p[ok]
            out.append(p)
            have += len(p)
        p = np.concatenate(out)[:n]
        # proyecta sobre f=0 (2 pasos de Newton)
        for _ in range(2):
            f = self.field(p)
            nn = self.normal(p)
            p = p - nn * f[:, None]
        return p, self.normal(p)


def build_leaves(crown, n, size, rg, depth_layers=(0.0, 0.0, 0.0, 0.07, 0.15, 0.28, 0.45), light=(0.3, 0.9, 0.35)):
    """Devuelve (V, F, UV, N) de n hojas de 4 vertices / 2 triangulos."""
    p, nrm = crown.sample_surface(n)
    L = np.asarray(depth_layers)
    dep = L[rg.integers(0, len(L), n)] * rg.uniform(0.7, 1.2, n)
    p = p - nrm * dep[:, None]
    # eje largo: tangente aleatoria + algo de radial (la hoja asoma de la copa y rompe el contorno); normal de la hoja = perpendicular
    tg = rg.normal(size=(n, 3))
    tg -= nrm * (tg * nrm).sum(1, keepdims=True)
    tg /= np.linalg.norm(tg, axis=1, keepdims=True)
    a = tg * 0.78 + nrm * rg.uniform(0.25, 0.8, n)[:, None] + np.array([0, -0.12, 0])
    a /= np.linalg.norm(a, axis=1, keepdims=True)
    wd = np.cross(a, nrm)
    wd /= np.linalg.norm(wd, axis=1, keepdims=True)
    ln = np.cross(wd, a)
    ln /= np.linalg.norm(ln, axis=1, keepdims=True)
    s = (rg.uniform(0.75, 1.3, n) * size)[:, None]
    base = p - a * s * 0.40
    local = np.array([(0, 0), (-0.5, 0.40), (0.5, 0.40), (0, 1.0)])    # base, L, R, punta (2 triangulos)
    V = np.zeros((n, 4, 3))
    for k, (lx, ly) in enumerate(local):
        V[:, k] = base + a * (s * ly) + wd * (s * 0.62 * lx)
    # normales de copa: 70 % radial + 30 % de la hoja -> sombreado suave de cupula
    sh = nrm * 0.70 + ln * 0.30
    sh /= np.linalg.norm(sh, axis=1, keepdims=True)
    N = np.repeat(sh[:, None, :], 4, 1)
    # nivel de brillo: profundidad (AO) + orientacion al cielo + ruido
    sky = np.clip(nrm[:, 1] * 0.5 + 0.5, 0, 1)
    depth_n = np.clip(dep / 0.22, 0, 1)
    lv = (1 - depth_n) ** 0.8 * (0.55 + 0.45 * sky) + rg.normal(size=n) * 0.10
    lvl = np.clip(np.round(lv * (NL - 1)), 0, NL - 1).astype(int)
    var = rg.integers(0, NV, n)
    UV = np.zeros((n, 4, 2))
    for k, (lx, ly) in enumerate(local):
        u, v = tile_uv(var, lvl, lx, ly)
        UV[:, k, 0], UV[:, k, 1] = u, v
    F = np.array([[0, 1, 3], [0, 3, 2]])
    idx = (np.arange(n)[:, None, None] * 4 + F[None]).reshape(-1, 3)
    return V.reshape(-1, 3), idx, UV.reshape(-1, 2), N.reshape(-1, 3)


def icosphere(sub):
    t = (1 + 5 ** 0.5) / 2
    v = [(-1, t, 0), (1, t, 0), (-1, -t, 0), (1, -t, 0), (0, -1, t), (0, 1, t), (0, -1, -t), (0, 1, -t), (t, 0, -1), (t, 0, 1), (-t, 0, -1), (-t, 0, 1)]
    f = [(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11), (1, 5, 9), (5, 11, 4), (11, 10, 2), (10, 7, 6), (7, 1, 8), (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9),
         (4, 9, 5), (2, 4, 11), (6, 2, 10), (8, 6, 7), (9, 8, 1)]
    v = [np.array(x, float) / np.linalg.norm(x) for x in v]
    for _ in range(sub):
        cache = {}
        nf = []

        def mid(a, b):
            k = (min(a, b), max(a, b))
            if k not in cache:
                m = v[a] + v[b]
                v.append(m / np.linalg.norm(m))
                cache[k] = len(v) - 1
            return cache[k]
        for a, b, c in f:
            ab, bc, ca = mid(a, b), mid(b, c), mid(c, a)
            nf += [(a, ab, ca), (b, bc, ab), (c, ca, bc), (ab, bc, ca)]
        f = nf
    return np.array(v), np.array(f)


tex_m = 1.5


def lobe_blobs(crown, sub, rg, shrink=1.0, rough=0.10, tile=(0, 3)):
    """Icoesferas deformadas por lobulo (nucleo oscuro o copa lejana). Devuelve V,F,UV,N."""
    iv, ifc = icosphere(sub)
    Vs, Fs, Ns = [], [], []
    for c, r in zip(crown.c, crown.r):
        d = 1 + rough * (rg.random(len(iv)) - 0.5) * 2
        pos = c + iv * np.array([1, crown.sq, 1]) * (r * shrink * d)[:, None]
        Vs.append(pos)
        Ns.append(iv / np.array([1, crown.sq, 1]))
        Fs.append(ifc + sum(len(x) for x in Vs[:-1]))
    V = np.concatenate(Vs)
    N = np.concatenate(Ns)
    N /= np.linalg.norm(N, axis=1, keepdims=True)
    F = np.concatenate(Fs)
    if tile is None:            # nucleo texturado: vertices por cara + UV triplanar (la textura es estadistica, no se nota la costura)
        Vf, Nf = V[F].reshape(-1, 3), N[F].reshape(-1, 3)
        fn = np.cross(V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]])
        ax = np.abs(fn).argmax(1)
        axl = np.repeat(ax, 3)
        k = 1.0 / tex_m
        uu = np.where(axl == 0, Vf[:, 2], Vf[:, 0]) * k
        vv = np.where(axl == 1, Vf[:, 2], Vf[:, 1]) * k
        return Vf, np.arange(len(Vf)).reshape(-1, 3), np.stack([uu, vv], 1), Nf
    u, v = tile_uv(np.full(len(V), tile[0]), np.full(len(V), tile[1]), 0.0, 0.5)
    return V, F, np.stack([u, v], 1), N


# ---------------------------------------------------------------------------------------------------------------
# Tronco, aro rojo y mulch
# ---------------------------------------------------------------------------------------------------------------
def tube(p0, p1, r0, r1, seg=7, vscale=1.0, vo=0.0):
    d = p1 - p0
    ln = np.linalg.norm(d)
    d = d / ln
    t = np.cross(d, [0, 0, 1.0])
    if np.linalg.norm(t) < 1e-3:
        t = np.cross(d, [1.0, 0, 0])
    t /= np.linalg.norm(t)
    b = np.cross(d, t)
    V, N, UV = [], [], []
    for ring, (p, r) in enumerate(((p0, r0), (p1, r1))):
        for i in range(seg + 1):
            a = 2 * math.pi * i / seg
            dirv = t * math.cos(a) + b * math.sin(a)
            V.append(p + dirv * r)
            N.append(dirv)
            UV.append((i / seg, vo + ring * ln * vscale))
    F = []
    for i in range(seg):
        a, b_, c, d_ = i, i + 1, i + seg + 1, i + seg + 2
        F += [(a, c, b_), (b_, c, d_)]
    return np.array(V), np.array(F), np.array(UV), np.array(N)


def trunk_geometry(crown, hc, rg):
    """Tronco fino que se abre en 3 ramas hacia la copa (visibles entre las hojas)."""
    parts = []
    top = np.array([0.0, hc * 0.52, 0.0])
    lean = rg.normal(size=2) * 0.03
    parts.append(tube(np.array([0, 0, 0.0]), np.array([lean[0], top[1] * 0.55, lean[1]]), 0.060, 0.050))
    mid = np.array([lean[0], top[1] * 0.55, lean[1]])
    parts.append(tube(mid, top + np.array([lean[0] * 2, 0, lean[1] * 2]), 0.050, 0.040))
    top = top + np.array([lean[0] * 2, 0, lean[1] * 2])
    for k in range(3):
        a = rg.uniform(0, 2 * np.pi) + k * 2.09
        e = top + np.array([math.cos(a) * 0.45, rg.uniform(0.35, 0.6), math.sin(a) * 0.45])
        parts.append(tube(top, e, 0.035, 0.012, seg=5))
    return merge(parts)


def merge(parts):
    V, F, UV, N = [], [], [], []
    off = 0
    for (v, f, uv, n) in parts:
        V.append(v)
        F.append(f + off)
        UV.append(uv)
        N.append(n)
        off += len(v)
    return np.concatenate(V), np.concatenate(F), np.concatenate(UV), np.concatenate(N)


def ring_geometry(r_out=0.24, r_in=0.17, h=0.075, seg=20):
    """Aro rojo (borde bajo) y disco interior de mulch gris pardo."""
    ring_v, ring_f, ring_uv, ring_n = [], [], [], []
    prof = [(r_in, h * 0.2), (r_in, h), (r_out, h), (r_out, 0.0)]        # perfil radial (r, y)
    nrm = [(0, 1), (0, 1), (1, 0), (1, 0)]
    for i in range(seg + 1):
        a = 2 * math.pi * i / seg
        for (r, y), (nr, ny) in zip(prof, nrm):
            ring_v.append((math.cos(a) * r, y, math.sin(a) * r))
            ring_n.append((math.cos(a) * nr, ny, math.sin(a) * nr))
            ring_uv.append((i / seg * 4, y * 4))
    rf = []
    for i in range(seg):
        for k in range(3):
            a, b = i * 4 + k, (i + 1) * 4 + k
            rf += [(a, b, a + 1), (b, b + 1, a + 1)]
    ring = (np.array(ring_v), np.array(rf), np.array(ring_uv), np.array(ring_n))
    # disco de mulch
    mv = [(0, h * 0.35, 0)] + [(math.cos(2 * math.pi * i / seg) * r_in, h * 0.2, math.sin(2 * math.pi * i / seg) * r_in) for i in range(seg)]
    mf = [(0, 1 + i, 1 + (i + 1) % seg) for i in range(seg)]
    muv = [(0.5, 0.5)] + [(0.5 + 0.5 * math.cos(2 * math.pi * i / seg), 0.5 + 0.5 * math.sin(2 * math.pi * i / seg)) for i in range(seg)]
    mulch = (np.array(mv), np.array(mf), np.array(muv), np.tile([0, 1.0, 0], (len(mv), 1)))
    return ring, mulch


# ---------------------------------------------------------------------------------------------------------------
# Materiales y mallas Blender
# ---------------------------------------------------------------------------------------------------------------
_MATS = {}


def noise_tex(name, base, amp, seed, size=256, grain=1):
    rg = np.random.default_rng(seed)
    g = rg.random((size // grain, size // grain, 1)).astype(np.float32)
    if grain > 1:
        g = np.repeat(np.repeat(g, grain, 0), grain, 1)
    a = np.ones((size, size, 4), np.float32)
    a[..., :3] = np.clip(np.array(base, np.float32)[None, None] * (1 + amp * (g - 0.5) * 2), 0, 1)
    return MM.new_img(name, a)


def materials():
    if _MATS:
        return _MATS
    pal = make_palette()
    _MATS["leaf"] = MM.make_mat("copa_hojas", base=MM.new_img("paleta_hojas", pal), rough=0.82)
    _MATS["leaf_b"] = MM.make_mat("copa_arbusto", base=MM.new_img("paleta_arbusto", make_palette(5, (1.06, 1.02, 0.80))), rough=0.85)
    fa, fn_ = foliage_tex()
    _MATS["core"] = MM.make_mat("copa_follaje", base=MM.new_img("follaje_c", fa), nrm=MM.new_img("follaje_n", fn_, False), rough=0.85)
    fa2, fn2 = foliage_tex(seed=33, tint=(1.08, 1.02, 0.80))
    _MATS["core_b"] = MM.make_mat("arbusto_follaje", base=MM.new_img("follaje_b_c", fa2), nrm=MM.new_img("follaje_b_n", fn2, False), rough=0.85)
    tc = MM.new_img("trunk_c", MM.load_png("trunk_03_c"))
    tn = MM.new_img("trunk_n", MM.load_png("trunk_03_n"), False)
    to = MM.new_img("trunk_orm", MM.orm_from_rm(MM.load_png("trunk_03_rm")), False)
    _MATS["trunk"] = MM.make_mat("tronco", base=tc, orm=to, nrm=tn)
    _MATS["ring"] = MM.make_mat("aro_rojo", base=noise_tex("aro_c", (0.45, 0.075, 0.05), 0.35, 11, 256, 4), rough=0.7)
    _MATS["mulch"] = MM.make_mat("mulch", base=noise_tex("mulch_c", (0.20, 0.17, 0.13), 0.55, 12, 256, 2), rough=0.95)
    return _MATS


def make_blender_mesh(name, V, F, UV, N, fm, mats):
    V = np.asarray(V, np.float64)
    b = np.stack([V[:, 0], -V[:, 2], V[:, 1]], 1)
    me = bpy.data.meshes.new(name)
    me.from_pydata(b.tolist(), [], np.asarray(F).tolist())
    me.update()
    for m in mats:
        me.materials.append(m)
    me.polygons.foreach_set("material_index", np.asarray(fm, np.int32))
    me.shade_smooth()
    lv = np.empty(len(me.loops), np.int32)
    me.loops.foreach_get("vertex_index", lv)
    layer = me.uv_layers.new(name="UVMap")
    layer.data.foreach_set("uv", np.asarray(UV, np.float32)[lv].ravel())
    nn = np.asarray(N, np.float64)
    nb = np.stack([nn[:, 0], -nn[:, 2], nn[:, 1]], 1)
    me.normals_split_custom_set_from_vertices(nb.tolist())
    return me


def assemble(name, groups, mats):
    """groups: lista de (V,F,UV,N,indice_de_material)."""
    V, F, UV, N, FM = [], [], [], [], []
    off = 0
    for (v, f, uv, n, mi) in groups:
        V.append(v)
        F.append(f + off)
        UV.append(uv)
        N.append(n)
        FM.append(np.full(len(f), mi))
        off += len(v)
    return make_blender_mesh(name, np.concatenate(V), np.concatenate(F), np.concatenate(UV), np.concatenate(N), np.concatenate(FM), mats)


CROWN_K = float(ARGS.get("crown", 1.0))
HC = 1.4      # altura del centro de la copa (plantilla, radio de copa = 1)


def tree_templates():
    M = materials()
    mats = [M["leaf"], M["trunk"], M["ring"], M["mulch"], M["core"]]
    T = {}
    ring, mulch = ring_geometry()
    for key in range(6):
        big = key >= 4
        cr = Crown(100 + key, nlobes=26 + 2 * (key % 3), spread=0.74, rmin=0.25, rmax=0.38, squash=0.95)
        rg = np.random.default_rng(200 + key)
        # coloca el centro de la copa a HC
        def up(g, dy=HC):
            v = g[0].copy()
            v[:, 1] += dy
            return (v,) + g[1:]
        lv, lf, luv, ln = build_leaves(cr, int(LEAF_N * (1.8 if big else 1.0)), 0.095 if big else 0.14, rg, depth_layers=(0.0, 0.0, 0.0, 0.0, 0.05, 0.1, 0.18))
        cv, cf, cuv, cn = lobe_blobs(cr, 1, rg, shrink=0.94, rough=0.03, tile=None)
        near = [(*up((lv, lf, luv, ln))[:1], lf, luv, ln, 0), (*up((cv, cf, cuv, cn))[:1], cf, cuv, cn, 4)]
        tv = trunk_geometry(cr, HC, rg)
        trunk = (tv[0], tv[1], tv[2], tv[3], 1)
        rv = (ring[0], ring[1], ring[2], ring[3], 2)
        mv = (mulch[0], mulch[1], mulch[2], mulch[3], 3)
        near_me = assemble(f"arbol_{key}_cerca", near + [trunk, rv, mv], mats)
        # medio: 30 % de hojas, mas grandes
        rg2 = np.random.default_rng(300 + key)
        mlv, mlf, mluv, mln = build_leaves(cr, int(LEAF_N * (0.65 if big else 0.5)), 0.13 if big else 0.18, rg2, depth_layers=(0.0, 0.05, 0.1))
        mid = [(*up((mlv, mlf, mluv, mln))[:1], mlf, mluv, mln, 0), (*up((cv, cf, cuv, cn))[:1], cf, cuv, cn, 4), trunk, rv, mv]
        mid_me = assemble(f"arbol_{key}_medio", mid, mats)
        # lejos: lobulos rugosos (icoesferas) + tronco
        fv, ff, fuv, fn = lobe_blobs(cr, 1, np.random.default_rng(400 + key), shrink=1.0, rough=0.10, tile=None)
        far = [(*up((fv, ff, fuv, fn))[:1], ff, fuv, fn, 4), trunk]
        far_me = assemble(f"arbol_{key}_lejos", far, mats)
        T[key] = (near_me, mid_me, far_me)
        print(f"[arboles] copa {key}: cerca {len(near_me.polygons)} tri, medio {len(mid_me.polygons)}, lejos {len(far_me.polygons)}")
    return T


def bush_templates():
    M = materials()
    mats = [M["leaf_b"], M["core_b"]]
    out = []
    for key in range(3):
        cr = Crown(500 + key, nlobes=4, spread=0.38, rmin=0.40, rmax=0.55, squash=0.62)
        rg = np.random.default_rng(600 + key)
        lv, lf, luv, ln = build_leaves(cr, 500, 0.13, rg, depth_layers=(0.0, 0.0, 0.05, 0.1))
        cv, cf, cuv, cn = lobe_blobs(cr, 2, rg, shrink=0.94, rough=0.04, tile=None)
        dy = 0.38
        lv[:, 1] += dy
        cv[:, 1] += dy
        out.append(assemble(f"arbusto_{key}", [(lv, lf, luv, ln, 0), (cv, cf, cuv, cn, 1)], mats))
    return out


# ---------------------------------------------------------------------------------------------------------------
# Colocacion (discos sobre la mascara de arboles de la foto)
# ---------------------------------------------------------------------------------------------------------------
RMIN_PX = 27


def tree_discs(minr_px=13, rcap=62, zero=0.72, pad=8):
    """Discos greedy sobre la mascara de arboles (transformada de distancia). La mascara se extiende replicando el borde de la
    foto (los arboles cortados por el marco continuan fuera de el)."""
    out = []
    K = 5
    for h in "NS":
        m = W.photo.cls[h]["tree"].copy()
        if h == "N":
            m[170:410, 110:520] = False      # casas, cobertizo y su arco verde
        m = m[:PR.HN // K * K, :PR.W // K * K]
        small = m.reshape(m.shape[0] // K, K, m.shape[1] // K, K).mean((1, 3)) > 0.55
        small = np.pad(small, pad, mode="edge")
        D = np.zeros(small.shape, np.int32)
        cur = small
        while cur.any():
            D += cur
            cur = MM.erode(cur)
        DS = MM.PR.box_blur(D.astype(np.float32), 2)
        gy_, gx_ = np.gradient(DS.astype(np.float32))
        yy, xx = np.mgrid[:D.shape[0], :D.shape[1]]
        while True:
            i = int(D.argmax())
            r = int(D.flat[i])
            if r * K < minr_px:
                break
            cy, cx = divmod(i, D.shape[1])
            re = min(r, rcap // K)
            u, v = (cx - pad) * K + K / 2, (cy - pad) * K + K / 2
            # discos pequenos del borde (restos del greedy): crecen a RMIN_PX desplazandose hacia el interior de la mascara
            # (gradiente de la distancia), para no dibujar un seto de copas minusculas donde la foto tiene copas grandes
            if re * K < RMIN_PX:
                g = np.array([gx_[cy, cx], gy_[cy, cx]])
                if np.linalg.norm(g) > 1e-3:
                    g /= np.linalg.norm(g)
                    u, v = u + g[0] * (RMIN_PX - re * K), v + g[1] * (RMIN_PX - re * K)
                rout = RMIN_PX
            else:
                rout = re * K
            # Las capturas N y S no coinciden exactamente en su solape (filas N>520 = S<100): se colocan los arboles de ambas
            # (en cada vista los suyos quedan donde la foto los muestra; en la otra se solapan con los de esa vista).
            vmin, vmax = (-0.25 * re * K, PR.HN + 0.25 * re * K) if h == "N" else (4, PR.HN + 0.25 * re * K)
            if -0.25 * re * K <= u < PR.W + 0.25 * re * K and vmin <= v < vmax:
                out.append((h, u, v, max(rout, minr_px)))
            D[(yy - cy) ** 2 + (xx - cx) ** 2 < (zero * re) ** 2] = 0
    return out


def build_forest(T, bushes, rng):
    COL_F = MM.COL_F
    trunks = []
    k = 0
    discs = tree_discs()
    for (h, u, v, rpx) in discs:
        s = 0.8
        for _ in range(5):
            P0 = MM.gnd(u, v, h, plane=s * HC)
            P1 = MM.gnd(u + rpx, v, h, plane=s * HC)
            s = float(np.clip(abs(P1[0] - P0[0]) / 0.82 * CROWN_K, 0.30, 1.7))
        P0 = MM.gnd(u, v, h, plane=s * HC)
        o = bpy.data.objects.new(f"arbol_{k:03d}", T[(4 + int(rng.integers(2))) if s > 1.2 else int(rng.integers(4))][0 if rpx >= 20 else 1])
        COL_F.objects.link(o)
        y = float(MM.height(P0[0], P0[2])) - 0.03
        o.location = B((float(P0[0]), y, float(P0[2])))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (s, s, s * rng.uniform(0.92, 1.08))
        trunks.append((float(P0[0]), y, float(P0[2]), 0.1 * s))
        k += 1
    n_photo = k
    # anillo exterior (no visible): LOD medio/lejano, como make_map
    pts = []
    for _ in range(9000):
        x = rng.uniform(W.x0 - 30, W.x1 + 30)
        z = rng.uniform(W.z0 - 30, W.z1 + 30)
        d = float(MM.outside_d(x, z))
        if d < 0.5 or d > 30:
            continue
        vis = False
        for hh in "NS":
            (pp, zc), = [PR.project(np.array([[x, 1.5, z]]), MM.cam_target(hh))]
            if zc[0] > 0 and -260 < pp[0, 0] < PR.W + 260 and -260 < pp[0, 1] < PR.HN + 260:
                vis = True
        if vis or z > W.z1 + 2.5 or any((x - px) ** 2 + (z - pz) ** 2 < 8.5 for (px, pz) in pts):    # z>: junto al ojo de la camara Sur (ver crown cercano)
            continue
        pts.append((x, z))
        if len(pts) >= 230:
            break
    for (x, z) in pts:
        d = float(MM.outside_d(x, z))
        o = bpy.data.objects.new(f"arbol_{k:03d}", T[int(rng.integers(6))][1 if d < 9 else 2])
        COL_F.objects.link(o)
        s = rng.uniform(0.6, 1.0)
        o.location = B((x, float(MM.height(x, z)) - 0.05, z))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (s, s, s * rng.uniform(0.9, 1.1))
        k += 1
    verts, faces = [], []
    for (x, y, z, r) in trunks:
        b0 = len(verts)
        for hh in (0.0, 1.6):
            for i in range(6):
                a = i * math.pi / 3
                verts.append((x + r * math.cos(a), y + hh, z + r * math.sin(a)))
        for i in range(6):
            j = (i + 1) % 6
            faces += [(b0 + i, b0 + j, b0 + 6 + i), (b0 + j, b0 + 6 + j, b0 + 6 + i)]
        faces += [(b0 + 6, b0 + 7, b0 + 8), (b0 + 6, b0 + 8, b0 + 9), (b0 + 6, b0 + 9, b0 + 10), (b0 + 6, b0 + 10, b0 + 11)]
    if verts:
        MM.add_obj("COL_troncos", MM.make_mesh("COL_troncos", verts, faces, smooth=False), COL_F)
    print(f"[arboles] {n_photo} arboles de la foto (LOD cerca) + {len(pts)} anillo exterior")
    return discs


def halo_template():
    """Disco plano con alfa radial: halo oscuro de hierba alta/sombra bajo cada copa (el 'charco' oscuro de la foto)."""
    n = 256
    yy, xx = np.mgrid[:n, :n]
    x, y = (xx + 0.5) / n * 2 - 1, (yy + 0.5) / n * 2 - 1
    r = np.hypot(x, y)
    rg = np.random.default_rng(77)
    g = rg.random((n // 4, n // 4)).astype(np.float32)
    g = np.repeat(np.repeat(g, 4, 0), 4, 1)
    a = np.clip(1 - (r - 0.35) / 0.65, 0, 1) ** 1.6 * 0.62 * (0.8 + 0.4 * g)
    a *= (r < 1.0)
    img = np.zeros((n, n, 4), np.float32)
    img[..., :3] = np.array([0.045, 0.095, 0.03]) * (0.8 + 0.5 * g[..., None])
    img[..., 3] = a
    mat = MM.make_mat("halo_copa", base=MM.new_img("halo_c", img), alpha=True, blend=True, rough=1.0)
    seg = 24
    V = [(0, 0, 0)] + [(math.cos(2 * math.pi * i / seg), 0, math.sin(2 * math.pi * i / seg)) for i in range(seg)]
    F = [(0, 1 + (i + 1) % seg, 1 + i) for i in range(seg)]
    UV = [(0.5, 0.5)] + [(0.5 + 0.5 * math.cos(2 * math.pi * i / seg), 0.5 + 0.5 * math.sin(2 * math.pi * i / seg)) for i in range(seg)]
    N = [(0, 1, 0)] * len(V)
    return make_blender_mesh("halo_copa", V, F, UV, N, [0] * len(F), [mat])


def build_veg(bushes, discs, rng):
    """Arbustos en el borde interior (lado camara) de los grupos de arboles."""
    col = bpy.data.collections.new("veg_export")
    bpy.context.scene.collection.children.link(col)
    n = 0
    for (h, u, v, rpx) in discs:
        if rpx < 22 or rng.random() > 0.45:
            continue
        a = rng.uniform(0.3, 2.8)                       # hacia abajo en pantalla (lado camara)
        uu, vv = u + math.cos(a) * rpx * 1.05, v + math.sin(a) * rpx * 1.0
        if not (0 <= uu < PR.W and 0 <= vv < PR.HN - 8):
            continue
        P = MM.gnd(uu, vv, h, plane=0.25)
        o = bpy.data.objects.new(f"arbusto_{n:03d}", bushes[int(rng.integers(len(bushes)))])
        col.objects.link(o)
        s = rng.uniform(0.7, 1.1)
        o.location = B((float(P[0]), float(MM.height(P[0], P[2])) - 0.05, float(P[2])))
        o.rotation_euler = (0, 0, rng.uniform(0, 6.283))
        o.scale = (s, s, s * rng.uniform(0.8, 1.1))
        n += 1
    print(f"[arboles] {n} arbustos")
    # halos oscuros bajo las copas grandes (solo los discos de la foto; los medianos no aportan)
    hm = halo_template()
    nh = 0
    for (h, u, v, rpx) in discs:
        if rpx < 24:
            continue
        s = 0.8
        for _ in range(5):
            P0 = MM.gnd(u, v, h, plane=s * HC)
            P1 = MM.gnd(u + rpx, v, h, plane=s * HC)
            s = float(np.clip(abs(P1[0] - P0[0]) / 0.82 * CROWN_K, 0.30, 1.7))
        P0 = MM.gnd(u, v, h, plane=s * HC)
        o = bpy.data.objects.new(f"halo_{nh:03d}", hm)
        col.objects.link(o)
        o.location = B((float(P0[0]), float(MM.height(P0[0], P0[2])) + 0.03, float(P0[2])))
        o.scale = (1.35 * s, 1.35 * s, 1.35 * s)
        nh += 1
    print(f"[arboles] {nh} halos")
    return col


if __name__ == "__main__":
    rng = np.random.default_rng(MM.SEED + 1)
    MM.init_world()
    discs = None
    if ONLY in ("", "forest"):
        T = tree_templates()
        discs = build_forest(T, None, rng)
        MM.export(MM.COL_F, "claro_bosque.glb")
    if ONLY in ("", "veg"):
        B_ = bush_templates()
        if discs is None:
            discs = tree_discs()
        col = build_veg(B_, discs, np.random.default_rng(MM.SEED + 2))
        MM.export(col, "claro_vegetacion.glb")
