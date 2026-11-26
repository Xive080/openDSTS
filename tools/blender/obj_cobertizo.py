"""Cobertizo semicircular adosado a la casa beige (medio cilindro con borde verde claro grueso, interior oscuro, base de ladrillo,
toldo de tejas grises ondulado). Origen = centro de la base del arco, eje del tunel = Z local (el borde verde mira a +Z), +Y arriba.
Uso: ... -b -P obj_cobertizo.py -- out=/home/deck/DSTS-textures/maps/obj
Imprime la posicion/giro de la entidad (mismo yaw que la casa; se mide el arco en la foto con la camara calibrada)."""
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_casa_lib import *  # noqa: E402,F401,F403

A = args()
OUT = A.get("out", "/home/deck/DSTS-textures/maps/obj")
SEED = int(A.get("seed", 23))
F = house_frame()

# ---- medidas en la foto (captura N): pies del arco en el suelo y vertice del borde verde
FOOT_L, FOOT_R = (323, 372), (435, 348)
APEX_PX = (376, 281)
lxl, lzl = to_local(F, *FOOT_L)
lxr, lzr = to_local(F, *FOOT_R)
AH = float(A.get("a", 1.2))                         # semiancho exterior
SPAN = math.hypot(lxr - lxl, lzr - lzl)
a_ = AH if AH else SPAN / 2
B_ = float(A.get("b", 1.5))                       # alto exterior
Lc = float(A.get("len", 0.52))                     # longitud del tunel
TS = 0.17                                          # grosor del borde/cascara
MX, MZ = (lxl + lxr) / 2, (lzl + lzr) / 2          # centro del plano frontal del arco (local casa)
print("[cob] a", a_, "b", B_, "L", Lc, "centro frontal local casa", MX, MZ, "casa d/2", F["d"] / 2)

rng = np.random.default_rng(SEED)
GAIN = np.array([0.47, 0.45, 0.30], np.float32)    # calibracion lineal contra la foto


def gain(col, g=GAIN):
    return lin2srgb(srgb2lin(col) * g)


# =============================================================== TEXTURAS
ARC = math.pi * math.sqrt((a_ ** 2 + B_ ** 2) / 2)


def tex_shell():
    Wp, Hp = 3072, 768
    sx, sy = ARC, Lc * 1.9          # u = longitud de arco, v = z (0 atras .. 1 frente) -> se muestrea v*(Lc)/sy
    ppm = Wp / sx
    X, Y = grid_xy(Hp, Wp, sx, sy)
    r = np.random.default_rng(SEED + 1)
    mott = fbm(Hp, Wp, 3, 8, r, 5, 0.55)
    grain = fbm(Hp, Wp, 30, 300, r, 3, 0.5)
    col = np.ones((Hp, Wp, 3), np.float32) * rgb(196, 166, 128)
    col *= (1 + (mott[..., None] - 0.5) * 0.30 + (grain[..., None] - 0.5) * 0.14)
    # manchas rojizas
    red = smoothstep(0.55, 0.75, fbm(Hp, Wp, 3, 6, r, 4)) * 0.55
    col = col * (1 - red[..., None]) + rgb(184, 112, 90) * red[..., None]
    # marcas rojas/rosas junto a la franja verde (zona izquierda del arco)
    for (u0, v0, du, dv) in ((0.55, 0.36, 0.12, 0.12), (0.78, 0.30, 0.10, 0.10), (1.00, 0.33, 0.11, 0.13), (1.25, 0.31, 0.09, 0.10), (0.40, 0.22, 0.10, 0.08)):
        m = smoothstep(1.0, 0.6, np.maximum(np.abs(X - u0) / du, np.abs(Y - v0) / dv)) * (0.55 + 0.35 * grain)
        col = col * (1 - m[..., None]) + rgb(190, 78, 60) * m[..., None]
    # tejas naranjas (dos cuadrados)
    for (u0, v0, du, dv) in ((2.05, 0.28, 0.11, 0.07), (2.95, 0.21, 0.1, 0.07), (0.15, 0.2, 0.08, 0.10)):
        m = smoothstep(1.0, 0.85, np.maximum(np.abs(X - u0) / du, np.abs(Y - v0) / dv))
        col = col * (1 - m[..., None]) + rgb(200, 128, 66) * m[..., None] * (0.9 + 0.2 * grain[..., None])
    # franja verde junto al borde frontal (v = Lc..)
    zf = Lc  # frente
    gband = smoothstep(zf - 0.14 - 0.006, zf - 0.14 + 0.006, Y) * smoothstep(zf + 0.004, zf - 0.004, Y)
    gcol = rgb(148, 206, 108) * (1 + (grain[..., None] - 0.5) * 0.3) * (1 + (mott[..., None] - 0.5) * 0.3)
    col = col * (1 - gband[..., None]) + gcol * gband[..., None]
    # sombra / suciedad en la base
    col *= (1 - 0.25 * smoothstep(0.35, 0.0, np.minimum(X, sx - X) / 0.35 * 0.35))[..., None]
    height = grain * 0.0012 + mott * 0.001
    # sobrante de textura (por encima de Lc) = igual
    return gain(col), height, ppm


def tex_rim():
    """Borde frontal: u = arco, v = 0 (exterior) .. 1 (interior). Verde claro grueso + labio gris interior."""
    Wp, Hp = 3072, 192
    sx, sy = ARC, TS
    ppm = Wp / sx
    X, Y = grid_xy(Hp, Wp, sx, sy)
    r = np.random.default_rng(SEED + 2)
    grain = fbm(Hp, Wp, 8, 400, r, 3, 0.5)
    mott = fbm(Hp, Wp, 2, 14, r, 4, 0.55)
    col = np.ones((Hp, Wp, 3), np.float32) * rgb(150, 206, 108)
    col *= (1 + (mott[..., None] - 0.5) * 0.30 + (grain[..., None] - 0.5) * 0.2)
    # desconchones claros y motas
    pale = smoothstep(0.66, 0.8, fbm(Hp, Wp, 10, 80, r, 3))
    col = col * (1 - pale[..., None] * 0.7) + rgb(210, 228, 175) * pale[..., None] * 0.7
    # a la derecha del vertice el borde esta sucio/oscuro (como en la foto): el verde se apaga entre u=0.70 y 0.78
    dark = smoothstep(0.70, 0.78, X / sx)
    dcol = np.ones_like(col) * rgb(64, 60, 52) * (0.7 + 0.6 * mott[..., None]) * (1 + (grain[..., None] - 0.5) * 0.4)
    col = col * (1 - dark[..., None]) + dcol * dark[..., None]
    # pie izquierdo: tambien gris
    dl = smoothstep(0.17, 0.11, X / sx)
    col = col * (1 - dl[..., None]) + dcol * dl[..., None]
    # labio gris interior (ultimos 0.035)
    lip = smoothstep(sy - 0.04, sy - 0.035, Y)
    gcol = np.ones_like(col) * rgb(110, 108, 100) * (1 + (grain[..., None] - 0.5) * 0.4)
    col = col * (1 - lip[..., None]) + gcol * lip[..., None]
    col *= (1 - 0.35 * smoothstep(0.012, 0.0, Y))[..., None]        # canto exterior oscuro
    height = grain * 0.0010 - lip * 0.0015
    return gain(col, np.array([0.60, 0.58, 0.45], np.float32)), height, ppm


def tex_interior():
    Wp, Hp = 1024, 512
    r = np.random.default_rng(SEED + 3)
    mott = fbm(Hp, Wp, 4, 8, r, 5, 0.55)
    col = np.ones((Hp, Wp, 3), np.float32) * rgb(20, 18, 15) * (0.6 + 0.8 * mott[..., None])
    grain = fbm(Hp, Wp, 40, 200, r, 3)
    col *= (1 + (grain[..., None] - 0.5) * 0.3)
    return col, grain * 0.001, Wp / ARC


def tex_brick():
    n = 1024
    ppm = n / 1.0
    X, Y = grid_xy(n, n, 1.0, 1.0)
    r = np.random.default_rng(SEED + 4)
    bh, bw, mt = 0.075, 0.23, 0.009
    row = np.floor(Y / bh).astype(np.int32)
    off = (row % 2) * bw / 2
    xx = (X + off) % bw
    yy = Y % bh
    mortar = (xx < mt) | (yy < mt)
    bid = np.floor((X + off) / bw).astype(np.int32) + row * 17
    vr = np.random.default_rng(SEED + 7).random(64)
    var = vr[bid % 64]
    grain = fbm(n, n, 20, 20, r, 4)
    brick = rgb(168, 118, 76)[None, None] * (0.8 + 0.4 * var[..., None]) * (0.85 + 0.3 * grain[..., None])
    col = np.where(mortar[..., None], rgb(168, 156, 136)[None, None] * (0.8 + 0.3 * grain[..., None]), brick)
    height = np.where(mortar, -0.004, 0.0) + grain * 0.0015
    return gain(col, np.array([0.62, 0.55, 0.42], np.float32)), height, ppm


def tex_mesh():
    n = 1024
    X, Y = grid_xy(n, n, 1.0, 1.0)
    p = 0.02
    gx = np.abs(((X / p) % 1.0) - 0.5) * 2
    gy = np.abs(((Y / p) % 1.0) - 0.5) * 2
    wire = (np.minimum(gx, gy) > 0.78).astype(np.float32)
    r = np.random.default_rng(SEED + 9)
    mott = fbm(n, n, 4, 4, r, 3)
    col = (rgb(34, 26, 20)[None, None] * (0.5 + mott[..., None])) * (1 - wire[..., None]) + rgb(112, 84, 56)[None, None] * wire[..., None] * (0.7 + 0.6 * mott[..., None])
    return col, wire * 0.004, n / 1.0


def tex_toldo():
    Wp, Hp = 2048, 1024
    sx, sy = 1.6, 0.8
    ppm = Wp / sx
    X, Y = grid_xy(Hp, Wp, sx, sy)
    r = np.random.default_rng(SEED + 5)
    rowh, tw = 0.042, 0.065
    row = np.floor(Y / rowh).astype(np.int32)
    yy = (Y % rowh) / rowh                # 0 arriba de la teja .. 1 canto inferior
    xo = X + (row % 2) * tw / 2
    xx = (xo % tw) / tw
    # escama: el canto inferior es un arco
    edge = 1.0 - 0.18 * (1 - (2 * xx - 1) ** 2)       # el borde inferior sube en los costados
    tid = np.floor(xo / tw).astype(np.int32) + row * 31
    vr = np.random.default_rng(SEED + 8).random(97)
    var = vr[tid % 97]
    mott = fbm(Hp, Wp, 4, 6, r, 4, 0.6)
    grain = fbm(Hp, Wp, 60, 160, r, 3)
    base = rgb(104, 101, 95)[None, None] * (0.7 + 0.5 * var[..., None]) * (0.5 + 1.0 * mott[..., None]) * (1 + (grain[..., None] - 0.5) * 0.25)
    col = base * np.array([1.0, 0.98, 0.95], np.float32)
    col = col * (0.75 + 0.25 * yy[..., None] ** 0.5)
    shade = smoothstep(0.80, 1.0, yy / edge)
    col *= (1 - 0.6 * shade[..., None])               # sombra del canto inferior
    lit = smoothstep(0.55, 0.0, np.abs(yy / edge - 0.9) * 1.5) * 0.0
    height = (1 - np.abs(yy / edge)) * 0.0 + np.clip(yy / edge, 0, 1) * 0.008 * (1 - shade) + grain * 0.0008
    return gain(col, np.array([0.60, 0.58, 0.55], np.float32)), height, ppm


def build_mats():
    M = {}
    for nm, fn, rough, metal in (("shell", tex_shell, 0.85, 0.0), ("rim", tex_rim, 0.7, 0.0), ("interior", tex_interior, 0.95, 0.0),
                                 ("brick", tex_brick, 0.9, 0.0), ("mesh", tex_mesh, 0.7, 0.2), ("toldo", tex_toldo, 0.75, 0.1)):
        c, h, ppm = fn()
        M[nm] = pbr_mat("cob_" + nm, c, h, ppm, rough, metal, 1.0)
    M["gray"] = make_mat("cob_gris", color=tuple(srgb2lin(rgb(78, 86, 86))) + (1,), rough=0.5, metal=0.4)
    M["dark_floor"] = make_mat("cob_suelo", color=tuple(srgb2lin(rgb(12, 11, 9))) + (1,), rough=0.95, metal=0.0)
    return M


# =============================================================== GEOMETRIA
def ell(th, a, b, z):
    return (a * math.cos(th), b * math.sin(th), z)


def arch_shell(m, M, N=72):
    z0, z1 = -Lc / 2, Lc / 2
    ai, bi = a_ - TS, B_ - TS
    ths = [math.pi - math.pi * i / N for i in range(N + 1)]     # izquierda -> derecha
    # longitudes de arco acumuladas (exterior) para UV
    s = [0.0]
    for i in range(1, N + 1):
        p, q = ell(ths[i - 1], a_, B_, 0), ell(ths[i], a_, B_, 0)
        s.append(s[-1] + math.hypot(q[0] - p[0], q[1] - p[1]))
    for i in range(N):
        t0, t1 = ths[i], ths[i + 1]
        u0, u1 = s[i] / ARC, s[i + 1] / ARC
        mid = (t0 + t1) / 2
        hint_out = (math.cos(mid) / a_, math.sin(mid) / B_, 0)
        hint_in = (-hint_out[0], -hint_out[1], 0)
        vv = lambda z: (z - z0) / (Lc * 1.9) + 0.0            # v = z desde la parte trasera
        # exterior
        m.face([ell(t0, a_, B_, z0), ell(t1, a_, B_, z0), ell(t1, a_, B_, z1), ell(t0, a_, B_, z1)], M["shell"],
               [(u0, vv(z0)), (u1, vv(z0)), (u1, vv(z1)), (u0, vv(z1))], hint=hint_out)
        # interior
        m.face([ell(t0, ai, bi, z0), ell(t1, ai, bi, z0), ell(t1, ai, bi, z1), ell(t0, ai, bi, z1)], M["interior"],
               [(u0, 0.0), (u1, 0.0), (u1, 0.5), (u0, 0.5)], hint=hint_in)
        # borde frontal (anillo) verde
        m.face([ell(t0, a_, B_, z1), ell(t1, a_, B_, z1), ell(t1, ai, bi, z1), ell(t0, ai, bi, z1)], M["rim"],
               [(u0, 0.0), (u1, 0.0), (u1, 1.0), (u0, 1.0)], hint=(0, 0, 1))
    # pies: cantos inferiores del anillo (grosor del suelo)
    for sg in (-1, 1):
        xo, xi = sg * a_, sg * (a_ - TS)
        m.face([(xo, 0, z0), (xi, 0, z0), (xi, 0, z1), (xo, 0, z1)], M["shell"], [(0, 0), (0.05, 0), (0.05, 0.1), (0, 0.1)], hint=(0, -1, 0))
    # suelo oscuro interior
    m.face([(-(a_ - TS), 0.015, z0), ((a_ - TS), 0.015, z0), ((a_ - TS), 0.015, z1), (-(a_ - TS), 0.015, z1)], M["dark_floor"], [(0, 0), (1, 0), (1, 1), (0, 1)], hint=(0, 1, 0))
    # pared trasera interior (la pared de la casa): oscura
    ai_, bi_ = a_ - TS, B_ - TS
    pts = [ell(math.pi - math.pi * i / N, ai_, bi_, z0 + 0.002) for i in range(N + 1)]
    for i in range(N):
        m.face([(0, 0.015, z0 + 0.002), pts[i], pts[i + 1]], M["interior"], [(0.5, 0.2), (0.4, 0.3), (0.5, 0.3)], hint=(0, 0, 1))


def brick_and_props(m, M):
    z0, z1 = -Lc / 2, Lc / 2
    xin = -(a_ - TS)
    # bloque de ladrillo en el pie izquierdo (interior), con tope escalonado
    bw = 0.42
    m.box((xin + 0.14 + bw / 2, 0.43, 0.0), (bw, 0.86, Lc - 0.10), M["brick"], uvscale=1.0)
    # dientes de sierra gris oscuro a lo largo del canto interior del pie izquierdo
    ai_, bi_ = a_ - TS, B_ - TS
    for i in range(6):
        yy = 0.06 + i * 0.13
        xe = -ai_ * math.sqrt(max(0.0, 1 - (yy / bi_) ** 2))
        xe2 = -ai_ * math.sqrt(max(0.0, 1 - ((yy + 0.13) / bi_) ** 2))
        m.face([(xe, yy, z1 + 0.004), (xe + 0.15, yy + 0.065, z1 + 0.004), (xe2, yy + 0.13, z1 + 0.004)], M["gray"], [(0, 0), (1, 0), (0, 1)], hint=(0, 0, 1))
    # placa gris colgada al fondo
    m.box((0.28, 0.95, z0 + 0.12), (0.32, 0.30, 0.06), M["gray"], rot=0.0, uvscale=1.0)
    # panel de malla oscura a la derecha, al fondo
    m.face([(0.42, 0.08, z0 + 0.06), (a_ - TS - 0.05, 0.08, z0 + 0.06), (a_ - TS - 0.05, 0.9, z0 + 0.06), (0.42, 0.9, z0 + 0.06)], M["mesh"],
           [(0, 0), (0.5, 0), (0.5, 0.8), (0, 0.8)], hint=(0, 0, 1))


def toldo(m, M):
    """Hoja ondulada de tejas grises (visera): sale del borde del arco hacia delante y baja; se ensancha mas alla del pie derecho.
    Borde trasero a lo largo de una curva y(x); el borde delantero (festoneado) cae `drop` y avanza `proj`."""
    z1 = Lc / 2
    x0, x1 = float(A.get("tx0", -0.92)), float(A.get("tx1", 1.25))
    NU, NV = 170, 12
    yb0, yb1 = float(A.get("tyb0", 1.05)), float(A.get("tyb1", 1.17))
    drop = float(A.get("tdrop", 0.28))
    proj = float(A.get("tproj", 0.36))
    zb = z1 - float(A.get("tzb", 0.10))
    bulge = float(A.get("tbulge", 0.18))          # abombado (mas alto en el centro)
    r = np.random.default_rng(SEED + 11)
    jit = r.random(NU + 1)
    pts = np.zeros((NV + 1, NU + 1, 3))
    for j in range(NU + 1):
        u = j / NU
        x = x0 + (x1 - x0) * u
        sc = abs(math.sin(math.pi * (x - x0) / 0.075)) ** 0.7              # festoneado
        vlen = 1.0 - 0.07 * (1 - sc) + 0.03 * (jit[j] - 0.5)
        wave = 0.013 * math.sin(2 * math.pi * (x - x0) / 0.19)
        yback = yb0 + (yb1 - yb0) * u + bulge * math.sin(math.pi * u) ** 1.2 * 0.5
        for i in range(NV + 1):
            w = i / NV * vlen
            y = yback - drop * w ** 1.3 + wave * (1 - 0.4 * w)
            pts[i, j] = (x + 0.12 * u * w, y, zb + proj * w)
    for j in range(NU):
        for i in range(NV):
            q = [pts[i, j], pts[i, j + 1], pts[i + 1, j + 1], pts[i + 1, j]]
            uv = [(((q[k][0] - x0) / 1.6), (i + (0, 0, 1, 1)[k]) / NV * 0.8) for k in range(4)]
            m.face([tuple(p) for p in q], M["toldo"], uv, hint=(0, 1, 0.4))


def main():
    M = build_mats()
    m = Mesh("cobertizo")
    arch_shell(m, M)
    brick_and_props(m, M)
    toldo(m, M)
    ob = m.finish(recalc=False)
    for p in ob.data.polygons:
        p.use_smooth = True
    colm = Mesh("COL_cobertizo")
    colm.box((0, 0.45, 0), (a_ * 1.9, 0.9, Lc), make_mat("col_dummy"))
    obc = colm.finish()
    export_glb([ob, obc], os.path.join(OUT, "cobertizo.glb"))
    # entidad: posicion del centro de la base del arco en el mapa (mismo yaw que la casa)
    cz = MZ - Lc / 2
    s_, c_ = math.sin(math.radians(F["yaw"])), math.cos(math.radians(F["yaw"]))
    x = F["x"] + MX * c_ + cz * s_
    z = F["z"] - MX * s_ + cz * c_
    print(f"[cob] ENTIDAD pos {x:.4f} 0 {z:.4f} yaw {F['yaw']:.4f}")
    PR.emit_entity("cobertizo", "obj/cobertizo.glb", (x, 0.0, z), F["yaw"], "col")


main()
