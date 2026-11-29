"""Protagonista (chico con gorro gris, sudadera amarilla, pantalón morado de campana, mochila negra), versión orgánica.

Todo se construye con secciones elípticas (loft) suavizadas con subdivisión, no con cajas: torso, mangas, piernas,
zapatillas, dedos, orejas, nariz, mechones. Cara pintada con textura suavizada (ojos grandes marrones con brillos,
pestañas, cejas, pecas, rubor, nariz y boca) proyectada de frente sobre una cabeza con mandíbula.

Salida: GLB con 5 piezas articulables (origen en la articulación): torso (con cabeza y mochila), brazo_I, brazo_D,
pierna_I, pierna_D. Frente = -Y de Blender (= +Z glTF), pies en z=0. Altura ~1,52 m.
Uso: blender -b -P obj_protagonista.py -- salida.glb
"""
import bpy, bmesh, sys, math, random, os
from mathutils import Vector, Matrix

POSE = os.environ.get("POSE", "1") == "1"
# Estilo Time Stranger (adolescente ~7 cabezas): remapeo de alturas. STYLE=chibi conserva el muñeco original.
STYLE = os.environ.get("STYLE", "ts")
ZK = [STYLE == "ts"]
_KN = [(0.0, 0.0), (0.15, 0.15), (0.72, 0.86), (1.00, 1.37)]
def Zf(z):
    if not ZK[0]:
        return z
    if z >= _KN[-1][0]:
        return z - _KN[-1][0] + _KN[-1][1]
    for (a0, b0), (a1, b1) in zip(_KN, _KN[1:]):
        if z <= a1:
            return b0 + (z - a0) * (b1 - b0) / (a1 - a0)
    return z
   # pose 3/4 con la mano en la cadera (fotos); POSE=0 = brazos colgando para animar

OUT = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "/tmp/protagonista.glb"
bpy.ops.wm.read_factory_settings(use_empty=True)
random.seed(7)

# ------------------------------------------------------------------ color / texturas
def lin(h):
    c = [int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(((x + 0.055) / 1.055) ** 2.4 if x > 0.04045 else x / 12.92 for x in c)

def s2l(c):
    return tuple(((x + 0.055) / 1.055) ** 2.4 if x > 0.04045 else x / 12.92 for x in c)

def mat(name, rgb, rough=0.85, metal=0.0, img=None):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*rgb, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    if img is not None:
        t = m.node_tree.nodes.new("ShaderNodeTexImage")
        t.image = img
        t.interpolation = "Linear"
        m.node_tree.links.new(t.outputs["Color"], b.inputs["Base Color"])
    return m

def paint(name, w, h, fn):
    im = bpy.data.images.new(name, w, h)
    px = []
    for y in range(h):
        for x in range(w):
            r, g, b = fn(x, y)
            px += [r, g, b, 1.0]
    im.pixels = px
    im.pack()
    return im

def hx(h):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (1, 3, 5))

def mixc(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))

def ss(e0, e1, x):
    t = max(0.0, min(1.0, (x - e0) / (e1 - e0)))
    return t * t * (3 - 2 * t)

# cara 128x112 (u: izquierda->derecha, v: abajo->arriba); ojos grandes del original
FW, FH = 128, 112
SKIN = hx("#eab98f")
def face(x, y):
    u, v = x / FW, y / FH
    c = SKIN
    for cx in (0.2, 0.8):  # rubor
        d = math.hypot((u - cx) / 0.13, (v - 0.34) / 0.09)
        c = mixc(c, hx("#e07a7c"), (1 - ss(0.1, 1.0, d)) * 0.85)
    c = mixc(c, hx("#d9a982"), (1 - ss(0.0, 1.0, math.hypot((u - 0.5) / 0.05, (v - 0.40) / 0.04))) * 0.5)
    for cx in (0.29, 0.71):
        sgn = -1 if cx < 0.5 else 1          # el ojo izq. de la imagen es el del lado -x
        px_, py_ = (u - cx) * FW, (v - 0.53) * FH
        py_ += px_ * 0.10 * sgn              # comisura externa algo más baja
        w = 20.0
        xx = px_ / w
        if abs(xx) < 1.0:
            yu = (17.5 if STYLE != "ts" else 12.5) * (1 - xx * xx) ** 0.75
            yl = (-13.5 if STYLE != "ts" else -8.8) * (1 - xx * xx) ** 0.9
            # exterior: pestaña/línea de párpado gruesa
            lid = 3.4
            if yl - 0.8 <= py_ <= yu + lid:
                if py_ > yu:
                    c = mixc(c, hx("#24150d"), 1 - ss(0.0, 0.8, py_ - yu - lid + 0.8) * 0.0)
                elif py_ < yl:
                    c = mixc(c, hx("#8a5a43"), 0.8)
                else:
                    eye = mixc(hx("#f7f0e8"), hx("#b9a595"), ss(2, 11, py_) * 0.8 + ss(-4, -9, py_) * 0.2)
                    dx_, dy_ = px_ - 0.8 * sgn * -1, py_ - 0.6
                    di = math.hypot(dx_ / (11.0 if STYLE != "ts" else 9.8), dy_ / (15.2 if STYLE != "ts" else 11.4))
                    if di < 1.0:
                        iris = mixc(hx("#4a2a15"), hx("#c98f55"), ss(-9, 8, py_))
                        iris = mixc(iris, hx("#2a190e"), ss(0.80, 1.0, di))
                        dp = math.hypot(dx_ / 5.6, (dy_ + 0.3) / 7.8)
                        iris = mixc(iris, hx("#120a06"), 1 - ss(0.85, 1.0, dp))
                        eye = mixc(eye, iris, 1 - ss(0.94, 1.0, di))
                    for (bx, by, br) in ((-4.2, 5.2, 3.6), (4.0, -4.8, 1.9)):
                        eye = mixc(eye, (1, 1, 1), 1 - ss(br * 0.6, br, math.hypot(px_ - bx, py_ - by)))
                    # sombra del párpado superior sobre el globo
                    eye = mixc(eye, hx("#5b3a2a"), (1 - ss(0.0, 3.5, yu - py_)) * 0.65)
                    c = eye
        bpx, bpy = (u - cx) * FW, (v - 0.72) * FH
        arc = bpy - (3.0 - (bpx / 13.0) ** 2 * 3.0) - (bpx * 0.30 if cx < 0.5 else -bpx * 0.30)
        brow = (1 - ss(2.2 if STYLE == "ts" else 3.4, 3.6 if STYLE == "ts" else 5.2, abs(arc))) * (1 - ss(12, 15, abs(bpx)))
        c = mixc(c, hx("#3d2616"), brow * 0.95)
    for (fx, fy) in ((0.14, 0.33), (0.19, 0.30), (0.25, 0.32), (0.86, 0.33), (0.81, 0.30), (0.75, 0.32)):
        c = mixc(c, hx("#c28c62"), (1 - ss(0.6, 1.8, math.hypot((u - fx) * FW, (v - fy) * FH))) * 0.8)
    mx, my = (u - 0.5) * FW, (v - 0.22) * FH
    curve = my - (mx / 11.0) ** 2 * 4.0 + 1.5
    mouth = (1 - ss(0.5, 1.6, abs(curve))) * (1 - ss(10, 12, abs(mx)))
    c = mixc(c, hx("#a35f4c"), mouth * 0.9)
    return c

# banda del gorro 256x32: letras rojas "ER" ... "DIG" sobre punto gris oscuro, placa plateada al centro
BW, BH = 256, 32
FONT = {"E": ["11111", "10000", "11110", "10000", "11111"], "R": ["11110", "10001", "11110", "10100", "10011"],
        "D": ["11110", "10001", "10001", "10001", "11110"], "I": ["11111", "00100", "00100", "00100", "11111"],
        "G": ["01111", "10000", "10011", "10001", "01110"], "T": ["11111", "00100", "00100", "00100", "00100"]}
def glyph_at(txt, x0, x, y, sc=3, gap=3, sy=4):
    for k, ch in enumerate(txt):
        gx = x0 + k * (5 * sc + gap)
        if gx <= x < gx + 5 * sc and 6 <= y < 6 + 5 * sy:
            return FONT[ch][4 - (y - 6) // sy][(x - gx) // sc] == "1"
    return False
def band(x, y):
    base = mixc(hx("#3a3a41"), hx("#34343a"), nz(x * 0.15, y * 0.15, 2.0) * 0.6)
    return base

def band_hi(X, Y):
    acc = [0.0, 0.0, 0.0]
    for dx, dy in ((0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)):
        c = band(int((X + dx) / 4), int((Y + dy) / 4)) if False else None
        # muestreo continuo del bitmap con bordes suavizados
        x, y = (X + dx) / 4.0, (Y + dy) / 4.0
        c = band(int(x), int(y))
        for i in range(3):
            acc[i] += c[i] / 4
    return tuple(acc)

def emblem(x, y):
    u, v = x / 64 - 0.5, y / 64 - 0.5
    d = math.hypot(u, v) * 2
    if d > 1.0:
        return hx("#d6282e")
    c = hx("#f4efe6") if d < 0.78 else hx("#d6282e")
    for ex in (-0.2, 0.2):
        if math.hypot(u - ex * 0.5, v - 0.12) < 0.055:
            c = hx("#d6282e")
    m_ = v + 0.10 - (u * 2.2) ** 2 * 0.35
    if abs(m_) < 0.035 and abs(u) < 0.2:
        c = hx("#d6282e")
    return c

def nz(x, y, k):
    return (math.sin(x * k * 1.7 + math.sin(y * k * 0.9) * 2.0) * math.sin(y * k * 1.3 - x * k * 0.4) + 1) * 0.5

def jeans(x, y):
    u, v = x / 128.0, y / 128.0   # u: alrededor, v: de abajo (0) a arriba (1)
    base = hx("#3b3562")
    c = mixc(base, hx("#4a4478"), nz(u * 12, v * 3, 2.2) * 0.40)  # vetas claras
    c = mixc(c, hx("#34316a"), nz(u * 5, v * 9, 2.0) * 0.20)
    c = mixc(c, hx("#8581c8"), max(0.0, nz(u * 7 + 3, v * 4, 3.0) - 0.72) * 1.2)  # desgaste
    return c

def hoodie(x, y):
    u, v = x / 128.0, y / 128.0
    base = hx("#dca418")
    c = mixc(base, hx("#d9a30f"), nz(u * 6, v * 5, 2.0) * 0.30)
    c = mixc(c, hx("#ffd24a"), max(0.0, nz(u * 4 + 1, v * 4, 2.2) - 0.65) * 0.9)
    return c


def shoe(x, y):
    u, v = x / 128.0, y / 128.0   # u: ancho, v: talón(0) -> punta(1)
    c = hx("#efebe0")
    c = mixc(c, hx("#d9d3c4"), nz(u * 9, v * 9, 2.0) * 0.25)
    # correas rojas cruzadas sobre el empeine (rombos)
    if False and 0.40 < v < 0.88 and 0.16 < u < 0.84:
        a = (u * 6.0 + v * 6.0) % 1.0
        b = (u * 6.0 - v * 6.0) % 1.0
        edge = ss(0.40, 0.36, a) if a < 0.40 else 0.0
        edge2 = ss(0.40, 0.36, b) if b < 0.40 else 0.0
        k = max(edge, edge2)
        c = mixc(c, hx("#c8242b"), k)
    # franja roja lateral del talón y puntera blanca
    if v < 0.30 and (u < 0.16 or u > 0.84):
        c = mixc(c, hx("#c8242b"), 0.9)
    if v > 0.88:
        c = mixc(c, hx("#f4f1e8"), 0.7)
    return c

M = {
    "jeans": mat("jeans", (1, 1, 1), 0.92, img=paint("jeans", 128, 128, jeans)),
    "hoodie": mat("hoodie", (1, 1, 1), 0.9, img=paint("hoodie", 128, 128, hoodie)),
    "emblema": mat("emblema", (1, 1, 1), 0.6, img=paint("emblema", 64, 64, emblem)),
    "piel": mat("piel", lin("#eab98f"), 0.7),
    "pelo": mat("pelo", lin("#2b1d14"), 0.7),
    "gorro": mat("gorro", lin("#4b4b52"), 0.97),
    "banda": mat("banda", (1, 1, 1), 0.65, img=paint("banda", BW * 4, BH * 4, band_hi)),
    "cara": mat("cara", (1, 1, 1), 0.7, img=paint("cara", FW * 2, FH * 2, lambda x, y: face(x / 2.0, y / 2.0))),
    "sud": mat("sudadera", lin("#dba318"), 0.93),
    "sud_osc": mat("sudadera_sombra", lin("#a8770c"), 0.93),
    "sud_int": mat("sudadera_int", lin("#2b3045"), 0.95),
    "cuerda": mat("cuerda", lin("#8f929a"), 0.55, 0.3),
    "colg": mat("colgante", lin("#c4c7cf"), 0.42, 0.8),
    "rojo": mat("rojo", lin("#c4262c"), 0.7),
    "rojo2": mat("rojo2", lin("#d9232b"), 0.32),
    "blanco": mat("blanco", lin("#ece9e0"), 0.8),
    "pant": mat("pantalon", lin("#37356a"), 0.95),
    "dobl": mat("dobladillo", lin("#b8b3cf"), 0.95),
    "mochila": mat("mochila", lin("#e2432a") if STYLE != "ts" else lin("#26252b"), 0.8),
    "mochila_r": mat("mochila_r", lin("#7c2027"), 0.8),
    "mochila_n": mat("mochila_n", lin("#1e1e24"), 0.85),
    "suela": mat("suela", lin("#b88a4a"), 0.85),
    "gris": mat("zapa_gris", lin("#ede8dc"), 0.75),
    "zapa": mat("zapa", (1, 1, 1), 0.6, img=paint("zapa", 128, 128, shoe)),
}

# ------------------------------------------------------------------ utilidades de modelado
def smooth(o):
    for p in o.data.polygons:
        p.use_smooth = True

def subsurf(o, lv=1):
    md = o.modifiers.new("ss", "SUBSURF")
    md.levels = md.render_levels = lv

def resample(rings, n):
    """interpola (Catmull-Rom) los anillos para tener más cortes de arista donde dibujar pliegues"""
    m = len(rings)
    out = []
    for k in range(n):
        x = k * (m - 1) / (n - 1)
        i = min(int(x), m - 2)
        u = x - i
        p0, p1, p2, p3 = rings[max(i - 1, 0)], rings[i], rings[i + 1], rings[min(i + 2, m - 1)]
        out.append(tuple(0.5 * ((2 * p1[c]) + (p2[c] - p0[c]) * u + (2 * p0[c] - 5 * p1[c] + 4 * p2[c] - p3[c]) * u * u + (3 * p1[c] - p0[c] - 3 * p2[c] + p3[c]) * u ** 3) for c in range(5)))
    return out

def loft(name, rings, m, segs=28, axis="z", sub=1, uv=False, cap_bottom=True, cap_top=True, ufront=0.0, disp=None, dense=0):
    """rings: (t, rx, ry, cx, cy). axis z: sección en XY a lo largo de Z. axis y: sección en XZ a lo largo de Y."""
    bm = bmesh.new()
    uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
    grid = []
    if dense:
        rings = resample(rings, dense)
    for (t, rx, ry, cx, cy) in rings:
        row = []
        for j in range(segs):
            a = 2 * math.pi * j / segs
            kd = disp(a, t) if disp else 1.0
            px, py = cx + rx * kd * math.cos(a), cy + ry * kd * math.sin(a)
            p = Vector((px, py, Zf(t))) if axis == "z" else Vector((px, t, Zf(cy) + (py - cy)))
            row.append(bm.verts.new(p))
        grid.append(row)
    n = len(rings)
    for i in range(n - 1):
        for j in range(segs):
            j2 = (j + 1) % segs
            f = bm.faces.new((grid[i][j], grid[i][j2], grid[i + 1][j2], grid[i + 1][j]))
            if uv:
                vs = [i / (n - 1), i / (n - 1), (i + 1) / (n - 1), (i + 1) / (n - 1)]
                us = [j / segs, (j + 1) / segs, (j + 1) / segs, j / segs]
                for l, uu, vv in zip(f.loops, us, vs):
                    l[uvl].uv = (uu + ufront, vv)
    if cap_bottom:
        bm.faces.new(grid[0][::-1])
    if cap_top:
        bm.faces.new(grid[-1])
    bm.normal_update()
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(M[m])
    smooth(o)
    if sub:
        subsurf(o, sub)
    return o

def blob(name, size, loc, m, seg=20, rot=(0, 0, 0)):
    loc = (loc[0], loc[1], Zf(loc[2]))
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=seg // 2, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True, rotation=True)
    o.data.materials.append(M[m])
    smooth(o)
    return o

def rbox(name, size, loc, m, r=0.03, rot=(0, 0, 0), sub=1):
    loc = (loc[0], loc[1], Zf(loc[2]))
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True, rotation=True)
    o.data.materials.append(M[m])
    bv = o.modifiers.new("bev", "BEVEL")
    bv.width, bv.segments, bv.limit_method = r, 3, "NONE"
    if sub:
        subsurf(o, sub)
    smooth(o)
    return o

def join(parts, name, origin):
    bpy.ops.object.select_all(action="DESELECT")
    for p in parts:
        p.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    o = bpy.context.object
    o.name = name
    for md in list(o.modifiers):
        bpy.ops.object.modifier_apply(modifier=md.name)
    bpy.context.scene.cursor.location = origin
    bpy.ops.object.origin_set(type="ORIGIN_CURSOR")
    return o


def catmull(pts, n):
    m = len(pts)
    out = []
    for k in range(n):
        x = k * (m - 1) / (n - 1)
        i = min(int(x), m - 2)
        u = x - i
        p0, p1, p2, p3 = pts[max(i - 1, 0)], pts[i], pts[i + 1], pts[min(i + 2, m - 1)]
        out.append(0.5 * ((2 * p1) + (p2 - p0) * u + (2 * p0 - 5 * p1 + 4 * p2 - p3) * u * u + (3 * p1 - p0 - 3 * p2 + p3) * u ** 3))
    return out

def tube(name, pts, rad, m, segs=22, n=26, disp=None, sub=1, caps=(True, True), uv=False):
    """tubo a lo largo de una trayectoria libre. pts: lista de Vector; rad: [(t 0..1, rx, ry)]"""
    pts = [Vector((p[0], p[1], Zf(p[2]))) for p in pts]
    path = catmull(pts, n)
    def rr(t):
        for (t0, a0, b0), (t1, a1, b1) in zip(rad, rad[1:]):
            if t0 <= t <= t1:
                k = (t - t0) / max(t1 - t0, 1e-6)
                k = k * k * (3 - 2 * k)
                return a0 + (a1 - a0) * k, b0 + (b1 - b0) * k
        return rad[-1][1], rad[-1][2]
    bm = bmesh.new()
    uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
    grid = []
    nv = None
    for i, c in enumerate(path):
        T = (path[min(i + 1, n - 1)] - path[max(i - 1, 0)]).normalized()
        if nv is None:
            ref = Vector((0, 1, 0)) if abs(T.y) < 0.9 else Vector((1, 0, 0))
            nv = (ref - T * ref.dot(T)).normalized()
        else:
            nv = (nv - T * nv.dot(T)).normalized()
        bv = T.cross(nv)
        t = i / (n - 1)
        rx, ry = rr(t)
        row = []
        for j in range(segs):
            a = 2 * math.pi * j / segs
            kd = disp(a, t) if disp else 1.0
            row.append(bm.verts.new(c + nv * (rx * kd * math.cos(a)) + bv * (ry * kd * math.sin(a))))
        grid.append(row)
    for i in range(n - 1):
        for j in range(segs):
            j2 = (j + 1) % segs
            f = bm.faces.new((grid[i][j], grid[i][j2], grid[i + 1][j2], grid[i + 1][j]))
            if uv:
                for l, uu, vv in zip(f.loops, [j / segs, (j + 1) / segs, (j + 1) / segs, j / segs], [i / (n - 1), i / (n - 1), (i + 1) / (n - 1), (i + 1) / (n - 1)]):
                    l[uvl].uv = (uu, vv)
    if caps[0]:
        bm.faces.new(grid[0][::-1])
    if caps[1]:
        bm.faces.new(grid[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(M[m])
    smooth(o)
    if sub:
        subsurf(o, sub)
    return o

def planar_uv(o, fn):
    bm = bmesh.new()
    bm.from_mesh(o.data)
    uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
    for f in bm.faces:
        for l in f.loops:
            l[uvl].uv = fn(l.vert.co)
    bm.to_mesh(o.data)
    bm.free()

def blob_b(name, size, loc, basis, m, seg=18):
    """esfera escalada y orientada con una base (columnas x,y,z)"""
    loc = (loc[0], loc[1], Zf(loc[2]))
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=seg // 2, location=(0, 0, 0))
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    o.matrix_world = Matrix.Translation(Vector(loc)) @ Matrix(basis).transposed().to_4x4()
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    o.data.materials.append(M[m])
    smooth(o)
    return o

def hand(wrist, d, side, curl=0.35, spread=1.0, tsg=1):
    """mano orientada: d = hacia donde apuntan los dedos, side = ancho de la mano"""
    wrist, d = Vector(wrist), Vector(d).normalized()
    side = (Vector(side) - d * Vector(side).dot(d)).normalized()
    nrm = d.cross(side)
    out = [blob_b("palma", (0.041, 0.019, 0.047), wrist + d * 0.040, (side, nrm, d), "piel", 18)]
    for k, off in enumerate((-0.027, -0.009, 0.009, 0.027)):
        ln = (0.050, 0.064, 0.060, 0.046)[k]
        st = wrist + d * 0.080 + side * off * spread
        sp = side * off * 0.25 * (spread - 0.5)
        pts = [st, st + d * ln * 0.5 + nrm * ln * curl * 0.15 + sp, st + d * ln * 0.88 + nrm * ln * curl * 0.50 + sp * 1.5, st + d * ln * 0.98 + nrm * ln * curl * 0.85 + sp * 2.0]
        out.append(tube("dedo", pts, [(0, .0092, .0105), (0.6, .0082, .0092), (1, .0058, .0064)], "piel", segs=10, n=8, sub=1))
    tb = wrist + d * 0.030 + side * 0.034 * tsg
    out.append(tube("pulgar", [tb, tb + d * 0.030 + side * 0.014 * tsg - nrm * 0.004, tb + d * 0.058 + side * 0.020 * tsg - nrm * 0.012], [(0, .0125, .0135), (1, .0072, .0080)], "piel", segs=10, n=8, sub=1))
    return out

def xform(objs, k=1.0, pivot=(0, 0, 0), dz=0.0):
    """escala k respecto a pivot y sube dz (aplicado a la malla)"""
    pv = Vector(pivot)
    for o in objs:
        o.location = pv + (o.location - pv) * k + Vector((0, 0, dz))
        o.scale = o.scale * k
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.transform_apply(location=True, scale=True)

def rot_about(objs, ang, pivot):
    pv = Vector(pivot)
    R = __import__("mathutils").Matrix.Rotation(ang, 3, "Z")
    for o in objs:
        o.location = pv + R @ (o.location - pv)
        o.rotation_euler.z += ang
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.transform_apply(location=True, rotation=True)

def folds(rings, amp, k, phase=0.0):
    """pliegues suaves del tejido: modula el radio por altura"""
    return [(t, rx * (1 + amp * math.sin(t * k + phase)), ry * (1 + amp * math.sin(t * k + phase)), cx, cy) for (t, rx, ry, cx, cy) in rings]


def clamp01(x):
    return max(0.0, min(1.0, x))

# ================================================================== piernas (origen en la cadera, z=0.80)
HIP = 0.72
for side, sx in (("I", 0.080), ("D", -0.080)):
    sg = 1 if sx > 0 else -1
    def cxs(t, sx=sx, sg=sg):
        return sx + sg * 0.045 * (1 - clamp01((t - 0.09) / 0.64))
    pr = [(HIP + 0.01, .076, .088), (0.62, .078, .092), (0.50, .082, .096), (0.40, .090, .098), (0.32, .100, .104), (0.27, .108, .108)]
    pr = [(t_, rx, ry, cxs(t_), 0.0) for (t_, rx, ry) in pr]
    def jean(a, t, sg=sg):
        creases = 0.030 * clamp01((0.66 - t) / 0.40) * math.sin(3 * a + 1.3 * sg + t * 9.0)
        knee = 0.018 * math.sin(t * 70.0) * clamp01(1 - abs(t - 0.50) / 0.12)
        crotch = 0.015 * math.sin(a * 3 + t * 22.0) * clamp01((t - 0.55) / 0.2)
        ankle = 0.045 * math.sin(t * 95.0 + a * 2.0) * clamp01((0.46 - t) / 0.16)
        return 1 + creases + knee + crotch + ankle
    parts = [loft("pierna", pr, "jeans", 40, sub=1, disp=jean, dense=22, uv=True)]
    cuff = [(0.275, .110, .110), (0.245, .120, .118), (0.18, .124, .122), (0.10, .122, .120), (0.085, .114, .112)]
    cuff = [(t_, rx, ry, cxs(t_), 0.0) for (t_, rx, ry) in cuff]
    parts.append(loft("dobl", cuff, "dobl", 40, sub=1, disp=lambda a, t, sg=sg: 1 + 0.025 * math.sin(a * 5 + sg) * clamp01((t - 0.1) / 0.1), dense=10))
    # zapatilla maciza (a lo largo de Y, frente = -Y)
    sh = [(0.090, .050, .046, sx, 0.050), (0.045, .075, .066, sx, 0.064), (-0.035, .088, .072, sx, 0.072), (-0.115, .090, .068, sx, 0.068), (-0.190, .076, .054, sx, 0.058), (-0.240, .046, .036, sx, 0.043)]
    def shoe_at(yy):
        for r0, r1 in zip(sh, sh[1:]):
            if r1[0] <= yy <= r0[0]:
                k = (yy - r0[0]) / (r1[0] - r0[0])
                return [r0[i] + (r1[i] - r0[i]) * k for i in (1, 2, 4)]
        return [sh[-1][1], sh[-1][2], sh[-1][4]]
    straps = []
    for y0 in (-0.015, -0.062, -0.109):
        for dirn in (1, -1):
            pts = []
            for i_ in range(7):
                f_ = i_ / 6.0
                dx_ = (f_ * 2 - 1) * 0.074
                yy = y0 + dirn * (f_ - 0.5) * 0.058
                rx_, ry_, cz_ = shoe_at(yy)
                pts.append((sx + dx_, yy, cz_ + ry_ * math.sqrt(max(0.02, 1 - (dx_ / rx_) ** 2)) + 0.010))
            straps.append(tube("correa", pts, [(0, .0165, .0065), (1, .0165, .0065)], "rojo2", segs=8, n=14, sub=0))
    zp = loft("zapa", sh, "zapa", 28, axis="y", sub=1, dense=12)
    planar_uv(zp, lambda c, sx=sx: ((c.x - sx) / 0.19 + 0.5, (0.10 - c.y) / 0.34))
    parts.append(zp)
    parts += straps
    parts.append(loft("suela", [(0.094, .052, .013, sx, 0.013), (0.0, .088, .018, sx, 0.016), (-0.13, .090, .017, sx, 0.016), (-0.22, .060, .013, sx, 0.014), (-0.246, .034, .010, sx, 0.011)], "suela", 28, axis="y", sub=1, dense=10))
    parts.append(blob("lengueta", (0.034, 0.030, 0.044), (sx, 0.020, 0.110), "blanco", 14))
    foot_yaw = {"D": -20, "I": 12}[side] if POSE else {"D": -8, "I": 8}[side]
    rot_about(parts[2:], math.radians(foot_yaw), (sx, 0.0, 0.0))
    lg = join(parts, f"pierna_{side}", (sx, 0, Zf(HIP)))
    if POSE:   # apoyo: pierna D (izq. de la imagen) atrás, pierna I adelante
        lg.rotation_euler = (math.radians({"D": 6, "I": -8}[side]), math.radians({"D": 5, "I": -5}[side]), 0)
        bpy.ops.object.select_all(action="DESELECT"); lg.select_set(True); bpy.context.view_layer.objects.active = lg
        bpy.ops.object.transform_apply(rotation=True)

# ================================================================== torso + cabeza + mochila (origen en la cintura, z=0.80)
t = []
tor = [(0.690, .132, .104), (0.712, .150, .116), (0.77, .150, .116), (0.86, .140, .108), (0.96, .140, .102), (1.02, .126, .094), (1.055, .082, .072)]
tor = [(t_, rx, ry, 0.0, 0.0) for (t_, rx, ry) in tor]
def hood_wr(a, tt):
    return 1 + 0.045 * math.sin(a * 4 + tt * 26.0) * clamp01((0.95 - tt) / 0.2) + 0.030 * math.sin(tt * 90.0) * clamp01((0.82 - tt) / 0.10)
t.append(loft("cuerpo", tor, "hoodie", 40, sub=1, disp=hood_wr, dense=18, uv=True))
t.append(loft("dobladillo", [(0.680, .132, .104, 0, 0), (0.704, .156, .120, 0, 0), (0.750, .154, .119, 0, 0), (0.775, .144, .111, 0, 0)], "sud_osc", 40, sub=1, disp=lambda a, tt: 1 + 0.02 * math.sin(a * 9), dense=8))
t.append(loft("capucha", [(0.97, .104, .090, 0, 0.0), (1.005, .128, .108, 0, 0.018), (1.040, .124, .104, 0, 0.030), (1.062, .100, .088, 0, 0.040), (1.050, .078, .070, 0, 0.040)], "sud", 36, sub=1, cap_top=False, disp=lambda a, tt: 1 + 0.06 * math.sin(a * 5 + 1.0), dense=14))
t.append(blob("capucha_atras", (0.105, 0.060, 0.085), (0, 0.095, 1.015), "sud", 20))
t.append(loft("cuello_int", [(1.12, .062, .056, 0, 0.0), (1.00, .060, .054, 0, 0.0)], "sud_int", 24, sub=0))
# bolsillo canguro con placa de dos botones, colgante con cadena y cordones de la capucha
t.append(blob("bolsillo", (0.122, 0.026, 0.062), (0.0, -0.100, 0.785), "sud_osc", 24))
t.append(blob("bolsillo_b", (0.112, 0.020, 0.052), (0.0, -0.108, 0.788), "sud", 24))
t.append(rbox("placa", (0.072, 0.010, 0.030), (0.0, -0.127, 0.808), "blanco", 0.006, sub=1))
for sx_ in (-0.021, 0.021):
    t.append(rbox("punto", (0.012, 0.006, 0.012), (sx_, -0.133, 0.808), "mochila_n", 0.003, sub=0))
t.append(rbox("colgante", (0.040, 0.008, 0.052), (0, -0.117, 0.925), "colg", 0.008, sub=1))
for sx_ in (0.040, -0.040):
    t.append(loft("cadena", [(1.03, .0035, .0035, sx_ * 1.2, -0.066), (0.99, .0035, .0035, sx_ * 1.15, -0.100), (0.95, .0035, .0035, sx_ * 0.6, -0.113), (0.94, .0035, .0035, 0.0, -0.115)], "cuerda", 6, sub=0))
for sx_ in (0.030, -0.030):
    t.append(tube("cordon", [(sx_, -0.088, 1.035), (sx_ * 1.1, -0.108, 0.99), (sx_ * 1.25, -0.114, 0.94)], [(0, .0045, .0045), (1, .0045, .0045)], "cuerda", segs=8, n=8, sub=0))
    t.append(blob("puntera_cordon", (0.006, 0.006, 0.012), (sx_ * 1.25, -0.115, 0.932), "colg", 8))
em = loft("emblema", [(-0.093, .040, .040, 0.058, 0.965), (-0.104, .041, .041, 0.058, 0.965), (-0.108, .036, .036, 0.058, 0.965)], "emblema", 36, axis="y", sub=0, cap_bottom=False, cap_top=True)
planar_uv(em, lambda c: ((c.x - 0.058) / 0.082 + 0.5, (c.z - Zf(0.965)) / 0.082 + 0.5))
t.append(em)
# petaca roja en el cinturón con pantalla
if STYLE != "ts":
    t.append(rbox("petaca", (0.058, 0.020, 0.075), (0.075, -0.112, 0.725), "rojo", 0.010, rot=(0, 0, math.radians(-6)), sub=1))
    t.append(rbox("petaca_pant", (0.030, 0.008, 0.035), (0.075, -0.124, 0.725), "mochila_n", 0.005, sub=0))
# mochila naranja y tirantes negros
t.append(rbox("mochila", (0.330, 0.170, 0.420), (0.015, 0.170, 0.93), "mochila", 0.045, sub=1))
t.append(rbox("mochila_b", (0.220, 0.060, 0.180), (0.015, 0.265, 0.86), "mochila" if STYLE != "ts" else "mochila_r", 0.030, sub=1))
for sx_ in (0.075, -0.075):
    t.append(loft("tirante", [(1.075, .024, .010, sx_, 0.020), (1.045, .026, .010, sx_ * 1.02, -0.030), (0.99, .026, .010, sx_ * 1.05, -0.098), (0.90, .026, .010, sx_ * 1.12, -0.110), (0.82, .024, .010, sx_ * 1.16, -0.094), (0.76, .020, .010, sx_ * 1.10, -0.020)], "mochila_n", 14, sub=1, dense=14))

# ---- cabeza
HEAD0 = len(t)
HZ = 1.19
RX, RY, RZ = 0.118, 0.108, 0.122
bpy.ops.mesh.primitive_uv_sphere_add(segments=56, ring_count=40, location=(0, 0, Zf(HZ)))
head = bpy.context.object
head.name = "cabeza"
head.data.materials.append(M["cara"])
bm = bmesh.new(); bm.from_mesh(head.data); uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
for v in bm.verts:
    x, y, z = v.co.x, v.co.y, v.co.z
    X, Y, Z = x * RX, y * RY, z * RZ
    if z < 0:  # mandíbula: estrecha y mentón adelantado
        f = 1 - 0.36 * (-z) ** 1.4
        X *= f
        Y = Y * (1 - 0.08 * (-z)) - 0.008 * (-z)
    # mejillas ligeramente llenas y frente algo hacia atrás
    if y < 0:
        Y *= 1 + 0.03 * math.exp(-((z + 0.25) / 0.35) ** 2) * (1 - abs(x))
    v.co = Vector((X, Y, Z))
W, H = 0.200, 0.190
for f in bm.faces:
    for l in f.loops:
        c = l.vert.co
        front = c.y < -0.012
        u = (c.x / W + 0.5) if front else 0.02
        vv = ((c.z + 0.006) / H + 0.5) if front else 0.02
        l[uvl].uv = (min(max(u, 0.01), 0.99), min(max(vv, 0.01), 0.99))
bm.to_mesh(head.data); bm.free()
smooth(head)
bpy.ops.object.select_all(action="DESELECT"); head.select_set(True); bpy.context.view_layer.objects.active = head
bpy.ops.object.transform_apply(location=True)
t.append(head)
for sx_ in (0.113, -0.113):
    t.append(blob("oreja", (0.012, 0.024, 0.032), (sx_, 0.006, HZ - 0.012), "piel", 14))
t.append(blob("nariz", (0.012, 0.016, 0.018), (0, -RY * 0.95, HZ - 0.030), "piel", 14))
t.append(loft("cuello", [(1.00, .046, .044, 0, 0.0), (1.09, .044, .042, 0, -0.002)], "piel", 20, sub=0))

# pelo: mechones puntiagudos (flequillo, patillas) y nuca
def spike(base, tip, w, mat_="pelo"):
    bx, by, bz = base
    tx, ty, tz = tip
    rings = []
    for f_, k in ((0.0, 1.0), (0.4, 0.95), (0.75, 0.62), (1.0, 0.10)):
        rings.append((bz + (tz - bz) * f_, w * k, w * 0.45 * k, bx + (tx - bx) * f_, by + (ty - by) * f_))
    return loft("mechon", rings, mat_, 10, sub=1)
def hsurf(x, zr):
    k = 1 - (x / RX) ** 2 - (zr / RZ) ** 2
    return -RY * math.sqrt(max(k, 0.01)) * 1.02
# flequillo: puntas que bajan sobre la frente siguiendo la curva de la cabeza
for i, fx in enumerate((-0.098, -0.075, -0.052, -0.028, -0.004, 0.020, 0.044, 0.068, 0.092)):
    zb = 0.100
    zt = 0.030 + 0.012 * ((i * 5) % 3) - 0.004 * abs(fx) * 20
    xt = fx * 1.12 + (0.012 if i % 2 else -0.008)
    t.append(spike((fx, hsurf(fx, zb) - 0.004, HZ + zb), (xt, hsurf(xt, zt - 0.006) - 0.012, HZ + zt - 0.006), 0.029))
for sx_ in (0.108, -0.108):
    sg_ = 1 if sx_ > 0 else -1
    for k, (zb, zt) in enumerate(((0.09, -0.020), (0.06, -0.050), (0.03, -0.072))):
        bxx = sx_ * (1 - 0.15 * k)
        t.append(spike((bxx, hsurf(bxx, zb) * 0.6, HZ + zb), (sx_ * 1.03, hsurf(sx_, zt) * 0.75 - 0.01, HZ + zt), 0.027))
for i, fx in enumerate((-0.088, -0.062, -0.036, -0.010, 0.016, 0.042, 0.066, 0.090)):
    zb = 0.118
    xt = fx * 1.05 + (0.010 if i % 2 else -0.010)
    zt = 0.062 + 0.010 * ((i * 3) % 3)
    t.append(spike((fx, hsurf(fx, zb) - 0.002, HZ + zb), (xt, hsurf(xt, zt) - 0.016, HZ + zt), 0.024))
t.append(blob("nuca", (0.122, 0.110, 0.115), (0, 0.016, HZ + 0.030), "pelo", 24))
# gorro: cúpula ajustada con banda gruesa
hat = [(HZ + 0.072, .126, .118), (HZ + 0.10, .128, .121), (HZ + 0.15, .126, .119), (HZ + 0.20, .117, .111), (HZ + 0.25, .099, .095), (HZ + 0.295, .065, .063), (HZ + 0.31, .044, .043), (HZ + 0.322, .018, .018)]
t.append(loft("gorro", [(a_, b_, c_, 0, 0.003) for (a_, b_, c_) in hat], "gorro", 96, sub=1, disp=lambda a, tt: 1 + 0.030 * math.sin(a * 24) * clamp01((HZ + 0.320 - tt) / 0.05) + 0.007 * math.sin(a * 96 + tt * 260.0), dense=24))
band_r = [(HZ + 0.058, .131, .122), (HZ + 0.065, .1385, .129), (HZ + 0.128, .141, .132), (HZ + 0.135, .134, .125)]
t.append(loft("banda", [(a_, b_, c_, 0, 0.003) for (a_, b_, c_) in band_r], "banda", 112, sub=0, uv=True, ufront=-0.25, disp=lambda a, tt: 1 + 0.030 * math.sin(a * 26) + 0.012 * math.sin(tt * 220.0), dense=8))
def letter3d(ch, deg, z, r=0.1425, h=0.060):
    cu = bpy.data.curves.new("l" + ch, "FONT")
    cu.body = ch
    cu.size = h
    cu.extrude = 0.005
    cu.bevel_depth = 0.0042
    cu.bevel_resolution = 2
    cu.align_x = "CENTER"
    cu.align_y = "CENTER"
    o = bpy.data.objects.new("letra" + ch, cu)
    bpy.context.collection.objects.link(o)
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.convert(target="MESH")
    o = bpy.context.object
    o.rotation_euler = (math.radians(90), 0, 0)
    bpy.ops.object.transform_apply(rotation=True)
    a_ = math.radians(deg)
    o.rotation_euler = (0, 0, a_)
    o.location = (r * math.sin(a_), -r * math.cos(a_), Zf(z))
    o.data.materials.append(M["rojo2"])
    smooth(o)
    return o
for ch, dg in (("E", -53), ("R", -33), ("D", 31), ("I", 47), ("G", 65), ("I", 83), ("T", 100)):
    t.append(letter3d(ch, dg, HZ + 0.095))
pl = rbox("placa_gorro", (0.082, 0.012, 0.052), (0, -0.1415, HZ + 0.096), "colg", 0.003, sub=0)
for q in pl.data.polygons:
    q.use_smooth = False
t.append(pl)
for rx_, rz_ in ((-0.031, -0.018), (0.031, -0.018), (-0.031, 0.018), (0.031, 0.018)):
    t.append(blob("remache", (0.0045, 0.0035, 0.0045), (rx_, -0.150, HZ + 0.096 + rz_), "colg", 8))
if POSE:
    rot_about(t[HEAD0:], math.radians(28), (0, 0, Zf(1.06)))
xform(t[HEAD0:], 1.30 if STYLE != "ts" else 1.0, (0, 0, Zf(1.055)), 0.0)
join(t, "torso", (0, 0, Zf(0.80)))

# ================================================================== brazos (origen en el hombro, z=1.00)
SZ = 1.00
def sleeve_disp(sg):
    def f(a, tt):
        return 1 + 0.050 * math.sin(tt * 70.0) * clamp01((0.92 - tt) / 0.5) + 0.050 * math.sin(a * 3 + tt * 17.0 + sg) + 0.075 * math.sin(tt * 46.0 + a * 1.5) * clamp01((tt - 0.45) / 0.35)
    return f
for side, sx in (("I", 0.150), ("D", -0.150)):
    sg = 1 if sx > 0 else -1
    if POSE and side == "D":   # mano en la cadera: codo hacia fuera, antebrazo vuelve al costado
        pts = [(sx * 0.85, 0.005, SZ + 0.040), (sx, 0.0, SZ - 0.01), (sx * 1.45, 0.018, 0.90), (sx * 1.85, 0.035, 0.82), (sx * 1.62, 0.005, 0.795), (sx * 1.38, -0.040, 0.770)]
        wr, dr, sd = Vector((sx * 1.38, -0.040, 0.770)), Vector((0.50, -0.30, -0.80)), Vector((0.0, -1.0, 0.0)).cross(Vector((0.5, -0.3, -0.8))) * -1
        curl = 0.55
    elif POSE:  # brazo I: cuelga ligeramente adelantado, mano girada hacia el muslo
        pts = [(sx * 0.85, 0.005, SZ + 0.040), (sx, 0.0, SZ - 0.01), (sx * 1.20, -0.018, 0.90), (sx * 1.38, -0.050, 0.78), (sx * 1.46, -0.095, 0.69)]
        wr, dr, sd = Vector((sx * 1.46, -0.095, 0.69)), Vector((-0.12, -0.34, -0.93)), Vector((1.0, -0.2, 0.0))
        curl = 0.40
    else:
        pts = [(sx * 0.85, 0.005, SZ + 0.040), (sx, 0.0, SZ - 0.01), (sx * 1.20, -0.018, 0.90), (sx * 1.34, -0.050, 0.78), (sx * 1.38, -0.075, 0.68)]
        wr, dr, sd = Vector((sx * 1.38, -0.075, 0.68)), Vector((0.0, -0.20, -0.98)), Vector((1.0, 0.0, 0.0))
        curl = 0.35
    parts = [tube("manga", pts, [(0, .050, .054), (0.12, .064, .066), (0.45, .062, .064), (0.80, .066, .068), (1.0, .062, .064)], "hoodie", segs=30, n=34, disp=sleeve_disp(sg), sub=1, uv=True)]
    dn = dr.normalized()
    cw = Vector((wr.x, wr.y, Zf(wr.z)))
    ZK_prev = ZK[0]; ZK[0] = False
    parts.append(tube("puno", [cw - dn * 0.040, cw - dn * 0.010, cw + dn * 0.012], [(0, .068, .070), (0.5, .072, .074), (1, .058, .060)], "sud_osc", segs=30, n=9, sub=1,
                      disp=lambda a, tt: 1 + 0.03 * math.sin(a * 14)))
    parts += hand(cw + dn * 0.004, dr, sd, curl=curl, spread=1.0, tsg=-sg if (POSE and side == "D") else sg)
    ZK[0] = ZK_prev
    join(parts, f"brazo_{side}", (sx, 0, Zf(SZ)))

bpy.ops.object.select_all(action="SELECT")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_apply=True, export_yup=True, export_image_format="AUTO")
print("OK", OUT)
