"""Generador PROCEDURAL de arboles y arbustos (sin alfa, hojas individuales) para el mapa claro_completo.

  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/uploads \\
     org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_arbol_gen.py -- [only=forest|veg] [leaves=2800] [green=1.38]
Salidas: claro_bosque.glb y claro_vegetacion.glb (sustituyen a los de obj_arboles.py; la colocacion sobre la mascara de la foto,
los halos y el anillo exterior se reutilizan de obj_arboles.py, que a su vez importa make_map.py sin editarlo).

Generador (una semilla por plantilla, 6 plantillas x 3 LOD):
  1. Esqueleto: tronco con conicidad y raices leves; ramas recursivas de 4 niveles (angulos 28-52 grados con filotaxis aurea del
     azimut, longitud decreciente x0,62-0,8, mezcla de direccion radial hacia el exterior de la copa + fototropismo + gravedad en las
     puntas); los extremos se recortan sobre un elipsoide (silueta de copa redonda). Mas ramas y hojas hacia el exterior.
  2. Hojas: cada hoja es una malla de 5 vertices / 4 triangulos (elipse apuntada con nervio central plegado y punta caida), colocada
     a lo largo de las ramitas con filotaxis (137,5 grados) y orientada hacia fuera/arriba con ruido; tamano variable.
  3. Color: paleta (atlas 16 variantes x 8 niveles) indexada por UV; el nivel baja con la profundidad en la copa (AO barato).
  4. Normales: 65 % radial de la copa + 35 % de la hoja (sombreado suave de cupula).
  5. LOD medio: penachos de 3 hojas grandes; LOD lejano: 4 lobulos simples. Corteza: textura procedural con normal.
"""
import math
import os
import sys

import bpy
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
import obj_arboles as OA  # noqa: E402
MM = OA.MM
ARGS = MM.ARGS
ONLY = ARGS.get("only", "")
LEAVES = int(ARGS.get("leaves", 2800))
HC = OA.HC
GOLDEN = 2.399963


def unit(v):
    return v / max(np.linalg.norm(v), 1e-9)


def frame(d):
    t = np.cross(d, [0.0, 0.0, 1.0])
    if np.linalg.norm(t) < 1e-3:
        t = np.cross(d, [1.0, 0.0, 0.0])
    t = unit(t)
    return t, np.cross(d, t)


# ---------------------------------------------------------------------------------------------------------------
# 1. Esqueleto
# ---------------------------------------------------------------------------------------------------------------
class Skeleton:
    """segs: lista de (p0, p1, r0, r1, nivel). Nivel 0 = tronco, 1..4 = ramas, 4 = ramitas."""

    def __init__(self, seed, hc=HC, R=1.0, sy=0.92, nlimb=5, bush=False, maxlevel=4, len1=0.62, spread=(28, 52)):
        self.rg = rg = np.random.default_rng(seed)
        self.center = np.array([0.0, hc, 0.0])
        self.R, self.sy = R, sy
        self.segs = []
        self.maxlevel = maxlevel
        self.spread = spread
        self.len = {1: len1, 2: len1 * 0.72, 3: len1 * 0.52, 4: len1 * 0.36}
        if not bush:
            ht = hc * 0.56
            lean = rg.normal(size=2) * 0.05
            p = np.zeros(3)
            d = unit(np.array([lean[0], 1.0, lean[1]]))
            r = 0.078
            for i in range(3):
                d = unit(d + rg.normal(size=3) * 0.10 + np.array([0, 0.15, 0]))
                p1 = p + d * ht / 3
                r1 = r * (0.80 if i < 2 else 0.70)
                self.segs.append((p, p1, r, r1, 0))
                p, r = p1, r1
            top, dtop, rtop = p, d, r
            for k in range(nlimb):
                az = rg.uniform(0, 6.283) + k * GOLDEN
                t, b = frame(dtop)
                th = math.radians(rg.uniform(*spread))
                cd = unit(math.cos(th) * dtop + math.sin(th) * (math.cos(az) * t + math.sin(az) * b))
                self.branch(top, cd, self.len[1] * rg.uniform(0.9, 1.15), rtop * 0.62, 1)
            self.branch(top, unit(dtop + rg.normal(size=3) * 0.15), self.len[1] * 1.0, rtop * 0.65, 1)
            # raices leves: 5 lenguas hacia fuera y abajo
            for k in range(5):
                az = k * 2 * math.pi / 5 + rg.uniform(-0.3, 0.3)
                e = np.array([math.cos(az) * 0.26, -0.03, math.sin(az) * 0.26])
                self.segs.append((np.array([0, 0.10, 0.0]), e, 0.045, 0.012, 0))
        else:
            for k in range(7):
                az = rg.uniform(0, 6.283) + k * GOLDEN
                d = unit(np.array([math.cos(az) * 0.55, 1.0, math.sin(az) * 0.55]))
                self.branch(np.array([math.cos(az) * 0.05, 0.0, math.sin(az) * 0.05]), d, len1 * rg.uniform(0.8, 1.1), 0.022, 1)

    def ell(self, p):
        q = (p - self.center) / np.array([self.R, self.R * self.sy, self.R])
        return float(np.linalg.norm(q))

    def branch(self, p, d, length, r, level):
        rg = self.rg
        steps = 3 if level <= 2 else 2
        for i in range(steps):
            rad = unit(p - self.center)
            d = unit(d + rg.normal(size=3) * 0.20 + np.array([0, 0.10, 0]) + rad * 0.14)
            if level >= 3:
                d = unit(d + np.array([0, -0.14, 0]))               # gravedad en las puntas
            p1 = p + d * length / steps
            e = self.ell(p1)
            if e > 0.97:
                p1 = self.center + (p1 - self.center) / e * 0.97
            r1 = r * (0.80 if i < steps - 1 else 0.62)
            if np.linalg.norm(p1 - p) > 1e-3:
                self.segs.append((p, p1, r, r1, level))
            p, r = p1, r1
        if level >= self.maxlevel:
            return
        nchild = (3, 4, 4)[level - 1] if level <= 3 else 0
        t, b = frame(d)
        az0 = rg.uniform(0, 6.283)
        for k in range(nchild):
            az = az0 + k * GOLDEN
            th = math.radians(rg.uniform(*self.spread))
            cd = math.cos(th) * d + math.sin(th) * (math.cos(az) * t + math.sin(az) * b)
            cd = unit(unit(cd) * 0.65 + unit(p - self.center) * 0.55 + np.array([0, 0.12, 0]))     # hacia el exterior + fototropismo
            self.branch(p, cd, self.len[level + 1] * rg.uniform(0.85, 1.15), r * 0.62, level + 1)


# ---------------------------------------------------------------------------------------------------------------
# 2. Hojas (5 vertices / 4 triangulos) con filotaxis a lo largo de las ramitas
# ---------------------------------------------------------------------------------------------------------------
LOCAL = np.array([(0, 0), (-0.5, 0.40), (0.5, 0.40), (0, 0.62), (0, 1.0)])      # base, L, R, nervio central, punta
LEAF_F = np.array([[0, 1, 3], [0, 3, 2], [3, 1, 4], [3, 4, 2]])


def leaf_attachments(sk, n, rg, wlevel=None, shell=0.30):
    """n puntos de insercion sobre las ramitas (nivel >= 2, mas densos hacia el exterior) y el eje local del tallo."""
    wl = wlevel or {2: 0.10, 3: 1.0, 4: 2.6}
    segs = [s for s in sk.segs if s[4] in wl]
    w = np.array([wl[s[4]] * np.linalg.norm(s[1] - s[0]) for s in segs])
    w = w / w.sum() * n
    P, T = [], []
    for s, wi in zip(segs, w):
        k = int(wi) + (1 if rg.random() < wi - int(wi) else 0)
        for j in range(k):
            t = rg.uniform(0.0, 1.0)
            P.append(s[0] + (s[1] - s[0]) * t)
            T.append(unit(s[1] - s[0]))
    P, T = np.array(P), np.array(T)
    if shell > 0:      # relleno de cobertura: hojas en la capa exterior (como ramitas finas que no se modelan)
        m = int(len(P) * shell)
        d = rg.normal(size=(m, 3))
        d /= np.linalg.norm(d, axis=1, keepdims=True)
        d[:, 1] = np.abs(d[:, 1]) * 0.9 - 0.25 * (d[:, 1] < 0)
        rr = rg.uniform(0.80, 1.0, m)[:, None]
        Ps = sk.center + d * rr * np.array([sk.R, sk.R * sk.sy, sk.R])
        Ts = rg.normal(size=(m, 3))
        Ts /= np.linalg.norm(Ts, axis=1, keepdims=True)
        keep = Ps[:, 1] > 0.35
        P, T = np.concatenate([P[: len(P) - m], Ps[keep]]), np.concatenate([T[: len(T) - m], Ts[keep]])
    return P, T


def make_leaves(sk, P, T, size, rg, big_tuft=False):
    n = len(P)
    cen = sk.center
    out = P - cen
    rad = out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-6)
    # filotaxis: azimut alrededor del tallo en pasos aureos (+ ruido)
    idx = np.arange(n)
    az = idx * GOLDEN + rg.normal(size=n) * 0.35
    t1 = np.cross(T, np.where(np.abs(T[:, [1]]) > 0.9, [[1.0, 0, 0]], [[0.0, 1, 0]]))
    t1 /= np.linalg.norm(t1, axis=1, keepdims=True)
    t2 = np.cross(T, t1)
    perp = t1 * np.cos(az)[:, None] + t2 * np.sin(az)[:, None]
    a = perp * 0.50 + T * 0.30 + rad * 0.55 + np.array([0, 0.10, 0]) + rg.normal(size=(n, 3)) * 0.22
    a /= np.linalg.norm(a, axis=1, keepdims=True)
    # el limbo mira hacia fuera/arriba (luz)
    pref = rad * 0.7 + np.array([0, 0.55, 0]) + rg.normal(size=(n, 3)) * 0.35
    ln = pref - a * (pref * a).sum(1, keepdims=True)
    ln /= np.maximum(np.linalg.norm(ln, axis=1, keepdims=True), 1e-6)
    wd = np.cross(a, ln)
    s = (size * rg.uniform(0.7, 1.35, n))[:, None]
    base = P
    V = np.zeros((n, 5, 3))
    for k, (lx, ly) in enumerate(LOCAL):
        V[:, k] = base + a * (s * ly) + wd * (s * 0.62 * lx)
    V[:, 3] += ln * s * 0.08                 # nervio central plegado (quilla)
    V[:, 4] -= ln * s * 0.10                 # punta caida (ligera curvatura)
    V[:, 1] -= ln * s * 0.03
    V[:, 2] -= ln * s * 0.03
    # normales de copa
    rn = V.mean(1) - cen
    rn /= np.maximum(np.linalg.norm(rn, axis=1, keepdims=True), 1e-6)
    nl = ln * np.sign((ln * rn).sum(1, keepdims=True) + 1e-6)
    sh = rn * 0.65 + nl * 0.35
    sh /= np.linalg.norm(sh, axis=1, keepdims=True)
    N = np.repeat(sh[:, None, :], 5, 1)
    # nivel de brillo por profundidad (distancia al centro, AO barato) + cielo + ruido
    q = (P - cen) / np.array([sk.R, sk.R * sk.sy, sk.R])
    dep = np.clip(np.linalg.norm(q, axis=1), 0, 1.05)
    sky = np.clip(rn[:, 1] * 0.5 + 0.5, 0, 1)
    lv = np.clip((dep - 0.30) / 0.70, 0, 1) ** 0.9 * (0.55 + 0.45 * sky) + rg.normal(size=n) * 0.11
    lvl = np.clip(np.round(lv * (OA.NL - 1)), 0, OA.NL - 1).astype(int)
    var = rg.integers(0, OA.NV, n)
    UV = np.zeros((n, 5, 2))
    for k, (lx, ly) in enumerate(LOCAL):
        u, v = OA.tile_uv(var, lvl, lx, ly)
        UV[:, k, 0], UV[:, k, 1] = u, v
    idxs = (np.arange(n)[:, None, None] * 5 + LEAF_F[None]).reshape(-1, 3)
    return V.reshape(-1, 3), idxs, UV.reshape(-1, 2), N.reshape(-1, 3)


def make_tufts(sk, P, rg, size):
    """LOD medio: penachos de 3 hojas grandes abiertas en abanico alrededor del eje exterior."""
    PP, TT = [], []
    cen = sk.center
    for p in P:
        r = unit(p - cen)
        t, b = frame(r)
        for k in range(3):
            ang = k * 2.094 + rg.uniform(-0.3, 0.3)
            PP.append(p)
            TT.append(unit(r * 0.6 + (t * math.cos(ang) + b * math.sin(ang)) * 0.8))
    return make_leaves(sk, np.array(PP), np.array(TT), size, rg)


# ---------------------------------------------------------------------------------------------------------------
# Madera: tubos por segmento (corteza procedural con normal)
# ---------------------------------------------------------------------------------------------------------------
def wood(sk, max_level, seg_sides=5):
    parts = []
    for (p0, p1, r0, r1, lv) in sk.segs:
        if lv > max_level:
            continue
        parts.append(OA.tube(p0, p1, r0, r1, seg=seg_sides if lv else 6, vscale=1.6))
    return OA.merge(parts)


def tile_noise(h, w, cy, cx, seed):
    """Ruido de valor teselable (cy x cx celdas, interpolacion suave)."""
    rg = np.random.default_rng(seed)
    g = rg.random((cy, cx)).astype(np.float32)
    ys, xs = np.arange(h) / h * cy, np.arange(w) / w * cx
    y0, x0 = np.floor(ys).astype(int), np.floor(xs).astype(int)
    fy, fx = ys - y0, xs - x0
    fy, fx = fy * fy * (3 - 2 * fy), fx * fx * (3 - 2 * fx)
    y1, x1 = (y0 + 1) % cy, (x0 + 1) % cx
    a, b = g[y0][:, x0], g[y0][:, x1]
    c, d = g[y1][:, x0], g[y1][:, x1]
    return (a * (1 - fx) + b * fx) * (1 - fy)[:, None] + (c * (1 - fx) + d * fx) * fy[:, None]


def bark_textures(size=512):
    h = np.zeros((size, size), np.float32)
    for amp, cy, cx, sd in ((1.0, 4, 24, 1), (0.5, 12, 48, 2), (0.25, 40, 96, 3)):
        h += amp * tile_noise(size, size, cy, cx, 50 + sd)
    h = h / h.max()
    ridge = 1 - np.abs(h * 2 - 1)               # surcos verticales de la corteza
    col = np.zeros((size, size, 4), np.float32)
    col[..., 3] = 1
    dark = np.array([0.075, 0.052, 0.036])
    light = np.array([0.20, 0.15, 0.105])
    t = np.clip(ridge * 1.2, 0, 1)[..., None]
    col[..., :3] = dark + (light - dark) * t
    k = 5.0
    dx = (np.roll(ridge, -1, 1) - np.roll(ridge, 1, 1)) * k
    dy = (np.roll(ridge, -1, 0) - np.roll(ridge, 1, 0)) * k
    n = np.stack([-dx, -dy, np.ones_like(dx)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    nrm = np.ones((size, size, 4), np.float32)
    nrm[..., :3] = n * 0.5 + 0.5
    return col, nrm


_M = {}


def mats():
    if _M:
        return _M
    _M["leaf"] = MM.make_mat("copa_hojas", base=MM.new_img("paleta_hojas", OA.make_palette()), rough=0.82)
    _M["leaf_b"] = MM.make_mat("copa_arbusto", base=MM.new_img("paleta_arbusto", OA.make_palette(5, (1.06, 1.02, 0.80))), rough=0.85)
    bc, bn = bark_textures()
    _M["bark"] = MM.make_mat("corteza", base=MM.new_img("corteza_c", bc), nrm=MM.new_img("corteza_n", bn, False), rough=0.92)
    _M["ring"] = MM.make_mat("aro_rojo", base=OA.noise_tex("aro_c", (0.45, 0.075, 0.05), 0.35, 11, 256, 4), rough=0.7)
    _M["mulch"] = MM.make_mat("mulch", base=OA.noise_tex("mulch_c", (0.20, 0.17, 0.13), 0.55, 12, 256, 2), rough=0.95)
    return _M


def core_blob(sk, r, tile=(1, 1)):
    """Nucleo oscuro (esfera simple): evita ver el cielo entre las hojas; no es visible como lobulo."""
    iv, ifc = OA.icosphere(1)
    V = sk.center + iv * np.array([r * sk.R, r * sk.R * sk.sy, r * sk.R])
    u, v = OA.tile_uv(np.full(len(V), tile[0]), np.full(len(V), tile[1]), 0.0, 0.5)
    return V, ifc, np.stack([u, v], 1), iv


# ---------------------------------------------------------------------------------------------------------------
# Plantillas
# ---------------------------------------------------------------------------------------------------------------
def tree_templates():
    M = mats()
    ml = [M["leaf"], M["bark"], M["ring"], M["mulch"]]
    ring, mulch = OA.ring_geometry()
    rv = (ring[0], ring[1], ring[2], ring[3], 2)
    mv = (mulch[0], mulch[1], mulch[2], mulch[3], 3)
    T = {}
    for key in range(6):
        big = key >= 4
        sk = Skeleton(1000 + 17 * key, sy=0.86 + 0.04 * (key % 3), nlimb=4 + key % 2, len1=0.60 + 0.03 * (key % 3))
        rg = np.random.default_rng(2000 + key)
        P, Tg = leaf_attachments(sk, LEAVES, rg)
        lv, lf, luv, ln = make_leaves(sk, P, Tg, 0.155 if big else 0.215, rg)
        cv, cf, cuv, cn = core_blob(sk, 0.30, (3, 1))
        w_all = wood(sk, 3, 5)
        w_mid = wood(sk, 2, 4)
        near = [(lv, lf, luv, ln, 0), (cv, cf, cuv, cn, 0), (*w_all, 1), rv, mv]
        near_me = OA.assemble(f"arbol_{key}_cerca", near, ml)
        # medio: ~230 penachos de 3 hojas grandes sobre las puntas
        sel = rg.choice(len(P), size=min(len(P), 230), replace=False)
        mlv, mlf, mluv, mln = make_tufts(sk, P[sel], rg, 0.25 if not big else 0.20)
        mid_me = OA.assemble(f"arbol_{key}_medio", [(mlv, mlf, mluv, mln, 0), (cv, cf, cuv, cn, 0), (*w_mid, 1), rv, mv], ml)
        # lejos: 4 lobulos simples + tronco
        rb = np.random.default_rng(3000 + key)
        fv, ff, fuv, fn = [], [], [], []
        off = 0
        iv, ifc = OA.icosphere(1)
        for c, rr in (((0, 0.1, 0), 0.62), ((0.4, 0.0, 0.2), 0.45), ((-0.35, 0.05, -0.3), 0.48), ((0.0, 0.3, -0.1), 0.5)):
            d = 1 + 0.12 * rb.uniform(-1, 1, len(iv))
            fv.append(sk.center + np.array(c) + iv * (rr * d)[:, None] * np.array([1, sk.sy, 1]))
            ff.append(ifc + off)
            off += len(iv)
            fn.append(iv)
        fv, ff, fn = np.concatenate(fv), np.concatenate(ff), np.concatenate(fn)
        u, v = OA.tile_uv(np.full(len(fv), 2), np.full(len(fv), 2), 0.0, 0.5)
        w_far = wood(sk, 0, 4)
        far_me = OA.assemble(f"arbol_{key}_lejos", [(fv, ff, np.stack([u, v], 1), fn, 0), (*w_far, 1)], ml)
        T[key] = (near_me, mid_me, far_me)
        nl = len(lf) - 0
        print(f"[arbol_gen] plantilla {key}: cerca {len(near_me.polygons)} tri (hojas {len(lf)}), medio {len(mid_me.polygons)}, lejos {len(far_me.polygons)}; ramas {len(sk.segs)}")
    return T


def bush_templates():
    M = mats()
    ml = [M["leaf_b"], M["bark"]]
    out = []
    for key in range(3):
        sk = Skeleton(5000 + 11 * key, hc=0.42, R=0.55, sy=0.75, bush=True, maxlevel=3, len1=0.30, spread=(25, 45))
        rg = np.random.default_rng(5100 + key)
        P, Tg = leaf_attachments(sk, 650, rg, {1: 0.2, 2: 1.0, 3: 1.5}, shell=0.0)
        lv, lf, luv, ln = make_leaves(sk, P, Tg, 0.105, rg)
        cv, cf, cuv, cn = core_blob(sk, 0.5)
        w = wood(sk, 3, 4)
        out.append(OA.assemble(f"arbusto_{key}", [(lv, lf, luv, ln, 0), (cv, cf, cuv, cn, 0), (*w, 1)], ml))
        print(f"[arbol_gen] arbusto {key}: {len(out[-1].polygons)} tri")
    return out


if __name__ == "__main__":
    rng = np.random.default_rng(MM.SEED + 1)
    MM.init_world()
    discs = None
    if ONLY in ("", "forest"):
        T = tree_templates()
        discs = OA.build_forest(T, None, rng)
        MM.export(MM.COL_F, "claro_bosque.glb")
    if ONLY in ("", "veg"):
        if discs is None:
            discs = OA.tree_discs()
        col = OA.build_veg(bush_templates(), discs, np.random.default_rng(MM.SEED + 2))
        MM.export(col, "claro_vegetacion.glb")
