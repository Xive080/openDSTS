"""Casa beige (caja de madera/chapa beige con bandas naranjas, esquinas de metal negro con tornillos, antena de TV, tuberia).
Replica de la casa del mapa claro_completo (foto de referencia, captura N). Origen = centro de la base, +Y arriba, frente = +Z local.
Uso: flatpak run --user --filesystem=... org.blender.Blender -b -P obj_casa_beige.py -- out=/home/deck/DSTS-textures/maps/obj [dmap=1]
Las posiciones de las piezas (bandas, placas, antena) se miden en la foto y se pasan al plano de la tapa con la camara calibrada."""
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) if "__file__" in globals() else "/home/deck/DSTS-engine/tools/blender")
from obj_casa_lib import *  # noqa: E402,F401,F403
import obj_casa_lib as L  # noqa: E402

A = args()
OUT = A.get("out", "/home/deck/DSTS-textures/maps/obj")
SEED = int(A.get("seed", 11))
F = house_frame()
W, D, H = F["w"], F["d"], F["h"]
print("[casa] marco", F)
PR.emit_entity("casa_beige", "obj/casa_beige.glb", (F["x"], 0.0, F["z"]), F["yaw"], "col")
rng = np.random.default_rng(SEED)

# ---- helpers de la tapa: pixeles del recorte x6 (offset 270,170) -> (lx,lz) en el plano de la tapa
def tp(cx, cy, hh=None, sc=6.0, off=(270, 170)):
    return to_local(F, off[0] + cx / sc, off[1] + cy / sc, plane=H if hh is None else H + hh)


# =============================================================== TEXTURAS
GAIN_TOP = np.array([0.40, 0.33, 0.21], np.float32)     # calibracion lineal contra la foto (exposicion/tono del motor)
GAIN_SIDE = np.array([0.34, 0.30, 0.18], np.float32)


def gain(col, g):
    return lin2srgb(srgb2lin(col) * g)


def tex_top():
    W_PX = 2048
    Hpx = int(round(W_PX * D / W))
    ppm = W_PX / W
    X, Y = grid_xy(Hpx, W_PX, W, D)            # X = lx + W/2 ; Y = D/2 - lz  (v=0 frente)
    r = np.random.default_rng(SEED + 1)
    grain = fbm(Hpx, W_PX, 70, 5, r, 4, 0.55) * 0.6 + fbm(Hpx, W_PX, 240, 14, r, 3, 0.5) * 0.4
    mott = fbm(Hpx, W_PX, 4, 4, r, 5, 0.55)
    base = rgb(180, 160, 123)
    col = np.ones((Hpx, W_PX, 3), np.float32) * base
    col *= (1 + (grain[..., None] - 0.5) * 0.30)
    col *= (1 + (mott[..., None] - 0.5) * 0.32)
    col[..., 2] *= 1 - (mott - 0.5) * 0.18     # manchas mas calidas
    # tablones: juntas finas a lo largo de X (3 tablones de ~0.7 m)
    height = grain * 0.0007
    for yy in (0.70, 1.41):
        dd = np.abs(Y - yy - (fbm(Hpx, W_PX, 1, 30, r, 2) - 0.5) * 0.004)
        seam = np.exp(-(dd / 0.0022) ** 2)
        col *= (1 - 0.30 * seam[..., None])
        height -= 0.0014 * seam
    # manchas oscuras / suciedad
    st = smoothstep(0.62, 0.78, fbm(Hpx, W_PX, 6, 6, r, 4)) * 0.35
    col *= (1 - st[..., None] * np.array([0.35, 0.45, 0.6], np.float32))
    # desgaste de bordes (0.05 m)
    edge = np.minimum(np.minimum(X, W - X), np.minimum(Y, D - Y))
    col *= (1 - 0.30 * smoothstep(0.06, 0.0, edge))[..., None]
    # --- bandas naranjas pintadas (posiciones medidas en la foto)
    bands = [((20, 425), (915, 240), 0.21), ((440, 335), (555, 125), 0.18), ((595, 295), (685, 100), 0.16)]
    paint = np.zeros((Hpx, W_PX), np.float32)
    for a, b, wd in bands:
        la, lb = tp(*a), tp(*b)
        pa, pb = (la[0] + W / 2, D / 2 - la[1]), (lb[0] + W / 2, D / 2 - lb[1])
        d = seg_dist(X, Y, pa, pb)
        wn = (fbm(Hpx, W_PX, 40, 40, r, 2) - 0.5) * 0.012
        paint = np.maximum(paint, smoothstep(wd / 2 + 0.004 + wn, wd / 2 - 0.004 + wn, d))
    wear = smoothstep(0.35, 0.65, fbm(Hpx, W_PX, 30, 30, r, 3))
    paint *= (0.78 + 0.22 * wear)
    org = rgb(168, 116, 64) * (1 + (grain[..., None] - 0.5) * 0.18) * (1 + (mott[..., None] - 0.5) * 0.15)
    col = col * (1 - paint[..., None]) + org * paint[..., None]
    height += paint * 0.0004
    # --- cables finos (lineas tenues) alrededor de la base de la antena
    wires = [((150, 235), (250, 195)), ((250, 195), (355, 250)), ((355, 250), (440, 285)), ((150, 235), (240, 330)), ((130, 255), (265, 215)), ((420, 270), (470, 305)), ((300, 330), (470, 285))]
    wm = np.zeros((Hpx, W_PX), np.float32)
    for a, b in wires:
        la, lb = tp(*a), tp(*b)
        wm = np.maximum(wm, np.exp(-(seg_dist(X, Y, (la[0] + W / 2, D / 2 - la[1]), (lb[0] + W / 2, D / 2 - lb[1])) / 0.0035) ** 2))
    col *= (1 - 0.30 * wm[..., None])
    return gain(col, GAIN_TOP), height, ppm


def tex_side():
    SX, SY = 2.6, 1.8
    Wpx = 2048
    Hpx = int(round(Wpx * SY / SX))
    ppm = Wpx / SX
    X, Y = grid_xy(Hpx, Wpx, SX, SY)
    r = np.random.default_rng(SEED + 2)
    streak = fbm(Hpx, Wpx, 2, 90, r, 3, 0.55)
    grain = fbm(Hpx, Wpx, 14, 400, r, 2, 0.5)
    mott = fbm(Hpx, Wpx, 3, 3, r, 5, 0.55)
    col = np.ones((Hpx, Wpx, 3), np.float32) * rgb(172, 154, 118)
    col *= (1 + (streak[..., None] - 0.5) * 0.04 + (grain[..., None] - 0.5) * 0.08 + (mott[..., None] - 0.5) * 0.24)
    # suciedad: oscurece hacia el suelo y bajo las esquinas
    dirt = smoothstep(0.55, 0.0, Y) * (0.5 + 0.7 * fbm(Hpx, Wpx, 5, 12, r, 4))
    col *= (1 - 0.52 * np.clip(dirt, 0, 1)[..., None] * np.array([0.8, 1.0, 1.25], np.float32))
    # goteras verticales desde el borde superior
    for x0 in np.concatenate([r.uniform(0.2, 2.4, 9)]):
        wd = r.uniform(0.01, 0.035)
        ln = r.uniform(0.25, 0.9)
        g = np.exp(-((X - x0) / wd) ** 2) * smoothstep(SY - ln, SY, Y) * 0.22
        col *= (1 - g[..., None] * np.array([0.5, 0.6, 0.8], np.float32))
    # manchas naranja desvaidas (parches oxidados)
    for (cx, cy, sx, sy_) in ((2.05, 0.35, 0.10, 0.09), (0.62, 0.52, 0.12, 0.08), (1.3, 0.22, 0.07, 0.07)):
        m = smoothstep(1.0, 0.7, np.hypot((X - cx) / sx, (Y - cy) / sy_)) * 0.5 * (0.6 + 0.4 * grain)
        col = col * (1 - m[..., None]) + rgb(165, 104, 56) * m[..., None]
    # bordes
    edge = np.minimum(np.minimum(X, SX - X), np.minimum(Y, SY - Y))
    col *= (1 - 0.22 * smoothstep(0.05, 0.0, edge))[..., None]
    height = grain * 0.0006 + streak * 0.0006
    return gain(col, GAIN_SIDE), height, ppm


def tex_metal(name="metal", n=1024, tint=(1, 1, 1), scale=1.0):
    r = np.random.default_rng(SEED + 5)
    h = n
    X, Y = grid_xy(h, n, 1, 1)
    base = fbm(h, n, 6, 6, r, 4)
    fine = fbm(h, n, 120, 120, r, 2)
    col = np.ones((h, n, 3), np.float32) * rgb(98, 90, 82) * np.array(tint, np.float32)
    col *= (1 + (base[..., None] - 0.5) * 0.7 + (fine[..., None] - 0.5) * 0.35)
    rust = smoothstep(0.58, 0.74, fbm(h, n, 9, 9, r, 4))
    col = col * (1 - rust[..., None] * 0.6) + rgb(98, 62, 38) * rust[..., None] * 0.6
    # arañazos claros
    sc = np.zeros((h, n), np.float32)
    for _ in range(70):
        p0 = r.random(2)
        ang = r.uniform(0, math.pi)
        ln = r.uniform(0.05, 0.25)
        p1 = p0 + ln * np.array([math.cos(ang), math.sin(ang)])
        sc = np.maximum(sc, np.exp(-(seg_dist(X, Y, p0, p1) / 0.0016) ** 2) * r.uniform(0.3, 1.0))
    col = col + sc[..., None] * 0.22
    height = fine * 0.0008 + base * 0.0006 - sc * 0.0004
    rough = np.clip(0.58 + (fine - 0.5) * 0.5 + rust * 0.3, 0.3, 0.95)
    metal = np.clip(0.55 - rust * 0.45, 0, 1)
    return col, height, n / (0.6 / scale), rough, metal


# =============================================================== MATERIALES
def build_mats():
    M = {}
    c, hgt, ppm = tex_top()
    M["top"] = pbr_mat("casa_top", c, hgt, ppm, 0.82, 0.0, 0.8)
    c, hgt, ppm = tex_side()
    M["side"] = pbr_mat("casa_lado", c, hgt, ppm, 0.85, 0.0, 0.8)
    c, hgt, ppm, ro, me = tex_metal()
    M["metal"] = pbr_mat("casa_metal", c, hgt, ppm, ro, me, 1.0)
    c, hgt, ppm, ro, me = tex_metal(tint=(2.6, 2.6, 2.6))
    M["pipe"] = make_mat("casa_tuberia", color=tuple(srgb2lin(rgb(215, 212, 198))) + (1,), rough=0.5, metal=0.45)
    M["blue"] = make_mat("antena_azul", color=tuple(srgb2lin(rgb(28, 86, 128))) + (1,), rough=0.38, metal=0.35)
    M["yellow"] = make_mat("antena_amarillo", color=tuple(srgb2lin(rgb(235, 196, 36))) + (1,), rough=0.42, metal=0.3)
    M["white"] = make_mat("antena_blanco", color=tuple(srgb2lin(rgb(222, 226, 226))) + (1,), rough=0.35, metal=0.2)
    M["mast"] = make_mat("antena_mastil", color=tuple(srgb2lin(rgb(150, 150, 152))) + (1,), rough=0.4, metal=0.7)
    return M


# =============================================================== GEOMETRIA
def body(M):
    """Caja con chaflan (0.012) y UV planares por cara."""
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    for v in bm.verts:
        v.co = Vector((v.co.x * W, v.co.y * D, v.co.z * H))        # X=w, Y=d(profundidad), Z=h (Blender)
        v.co.z += H / 2
    bmesh.ops.bevel(bm, geom=bm.edges[:], offset=0.014, segments=2, profile=0.5, affect="EDGES")
    me = bpy.data.meshes.new("casa_cuerpo")
    uv = bm.loops.layers.uv.new("UVMap")
    for f in bm.faces:
        n = f.normal
        for lp in f.loops:
            x, yb, z = lp.vert.co.x, lp.vert.co.y, lp.vert.co.z      # Blender: yb = -z_motor
            zm = -yb
            if n.z > 0.5:        # tapa
                lp[uv].uv = ((x + W / 2) / W, (D / 2 - zm) / D)
            elif abs(n.y) >= abs(n.x):    # frente/atras
                lp[uv].uv = ((x + W / 2) / 2.6 + (0.0 if n.y < 0 else 0.0), z / 1.8)
            else:                          # lados
                lp[uv].uv = ((zm + D / 2) / 2.6 + (0.45 if n.x < 0 else 0.0), z / 1.8)
        f.material_index = 0 if n.z > 0.5 else 1
    bm.to_mesh(me)
    bm.free()
    me.materials.append(M["top"])
    me.materials.append(M["side"])
    ob = bpy.data.objects.new("casa_cuerpo", me)
    bpy.context.scene.collection.objects.link(ob)
    # chaflanes: normales suaves solo en los biseles
    me.polygons.foreach_set("use_smooth", [False] * len(me.polygons))
    return ob


def bolt(m, p, r=0.024, hh=0.02, axis="y"):
    m.cyl(p, r, hh, M_["metal"], n=8, axis=axis, caps=True)


def corner_bracket(m, sx, sz, top=True):
    t = 0.05
    ARM, WID, DROP = 0.35, 0.15, 0.30
    mt = M_["metal"]
    yb = H if top else 0.0
    sgn = 1 if top else -1
    # brazos sobre la tapa (o el suelo)
    cx, cz = sx * (W / 2 - ARM / 2), sz * (D / 2 - WID / 2)
    m.box((cx, yb + sgn * t / 2 * (1 if top else 1), cz), (ARM, t, WID), mt, uvscale=0.6) if top else None
    cx2, cz2 = sx * (W / 2 - WID / 2), sz * (D / 2 - ARM / 2)
    if top:
        m.box((cx2, yb + t / 2, cz2), (WID, t, ARM), mt, uvscale=0.6)
    # tiras verticales sobre las dos caras
    ydc = (H - DROP / 2) if top else DROP / 2
    m.box((sx * (W / 2 - WID / 2), ydc, sz * (D / 2 + t / 2)), (WID, DROP, t), mt, uvscale=0.6)
    m.box((sx * (W / 2 + t / 2), ydc, sz * (D / 2 - WID / 2)), (t, DROP, WID), mt, uvscale=0.6)
    # remaches
    if top:
        for k in (0.08, 0.26):
            bolt(m, (sx * (W / 2 - k), H + t + 0.007, sz * (D / 2 - WID / 2)), axis="y")
            bolt(m, (sx * (W / 2 - WID / 2), H + t + 0.007, sz * (D / 2 - k)), axis="y")
    for k in (0.06, 0.22):
        yy = (H - k) if top else k
        bolt(m, (sx * (W / 2 - WID / 2), yy, sz * (D / 2 + t + 0.007)), axis="z")
        bolt(m, (sx * (W / 2 + t + 0.007), yy, sz * (D / 2 - WID / 2)), axis="x")


def antenna_and_plates(m):
    mt = M_["metal"]
    # placas de metal sobre la tapa
    plates = [((205, 370), (0.20, 0.55), 3), ((388, 360), (0.20, 0.50), 3), ((675, 405), (0.45, 0.14), 2)]
    pcs = []
    for (cp, (sx_, sz_), nb) in plates:
        lx, lz = tp(*cp)
        pcs.append((lx, lz))
        m.box((lx, H + 0.015, lz), (sx_, 0.03, sz_), mt, uvscale=0.6)
        for i in range(nb):
            if sz_ > sx_:
                bolt(m, (lx, H + 0.037, lz + (i - (nb - 1) / 2) * sz_ * 0.36), r=0.022, hh=0.018)
            else:
                bolt(m, (lx + (i - (nb - 1) / 2) * sx_ * 0.6, H + 0.037, lz), r=0.022, hh=0.018)
    # mastil
    base_px = (270 + 295 / 6.0, 170 + 262 / 6.0)
    top_px = (270 + 295 / 6.0, 170 + 85 / 6.0)
    bp = gnd(*base_px, plane=H)
    top_h = float(solve_h(bp, top_px[1]))
    mlx, mlz = to_local(F, *base_px, plane=H)
    print("[casa] mastil alto", top_h)
    m.tube([(mlx, H + 0.1, mlz), (mlx, H + top_h, mlz)], 0.02, M_["mast"], sides=8)
    # tripode azul: arco desde una placa a la otra pasando por la base del mastil + arco perpendicular
    (l1x, l1z), (l2x, l2z) = pcs[0], pcs[1]
    cxm, czm = (l1x + l2x) / 2, (l1z + l2z) / 2
    pts = []
    for k in range(17):
        t = k / 16
        ang = math.pi * t
        pts.append((cxm + (l1x - cxm) * 0.55 * math.cos(ang), H + 0.03 + 0.34 * math.sin(ang) ** 0.6, czm + (l1z - czm) * 0.55 * math.cos(ang)))
    m.tube(pts, 0.022, M_["blue"], sides=8)
    pts = []
    for k in range(13):
        t = k / 12
        ang = math.pi * t
        pts.append((cxm + 0.09 * math.cos(ang) + 0.0, H + 0.03 + 0.28 * math.sin(ang) ** 0.6, czm + 0.16 * math.cos(ang) * 0 + 0.20 * math.cos(ang)))
    m.tube(pts, 0.018, M_["blue"], sides=8)
    # travesanos azules en cruz (a la altura del extremo del mastil)
    hh = top_h

    def up(cx, cy, dh):
        lx, lz = tp(cx, cy, hh=dh)
        return (lx, H + dh, lz)

    m.tube([up(185, 148, hh), up(400, 15, hh)], 0.016, M_["blue"], sides=6)
    m.tube([up(295, 85, hh), up(480, 165, hh)], 0.016, M_["blue"], sides=6)
    m.tube([up(235, 118, hh), up(295, 85, hh)], 0.016, M_["blue"], sides=6)
    # lazos amarillos (estadio) en el plano horizontal
    for (a, b, wd, dh) in (((125, 82), (300, 10), 22, 0.66), ((290, 158), (465, 72), 22, 0.58)):
        pa, pb = np.array(a, float), np.array(b, float)
        dv = (pb - pa) / np.linalg.norm(pb - pa)
        nv = np.array([-dv[1], dv[0]])
        pts2 = []
        for k in range(13):               # extremo b: semicirculo de -nv a +nv pasando por +dv
            a_ = -math.pi / 2 + k / 12 * math.pi
            pts2.append(pb + wd * (math.sin(a_) * nv + math.cos(a_) * dv))
        for k in range(13):               # extremo a
            a_ = -math.pi / 2 + k / 12 * math.pi
            pts2.append(pa + wd * (-math.sin(a_) * nv - math.cos(a_) * dv))
        ptsw = []
        for p_ in pts2:
            lx, lz = tp(p_[0], p_[1], hh=dh)
            ptsw.append((lx, H + dh, lz))
        m.tube(ptsw, 0.019, M_["yellow"], sides=6, closed=True)
    # varilla blanca fina
    wa, wb = (365, 205), (530, 100)
    m.tube([up(*wa, 0.50), up(*wb, 0.55)], 0.007, M_["white"], sides=6)


def pipe(m):
    px = -W / 2 - 0.10
    pz = 0.0
    mp = M_["pipe"]
    R = 0.085
    m.cyl((px, 0.42, pz), R, 0.84, mp, n=18, axis="y", caps=False)
    for yy in (0.03, 0.30, 0.70):                       # abrazaderas / juntas
        m.cyl((px, yy, pz), R + 0.012, 0.045, mp, n=18, axis="y", caps=True)
    # codo superior hacia la pared (cuarto de toro) y tramo corto horizontal
    pts = []
    for k in range(9):
        a_ = math.pi / 2 * k / 8
        pts.append((px + 0.10 * (1 - math.cos(a_)), 0.84 + 0.10 * math.sin(a_), pz))
    m.tube([(px, 0.80, pz)] + pts + [(px + 0.20, 0.94, pz), (-W / 2 + 0.01, 0.94, pz)], R * 0.95, mp, sides=16)
    m.cyl((px + 0.05, 0.94, pz), R + 0.012, 0.05, mp, n=16, axis="x", caps=True)
    # soportes a la pared
    for yy in (0.18, 0.55):
        m.box((-W / 2 - 0.045, yy, pz), (0.09, 0.05, 0.14), M_["metal"], uvscale=0.6)


def main():
    global M_
    M_ = build_mats()
    ob = body(M_)
    m = Mesh("casa_piezas")
    for sx in (-1, 1):
        for sz in (-1, 1):
            corner_bracket(m, sx, sz, True)
            corner_bracket(m, sx, sz, False)
    antenna_and_plates(m)
    pipe(m)
    ob2 = m.finish()
    ob2.data.polygons.foreach_set("use_smooth", [False] * len(ob2.data.polygons))
    colm = Mesh("COL_casa_beige")
    dummy = make_mat("col_dummy")
    colm.box((0, H / 2, 0), (W, H, D), dummy)
    obc = colm.finish()
    export_glb([ob, ob2, obc], os.path.join(OUT, "casa_beige.glb"))
    return F


main_info = main()
print("[casa] listo")
