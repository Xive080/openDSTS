"""Protagonista (chico con gorro gris, sudadera amarilla, pantalón morado de campana, mochila negra), versión orgánica.

Todo se construye con secciones elípticas (loft) suavizadas con subdivisión, no con cajas: torso, mangas, piernas,
zapatillas, dedos, orejas, nariz, mechones. Cara pintada con textura suavizada (ojos grandes marrones con brillos,
pestañas, cejas, pecas, rubor, nariz y boca) proyectada de frente sobre una cabeza con mandíbula.

Salida: GLB con 5 piezas articulables (origen en la articulación): torso (con cabeza y mochila), brazo_I, brazo_D,
pierna_I, pierna_D. Frente = -Y de Blender (= +Z glTF), pies en z=0. Altura ~1,52 m.
Uso: blender -b -P obj_protagonista.py -- salida.glb
"""
import bpy, bmesh, sys, math, random
from mathutils import Vector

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
        d = math.hypot((u - cx) / 0.10, (v - 0.34) / 0.07)
        c = mixc(c, hx("#e8908a"), (1 - ss(0.2, 1.0, d)) * 0.55)
    c = mixc(c, hx("#d9a982"), (1 - ss(0.0, 1.0, math.hypot((u - 0.5) / 0.05, (v - 0.40) / 0.04))) * 0.5)
    for cx in (0.30, 0.70):
        px_, py_ = (u - cx) * FW, (v - 0.52) * FH
        d = math.hypot(px_ / 11.0, py_ / 12.5)
        edge = 1 - ss(0.93, 1.0, d)
        if edge > 0:
            eye = hx("#f6efe6")
            di = math.hypot(px_ / 8.6, (py_ + 0.8) / 10.0)
            if di < 1.0:
                iris = mixc(hx("#5a3820"), hx("#c8935a"), ss(-9, 9, py_))
                iris = mixc(iris, hx("#2a190e"), ss(0.82, 1.0, di))
                dp = math.hypot(px_ / 4.2, (py_ + 0.4) / 5.0)
                iris = mixc(iris, hx("#120a06"), 1 - ss(0.85, 1.0, dp))
                eye = mixc(eye, iris, 1 - ss(0.94, 1.0, di))
            eye = mixc(eye, hx("#bdaa98"), ss(5, 11, py_) * 0.55)
            for (bx, by, br) in ((-2.8, 3.6, 2.2), (2.8, -3.6, 1.2)):
                eye = mixc(eye, (1, 1, 1), 1 - ss(br * 0.7, br, math.hypot(px_ - bx, py_ - by)))
            c = mixc(c, eye, edge)
        dd = math.hypot(px_ / 12.0, (py_ - 0.5) / 13.6)
        lash = (1 - ss(0.0, 0.14, abs(dd - 1.0))) * ss(-4.0, 1.5, py_)
        c = mixc(c, hx("#2a1810"), lash)
        lo = (1 - ss(0.0, 0.05, abs(dd - 0.98))) * (1 - ss(-4, 0, py_)) * 0.35
        c = mixc(c, hx("#a47a5c"), lo)
        bpx, bpy = (u - cx) * FW, (v - 0.77) * FH
        arc = bpy - (3.0 - (bpx / 13.0) ** 2 * 3.0) - (bpx * 0.22 if cx < 0.5 else -bpx * 0.22)
        brow = (1 - ss(2.0, 3.4, abs(arc))) * (1 - ss(11, 14, abs(bpx)))
        c = mixc(c, hx("#4a2f1d"), brow * 0.9)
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
        "G": ["01111", "10000", "10011", "10001", "01110"]}
def glyph_at(txt, x0, x, y, sc=2, gap=2, sy=3):
    for k, ch in enumerate(txt):
        gx = x0 + k * (5 * sc + gap)
        if gx <= x < gx + 5 * sc and 8 <= y < 8 + 5 * sy:
            return FONT[ch][4 - (y - 8) // sy][(x - gx) // sc] == "1"
    return False
def band(x, y):
    base = mixc(hx("#3b3b42"), hx("#2c2c32"), ((x // 2 + y // 2) % 2) * 0.5)
    if 116 <= x < 140 and 7 <= y < 25:
        return mixc(hx("#c4c8d0"), hx("#8d9199"), (y - 7) / 18) if not (120 <= x < 136 and 11 <= y < 21) else hx("#6a6e76")
    if glyph_at("ER", 88, x, y) or glyph_at("DIG", 146, x, y):
        return hx("#d1242c")
    return base

def emblem(x, y):
    u, v = x / 64 - 0.5, y / 64 - 0.5
    d = math.hypot(u, v) * 2
    if d > 1.0:
        return hx("#d6282e")
    c = hx("#f4efe6") if d < 0.78 else hx("#d6282e")
    for ex in (-0.2, 0.2):
        if math.hypot(u - ex * 0.5, v - 0.12) < 0.055:
            c = hx("#d6282e")
    m_ = v + 0.10 + (u * 2.2) ** 2 * 0.35
    if abs(m_) < 0.035 and abs(u) < 0.2:
        c = hx("#d6282e")
    return c

def nz(x, y, k):
    return (math.sin(x * k * 1.7 + math.sin(y * k * 0.9) * 2.0) * math.sin(y * k * 1.3 - x * k * 0.4) + 1) * 0.5

def jeans(x, y):
    u, v = x / 128.0, y / 128.0   # u: alrededor, v: de abajo (0) a arriba (1)
    base = hx("#46437f")
    c = mixc(base, hx("#5a57a6"), nz(u * 12, v * 3, 2.2) * 0.40)  # vetas claras
    c = mixc(c, hx("#34316a"), nz(u * 5, v * 9, 2.0) * 0.20)
    c = mixc(c, hx("#8581c8"), max(0.0, nz(u * 7 + 3, v * 4, 3.0) - 0.72) * 1.2)  # desgaste
    for k in range(0, 8):  # costuras verticales finas
        if abs(u - k / 8.0) < 0.004:
            c = mixc(c, hx("#8a86d0"), 0.35)
    return c

def hoodie(x, y):
    u, v = x / 128.0, y / 128.0
    base = hx("#efb818")
    c = mixc(base, hx("#d9a30f"), nz(u * 6, v * 5, 2.0) * 0.30)
    c = mixc(c, hx("#ffd24a"), max(0.0, nz(u * 4 + 1, v * 4, 2.2) - 0.65) * 0.9)
    return c

M = {
    "jeans": mat("jeans", (1, 1, 1), 0.92, img=paint("jeans", 128, 128, jeans)),
    "hoodie": mat("hoodie", (1, 1, 1), 0.9, img=paint("hoodie", 128, 128, hoodie)),
    "emblema": mat("emblema", (1, 1, 1), 0.6, img=paint("emblema", 64, 64, emblem)),
    "piel": mat("piel", lin("#eab98f"), 0.7),
    "pelo": mat("pelo", lin("#2b1d14"), 0.7),
    "gorro": mat("gorro", lin("#4b4b52"), 0.97),
    "banda": mat("banda", (1, 1, 1), 0.65, img=paint("banda", BW, BH, band)),
    "cara": mat("cara", (1, 1, 1), 0.7, img=paint("cara", FW, FH, face)),
    "sud": mat("sudadera", lin("#efb818"), 0.93),
    "sud_osc": mat("sudadera_sombra", lin("#b98a0d"), 0.93),
    "sud_int": mat("sudadera_int", lin("#6e5a14"), 0.95),
    "cuerda": mat("cuerda", lin("#8f929a"), 0.55, 0.3),
    "colg": mat("colgante", lin("#c4c7cf"), 0.3, 0.85),
    "rojo": mat("rojo", lin("#c4262c"), 0.7),
    "blanco": mat("blanco", lin("#ece9e0"), 0.8),
    "pant": mat("pantalon", lin("#3f3c72"), 0.95),
    "dobl": mat("dobladillo", lin("#aaa6d8"), 0.95),
    "mochila": mat("mochila", lin("#e2432a"), 0.8),
    "mochila_n": mat("mochila_n", lin("#1e1e24"), 0.85),
    "suela": mat("suela", lin("#b88a4a"), 0.85),
    "gris": mat("zapa_gris", lin("#ede8dc"), 0.75),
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
            p = Vector((px, py, t)) if axis == "z" else Vector((px, t, py))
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
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=seg // 2, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True, rotation=True)
    o.data.materials.append(M[m])
    smooth(o)
    return o

def rbox(name, size, loc, m, r=0.03, rot=(0, 0, 0), sub=1):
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
        creases = 0.070 * clamp01((0.66 - t) / 0.40) * math.sin(6 * a + 1.3 * sg)
        knee = 0.018 * math.sin(t * 70.0) * clamp01(1 - abs(t - 0.50) / 0.12)
        crotch = 0.015 * math.sin(a * 3 + t * 22.0) * clamp01((t - 0.55) / 0.2)
        return 1 + creases + knee + crotch
    parts = [loft("pierna", pr, "jeans", 40, sub=1, disp=jean, dense=22, uv=True)]
    cuff = [(0.275, .110, .110), (0.245, .120, .118), (0.18, .124, .122), (0.10, .122, .120), (0.085, .114, .112)]
    cuff = [(t_, rx, ry, cxs(t_), 0.0) for (t_, rx, ry) in cuff]
    parts.append(loft("dobl", cuff, "dobl", 40, sub=1, disp=lambda a, t, sg=sg: 1 + 0.025 * math.sin(a * 5 + sg) * clamp01((t - 0.1) / 0.1), dense=10))
    # zapatilla maciza (a lo largo de Y, frente = -Y)
    sh = [(0.090, .046, .040, sx, 0.046), (0.045, .070, .058, sx, 0.058), (-0.035, .082, .062, sx, 0.064), (-0.115, .084, .058, sx, 0.060), (-0.190, .070, .046, sx, 0.050), (-0.235, .040, .031, sx, 0.038)]
    parts.append(loft("zapa", sh, "gris", 28, axis="y", sub=1, dense=12))
    parts.append(loft("suela", [(0.094, .052, .013, sx, 0.013), (0.0, .088, .018, sx, 0.016), (-0.13, .090, .017, sx, 0.016), (-0.22, .060, .013, sx, 0.014), (-0.246, .034, .010, sx, 0.011)], "suela", 28, axis="y", sub=1, dense=10))
    for k, yy in enumerate((-0.020, -0.062, -0.104)):
        parts.append(rbox("tira", (0.150, 0.026, 0.016), (sx, yy - 0.02, 0.131 - 0.005 * k), "rojo", 0.006, rot=(0, 0, math.radians(30 if k % 2 else -30)), sub=0))
    parts.append(rbox("tira_b", (0.020, 0.170, 0.012), (sx + 0.0, -0.075, 0.138), "rojo", 0.005, sub=0))
    parts.append(blob("lengueta", (0.034, 0.030, 0.044), (sx, 0.020, 0.110), "blanco", 14))
    rot_about(parts[2:], sg * math.radians(-8), (sx, 0.0, 0.0))
    join(parts, f"pierna_{side}", (sx, 0, HIP))

# ================================================================== torso + cabeza + mochila (origen en la cintura, z=0.80)
t = []
tor = [(0.690, .120, .094), (0.712, .136, .104), (0.77, .134, .102), (0.86, .124, .094), (0.96, .128, .094), (1.02, .114, .086), (1.055, .076, .068)]
tor = [(t_, rx, ry, 0.0, 0.0) for (t_, rx, ry) in tor]
def hood_wr(a, tt):
    return 1 + 0.045 * math.sin(a * 4 + tt * 26.0) * clamp01((0.95 - tt) / 0.2) + 0.030 * math.sin(tt * 90.0) * clamp01((0.82 - tt) / 0.10)
t.append(loft("cuerpo", tor, "hoodie", 40, sub=1, disp=hood_wr, dense=18, uv=True))
t.append(loft("dobladillo", [(0.680, .120, .094, 0, 0), (0.704, .142, .108, 0, 0), (0.750, .140, .106, 0, 0), (0.775, .128, .098, 0, 0)], "sud_osc", 40, sub=1, disp=lambda a, tt: 1 + 0.02 * math.sin(a * 9), dense=8))
t.append(loft("capucha", [(0.99, .098, .084, 0, 0.012), (1.035, .118, .102, 0, 0.022), (1.085, .114, .100, 0, 0.034), (1.125, .090, .082, 0, 0.040), (1.115, .072, .066, 0, 0.036)], "sud", 36, sub=1, cap_top=False, disp=lambda a, tt: 1 + 0.045 * math.sin(a * 5 + 1.0), dense=14))
t.append(blob("capucha_atras", (0.085, 0.050, 0.075), (0, 0.075, 1.02), "sud", 20))
t.append(loft("cuello_int", [(1.12, .062, .056, 0, 0.0), (1.00, .060, .054, 0, 0.0)], "sud_int", 24, sub=0))
# bolsillo canguro + etiqueta + colgante
t.append(blob("bolsillo", (0.085, 0.014, 0.045), (0, -0.098, 0.82), "sud_osc", 22))
t.append(blob("bolsillo_b", (0.075, 0.011, 0.036), (0, -0.105, 0.823), "sud", 22))
for sx_ in (0.036, -0.036):
    t.append(blob("boton", (0.011, 0.005, 0.011), (sx_, -0.115, 0.835), "blanco", 10))
t.append(rbox("colgante", (0.040, 0.008, 0.052), (0, -0.103, 0.925), "colg", 0.008, sub=1))
for sx_ in (0.040, -0.040):
    t.append(loft("cadena", [(1.03, .0035, .0035, sx_ * 1.2, -0.060), (0.99, .0035, .0035, sx_ * 1.15, -0.090), (0.95, .0035, .0035, sx_ * 0.6, -0.101), (0.94, .0035, .0035, 0.0, -0.103)], "cuerda", 6, sub=0))
em = blob("emblema", (0.038, 0.010, 0.038), (0.055, -0.100, 0.965), "emblema", 24)
# proyección frontal del decal
bm = bmesh.new(); bm.from_mesh(em.data); uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
for f in bm.faces:
    for l in f.loops:
        c = l.vert.co
        l[uvl].uv = (min(max(c.x / (0.038 * 2) + 0.5, 0.0), 1.0), min(max(c.z / (0.038 * 2) + 0.5, 0.0), 1.0))
bm.to_mesh(em.data); bm.free()
t.append(em)
# petaca roja en el cinturón con pantalla
t.append(rbox("petaca", (0.058, 0.020, 0.075), (0.075, -0.112, 0.725), "rojo", 0.010, rot=(0, 0, math.radians(-6)), sub=1))
t.append(rbox("petaca_pant", (0.030, 0.008, 0.035), (0.075, -0.124, 0.725), "mochila_n", 0.005, sub=0))
# mochila naranja y tirantes negros
t.append(rbox("mochila", (0.250, 0.110, 0.330), (0, 0.135, 0.95), "mochila", 0.040, sub=1))
t.append(rbox("mochila_b", (0.170, 0.040, 0.140), (0, 0.205, 0.89), "mochila", 0.025, sub=1))
for sx_ in (0.075, -0.075):
    t.append(loft("tirante", [(1.075, .024, .010, sx_, 0.020), (1.045, .026, .010, sx_ * 1.02, -0.030), (0.99, .026, .010, sx_ * 1.05, -0.088), (0.90, .026, .010, sx_ * 1.10, -0.098), (0.82, .024, .010, sx_ * 1.12, -0.080), (0.76, .020, .010, sx_ * 1.10, -0.020)], "mochila_n", 14, sub=1, dense=14))

# ---- cabeza
HEAD0 = len(t)
HZ = 1.19
RX, RY, RZ = 0.118, 0.108, 0.122
bpy.ops.mesh.primitive_uv_sphere_add(segments=56, ring_count=40, location=(0, 0, HZ))
head = bpy.context.object
head.name = "cabeza"
head.data.materials.append(M["cara"])
bm = bmesh.new(); bm.from_mesh(head.data); uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
for v in bm.verts:
    x, y, z = v.co.x, v.co.y, v.co.z
    X, Y, Z = x * RX, y * RY, z * RZ
    if z < 0:  # mandíbula: estrecha y mentón adelantado
        f = 1 - 0.24 * (-z) ** 1.5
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
t.append(blob("nariz", (0.010, 0.012, 0.013), (0, -RY * 0.965, HZ - 0.028), "piel", 14))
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
    t.append(spike((fx, hsurf(fx, zb) - 0.004, HZ + zb), (xt, hsurf(xt, zt) - 0.012, HZ + zt), 0.021))
for sx_ in (0.108, -0.108):
    sg_ = 1 if sx_ > 0 else -1
    for k, (zb, zt) in enumerate(((0.08, -0.012), (0.05, -0.035))):
        bxx = sx_ * (1 - 0.15 * k)
        t.append(spike((bxx, hsurf(bxx, zb) * 0.6, HZ + zb), (sx_ * 1.02, hsurf(sx_, zt) * 0.75 - 0.01, HZ + zt), 0.020))
t.append(blob("nuca", (0.122, 0.110, 0.115), (0, 0.016, HZ + 0.030), "pelo", 24))
# gorro: cúpula ajustada con banda gruesa
hat = [(HZ + 0.072, .126, .118), (HZ + 0.10, .131, .122), (HZ + 0.15, .132, .124), (HZ + 0.20, .122, .116), (HZ + 0.235, .098, .094), (HZ + 0.255, .055, .053), (HZ + 0.263, .020, .020)]
t.append(loft("gorro", [(a_, b_, c_, 0, 0.003) for (a_, b_, c_) in hat], "gorro", 44, sub=1, disp=lambda a, tt: 1 + 0.016 * math.sin(a * 44) * clamp01((HZ + 0.26 - tt) / 0.05), dense=14))
band_r = [(HZ + 0.058, .131, .122), (HZ + 0.065, .1385, .129), (HZ + 0.128, .141, .132), (HZ + 0.135, .134, .125)]
t.append(loft("banda", [(a_, b_, c_, 0, 0.003) for (a_, b_, c_) in band_r], "banda", 56, sub=0, uv=True, ufront=-0.25))
xform(t[HEAD0:], 1.0, (0, 0, 0), 0.0)

# ================================================================== brazos (origen en el hombro, z=1.00)
SZ = 1.00
for side, sx in (("I", 0.150), ("D", -0.150)):
    sg = 1 if sx > 0 else -1
    # manga holgada que cae y se arruga en el puño, con ligera flexión de codo hacia delante
    sl = [(SZ + 0.045, .050, .054, sx * 0.80, 0.0), (SZ + 0.005, .062, .064, sx, 0.0), (0.93, .060, .062, sx + sg * 0.020, -0.014),
          (0.86, .056, .060, sx + sg * 0.034, -0.040), (0.78, .058, .062, sx + sg * 0.038, -0.066), (0.700, .064, .066, sx + sg * 0.036, -0.074), (0.660, .062, .062, sx + sg * 0.034, -0.070)]
    def slv(a, tt, sg=sg):
        return 1 + 0.060 * math.sin(tt * 85.0) * clamp01((0.86 - tt) / 0.14) + 0.045 * math.sin(a * 3 + tt * 20.0 + sg)
    parts = [loft("manga", sl, "hoodie", 32, sub=1, disp=slv, dense=18, uv=True)]
    cu = [(0.668, .058, .058, sx + sg * 0.034, -0.070), (0.646, .062, .062, sx + sg * 0.034, -0.071), (0.612, .058, .058, sx + sg * 0.034, -0.070)]
    parts.append(loft("puno", cu, "sud_osc", 32, sub=1, dense=6))
    hx_, hy_ = sx + sg * 0.034, -0.070
    parts.append(blob("palma", (0.040, 0.020, 0.046), (hx_, hy_, 0.585), "piel", 18))
    for k, off in enumerate((-0.024, -0.008, 0.008, 0.024)):
        ln = (0.052, 0.064, 0.060, 0.046)[k]
        fx = hx_ + off
        parts.append(loft("dedo", [(0.560, .0085, .0105, fx, hy_ - 0.004), (0.560 - ln * 0.5, .0085, .0100, fx, hy_ - 0.012), (0.560 - ln, .0070, .0080, fx, hy_ - 0.020), (0.560 - ln - 0.006, .004, .005, fx, hy_ - 0.022)], "piel", 10, sub=1, dense=6))
    parts.append(loft("pulgar", [(0.600, .011, .012, hx_ - sg * 0.034, hy_ - 0.010), (0.570, .0105, .0115, hx_ - sg * 0.040, hy_ - 0.022), (0.545, .008, .009, hx_ - sg * 0.040, hy_ - 0.032)], "piel", 10, sub=1, dense=6))
    join(parts, f"brazo_{side}", (sx, 0, SZ))

bpy.ops.object.select_all(action="SELECT")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_apply=True, export_yup=True, export_image_format="AUTO")
print("OK", OUT)
