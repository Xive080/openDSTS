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
            px += [*s2l((r, g, b)), 1.0]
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
SKIN = hx("#f2d0a8")
def face(x, y):
    u, v = x / FW, y / FH
    c = SKIN
    for cx in (0.2, 0.8):  # rubor
        d = math.hypot((u - cx) / 0.10, (v - 0.34) / 0.07)
        c = mixc(c, hx("#eeaa8c"), (1 - ss(0.2, 1.0, d)) * 0.45)
    c = mixc(c, hx("#d9a982"), (1 - ss(0.0, 1.0, math.hypot((u - 0.5) / 0.05, (v - 0.40) / 0.04))) * 0.5)
    for cx in (0.30, 0.70):
        px_, py_ = (u - cx) * FW, (v - 0.52) * FH
        d = math.hypot(px_ / 9.2, py_ / 11.0)
        edge = 1 - ss(0.93, 1.0, d)
        if edge > 0:
            eye = hx("#f6efe6")
            di = math.hypot(px_ / 7.2, (py_ + 0.8) / 8.6)
            if di < 1.0:
                iris = mixc(hx("#3b2415"), hx("#a86f3f"), ss(-8, 9, py_))
                iris = mixc(iris, hx("#2a190e"), ss(0.82, 1.0, di))
                dp = math.hypot(px_ / 3.8, (py_ + 0.4) / 4.4)
                iris = mixc(iris, hx("#120a06"), 1 - ss(0.85, 1.0, dp))
                eye = mixc(eye, iris, 1 - ss(0.94, 1.0, di))
            eye = mixc(eye, hx("#bdaa98"), ss(5, 11, py_) * 0.55)
            for (bx, by, br) in ((-2.8, 3.6, 2.2), (2.8, -3.6, 1.2)):
                eye = mixc(eye, (1, 1, 1), 1 - ss(br * 0.7, br, math.hypot(px_ - bx, py_ - by)))
            c = mixc(c, eye, edge)
        dd = math.hypot(px_ / 10.2, (py_ - 0.5) / 12.0)
        lash = (1 - ss(0.0, 0.11, abs(dd - 1.0))) * ss(-3.0, 1.5, py_)
        c = mixc(c, hx("#2a1810"), lash)
        lo = (1 - ss(0.0, 0.05, abs(dd - 0.98))) * (1 - ss(-4, 0, py_)) * 0.35
        c = mixc(c, hx("#a47a5c"), lo)
        bpx, bpy = (u - cx) * FW, (v - 0.77) * FH
        arc = bpy - (2.5 - (bpx / 12.0) ** 2 * 3.0) + (bpx * 0.10 if cx < 0.5 else -bpx * 0.10)
        brow = (1 - ss(1.4, 2.6, abs(arc))) * (1 - ss(10, 13, abs(bpx)))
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
def glyph_at(txt, x0, x, y, sc=2, gap=2):
    for k, ch in enumerate(txt):
        gx = x0 + k * (5 * sc + gap)
        if gx <= x < gx + 5 * sc and 11 <= y < 11 + 5 * sc:
            return FONT[ch][4 - (y - 11) // sc][(x - gx) // sc] == "1"
    return False
def band(x, y):
    base = mixc(hx("#3b3b42"), hx("#2c2c32"), ((x // 2 + y // 2) % 2) * 0.5)
    if 118 <= x < 138 and 7 <= y < 25:
        return mixc(hx("#bfc3cb"), hx("#8d9199"), (y - 7) / 18) if not (121 <= x < 135 and 11 <= y < 21) else hx("#5a5e66")
    if glyph_at("ER", 90, x, y) or glyph_at("DIG", 142, x, y):
        return hx("#d1242c")
    return base

M = {
    "piel": mat("piel", lin("#efcca3"), 0.7),
    "pelo": mat("pelo", lin("#3a251a"), 0.75),
    "gorro": mat("gorro", lin("#3d3d44"), 0.95),
    "banda": mat("banda", (1, 1, 1), 0.65, img=paint("banda", BW, BH, band)),
    "cara": mat("cara", (1, 1, 1), 0.7, img=paint("cara", FW, FH, face)),
    "sud": mat("sudadera", lin("#ecb30c"), 0.93),
    "sud_osc": mat("sudadera_sombra", lin("#c48f08"), 0.93),
    "sud_int": mat("sudadera_int", lin("#6e5a14"), 0.95),
    "cuerda": mat("cuerda", lin("#8f929a"), 0.55, 0.3),
    "colg": mat("colgante", lin("#c4c7cf"), 0.3, 0.85),
    "rojo": mat("rojo", lin("#c4262c"), 0.7),
    "blanco": mat("blanco", lin("#ece9e0"), 0.8),
    "pant": mat("pantalon", lin("#46467c"), 0.95),
    "dobl": mat("dobladillo", lin("#b4b2e2"), 0.95),
    "mochila": mat("mochila", lin("#e2432a"), 0.8),
    "mochila_n": mat("mochila_n", lin("#1e1e24"), 0.85),
    "suela": mat("suela", lin("#c9a26a"), 0.85),
    "gris": mat("zapa_gris", lin("#f2efe8"), 0.8),
}

# ------------------------------------------------------------------ utilidades de modelado
def smooth(o):
    for p in o.data.polygons:
        p.use_smooth = True

def subsurf(o, lv=1):
    md = o.modifiers.new("ss", "SUBSURF")
    md.levels = md.render_levels = lv

def loft(name, rings, m, segs=28, axis="z", sub=1, uv=False, cap_bottom=True, cap_top=True, ufront=0.0):
    """rings: (t, rx, ry, cx, cy). axis z: sección en XY a lo largo de Z. axis y: sección en XZ a lo largo de Y."""
    bm = bmesh.new()
    uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
    grid = []
    for (t, rx, ry, cx, cy) in rings:
        row = []
        for j in range(segs):
            a = 2 * math.pi * j / segs
            px, py = cx + rx * math.cos(a), cy + ry * math.sin(a)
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

def folds(rings, amp, k, phase=0.0):
    """pliegues suaves del tejido: modula el radio por altura"""
    return [(t, rx * (1 + amp * math.sin(t * k + phase)), ry * (1 + amp * math.sin(t * k + phase)), cx, cy) for (t, rx, ry, cx, cy) in rings]

# ------------------------------------------------------------------ piernas (origen en la cadera)
HIP = 0.66
for side, sx in (("I", 0.098), ("D", -0.098)):
    sg = 1 if sx > 0 else -1
    pr = [(HIP + 0.01, .090, .094, sx, 0), (0.54, .096, .100, sx, 0), (0.42, .102, .104, sx, 0.004),
          (0.32, .112, .112, sx + sg * 0.004, 0.0), (0.24, .128, .124, sx + sg * 0.008, -0.004), (0.205, .136, .130, sx + sg * 0.01, -0.006)]
    parts = [loft("pierna", folds(pr, 0.035, 38.0, sg), "pant", 30, sub=1)]
    parts.append(loft("dobl", [(0.21, .142, .136, sx + sg * 0.01, -0.006), (0.185, .150, .144, sx + sg * 0.01, -0.006), (0.09, .150, .144, sx + sg * 0.01, -0.006), (0.075, .144, .138, sx + sg * 0.01, -0.006)], "dobl", 30, sub=1))
    sh = [(0.115, .060, .042, sx, 0.045), (0.06, .080, .056, sx, 0.058), (-0.02, .088, .056, sx, 0.058), (-0.11, .084, .050, sx, 0.052), (-0.19, .062, .036, sx, 0.040), (-0.225, .030, .022, sx, 0.030)]
    parts.append(loft("zapa", sh, "gris", 24, axis="y", sub=1))
    parts.append(loft("suela", [(0.118, .066, .016, sx, 0.016), (0.0, .092, .020, sx, 0.018), (-0.12, .090, .018, sx, 0.017), (-0.205, .056, .014, sx, 0.015), (-0.232, .030, .01, sx, 0.012)], "suela", 24, axis="y", sub=1))
    for k in range(3):
        parts.append(blob("tira", (0.092, 0.012, 0.010), (sx, -0.03 - 0.035 * k, 0.098 - 0.004 * k), "rojo", 10, rot=(0, 0, math.radians(18 if k % 2 else -18))))
    parts.append(blob("raya", (0.094, 0.060, 0.012), (sx, 0.04, 0.056), "rojo", 14))
    parts.append(blob("lengueta", (0.042, 0.028, 0.050), (sx, -0.018, 0.098), "blanco", 14))
    for k in range(3):
        parts.append(blob("cordon", (0.055, 0.007, 0.007), (sx, -0.045 - 0.032 * k, 0.092 - 0.006 * k), "rojo", 8, rot=(0, 0, math.radians(12 if k % 2 else -12))))
    join(parts, f"pierna_{side}", (sx, 0, HIP))

# ------------------------------------------------------------------ torso + cabeza + mochila (origen en la cintura)
t = []
torso_rings = [(0.585, .205, .150, 0, 0), (0.60, .218, .158, 0, 0), (0.64, .212, .152, 0, 0), (0.76, .198, .142, 0, 0),
               (0.88, .192, .138, 0, 0), (0.96, .178, .130, 0, 0), (1.01, .130, .108, 0, 0), (1.03, .090, .080, 0, 0)]
TK = 0.9
torso_rings = [(t_, rx * TK, ry * TK, cx, cy) for (t_, rx, ry, cx, cy) in torso_rings]
t.append(loft("cuerpo", folds(torso_rings, 0.018, 31.0), "sud", 36, sub=1))
t.append(loft("dobladillo", [(0.58, .194, .142, 0, 0), (0.60, .204, .150, 0, 0), (0.645, .200, .148, 0, 0), (0.66, .194, .141, 0, 0)], "sud_osc", 36, sub=1))
t.append(loft("capucha", [(0.985, .150, .125, 0, 0.012), (1.03, .165, .140, 0, 0.018), (1.085, .150, .130, 0, 0.022), (1.12, .120, .105, 0, 0.022), (1.10, .098, .086, 0, 0.018)], "sud", 32, sub=1, cap_top=False))
t.append(loft("cuello_int", [(1.09, .092, .080, 0, 0.0), (1.00, .085, .075, 0, 0.0)], "sud_int", 24, sub=0))
t.append(blob("bolsillo", (0.125, 0.020, 0.055), (0, -0.142, 0.715), "sud_osc", 22))
t.append(blob("bolsillo_b", (0.113, 0.016, 0.046), (0, -0.152, 0.718), "sud", 22))
for sx in (0.052, -0.052):
    t.append(blob("boton", (0.020, 0.008, 0.020), (sx, -0.168, 0.735), "blanco", 12))
t.append(rbox("colgante", (0.064, 0.012, 0.074), (0, -0.147, 0.862), "colg", 0.012, sub=1))
for sx in (0.042, -0.042):
    t.append(loft("cuerda", [(0.99, .006, .006, sx * 1.3, -0.128), (0.93, .006, .006, sx * 1.1, -0.145), (0.88, .006, .006, sx * 0.8, -0.148)], "cuerda", 8, sub=0))
t.append(blob("emblema", (0.052, 0.012, 0.052), (0.118, -0.138, 0.905), "rojo", 20))
t.append(blob("emblema_b", (0.034, 0.013, 0.034), (0.118, -0.145, 0.905), "blanco", 20))
t.append(blob("emblema_c", (0.018, 0.014, 0.018), (0.118, -0.150, 0.905), "rojo", 14))
t.append(rbox("mochila", (0.31, 0.13, 0.40), (0, 0.185, 0.80), "mochila", 0.045, sub=1))
t.append(rbox("bolsa_m", (0.22, 0.05, 0.16), (0, 0.27, 0.72), "mochila", 0.02, sub=1))
t.append(rbox("bolsillo_m", (0.18, 0.04, 0.10), (0, 0.255, 0.86), "mochila_n", 0.02, sub=1))
t.append(rbox("petaca", (0.075, 0.03, 0.095), (0.17, -0.105, 0.665), "rojo", 0.012, rot=(0, 0, math.radians(-20)), sub=1))
for sx in (0.115, -0.115):
    t.append(loft("tirante", [(1.0, .022, .012, sx, -0.095), (0.93, .024, .012, sx * 1.05, -0.134), (0.82, .024, .012, sx * 1.1, -0.142), (0.70, .022, .012, sx * 1.12, -0.130), (0.64, .02, .012, sx * 1.1, -0.06)], "mochila_n", 12, sub=1))

HEAD0 = len(t)
HZ = 1.21
RX, RY, RZ = 0.178, 0.165, 0.165
bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=32, location=(0, 0, HZ))
head = bpy.context.object
head.name = "cabeza"
head.data.materials.append(M["cara"])
bm = bmesh.new()
bm.from_mesh(head.data)
uvl = bm.loops.layers.uv.verify()
for v in bm.verts:
    x, y, z = v.co.x, v.co.y, v.co.z
    X, Y, Z = x * RX, y * RY, z * RZ
    if z < 0:  # mandíbula: se estrecha y avanza hacia el mentón
        f = 1 - 0.22 * (-z) ** 1.6
        X *= f
        Y = Y * (1 - 0.10 * (-z)) - 0.012 * (-z)
    v.co = Vector((X, Y, Z))
W, H = 0.255, 0.215
for f in bm.faces:
    for l in f.loops:
        c = l.vert.co
        front = c.y < -0.02
        u = (c.x / W + 0.5) if front else 0.02
        vv = ((c.z + 0.012) / H + 0.5) if front else 0.02
        l[uvl].uv = (min(max(u, 0.01), 0.99), min(max(vv, 0.01), 0.99))
bm.to_mesh(head.data)
bm.free()
smooth(head)
bpy.ops.object.select_all(action='DESELECT')
head.select_set(True)
bpy.context.view_layer.objects.active = head
bpy.ops.object.transform_apply(location=True)
t.append(head)
for sx in (0.172, -0.172):
    t.append(blob("oreja", (0.018, 0.034, 0.048), (sx, 0.005, HZ - 0.018), "piel", 14))
t.append(blob("nariz", (0.020, 0.022, 0.024), (0, -RY * 0.97, HZ - 0.040), "piel", 14))
t.append(loft("cuello", [(1.07, .060, .056, 0, 0.0), (1.12, .058, .054, 0, -0.003)], "piel", 18, sub=0))

def lock(x, ztop, length, w, tilt, ybase):
    zs = [ztop, ztop - length * 0.45, ztop - length * 0.8, ztop - length]
    rings = []
    for i, zz in enumerate(zs):
        k = (1.0, 0.95, 0.6, 0.12)[i]
        off = math.sin(i / 3 * math.pi * 0.5) * tilt
        rings.append((zz, w * k, 0.016 * k, x + off, ybase + 0.012 * i - 0.004 * abs(x) * 8))
    return loft("mechon", rings, "pelo", 10, sub=1)
for (fx, ln, w) in [(-0.135, 0.075, 0.035), (-0.09, 0.095, 0.03), (-0.045, 0.070, 0.04), (0.0, 0.100, 0.034), (0.045, 0.075, 0.04), (0.09, 0.095, 0.03), (0.135, 0.070, 0.035)]:
    t.append(lock(fx, HZ + 0.115, ln, w, -fx * 0.25, -0.150 + 0.20 * abs(fx) ** 2 * 4))
for sx in (0.168, -0.168):
    t.append(loft("patilla", [(HZ + 0.10, .020, .06, sx, 0.0), (HZ + 0.02, .022, .066, sx * 1.02, 0.005), (HZ - 0.06, .018, .05, sx, 0.015), (HZ - 0.085, .006, .02, sx * 0.98, 0.02)], "pelo", 12, sub=1))
t.append(blob("nuca", (0.185, 0.165, 0.13), (0, 0.02, HZ + 0.015), "pelo", 24))
hat = [(HZ + 0.10, .196, .180, 0, 0.004), (HZ + 0.14, .206, .192, 0, 0.004), (HZ + 0.20, .206, .194, 0, 0.004), (HZ + 0.25, .194, .184, 0, 0.004),
       (HZ + 0.285, .165, .160, 0, 0.004), (HZ + 0.305, .105, .103, 0, 0.004), (HZ + 0.312, .045, .045, 0, 0.004)]
t.append(loft("gorro", hat, "gorro", 40, sub=1))
band_r = [(HZ + 0.082, .205, .190, 0, 0.004), (HZ + 0.088, .215, .200, 0, 0.004), (HZ + 0.152, .216, .202, 0, 0.004), (HZ + 0.158, .208, .194, 0, 0.004)]
t.append(loft("banda", band_r, "banda", 48, sub=0, uv=True, ufront=-0.25))
t.append(loft("puno_g", [(HZ + 0.068, .198, .184, 0, 0.004), (HZ + 0.078, .208, .194, 0, 0.004), (HZ + 0.086, .206, .192, 0, 0.004)], "gorro", 40, sub=1))
xform(t[HEAD0:], 0.84, (0, 0, 1.07))
xform(t, 1.0, (0, 0, 0), 0.06)
join(t, "torso", (0, 0, HIP))

# ------------------------------------------------------------------ brazos (origen en el hombro)
SZ = 0.965
for side, sx in (("I", 0.215), ("D", -0.215)):
    sg = 1 if sx > 0 else -1
    sl = [(SZ + 0.045, .075, .080, sx - sg * 0.02, 0), (SZ, .100, .098, sx, 0), (0.90, .100, .098, sx + sg * 0.012, -0.004),
          (0.80, .092, .092, sx + sg * 0.026, -0.010), (0.71, .086, .086, sx + sg * 0.040, -0.016), (0.68, .082, .082, sx + sg * 0.044, -0.018)]
    AK = 0.78
    sl = [(t_, rx * AK, ry * AK, cx, cy) for (t_, rx, ry, cx, cy) in sl]
    parts = [loft("manga", folds(sl, 0.03, 36.0, 1.0 * sg), "sud", 30, sub=1)]
    parts.append(loft("puno", [(0.685, .070, .070, sx + sg * 0.045, -0.018), (0.665, .072, .072, sx + sg * 0.048, -0.019), (0.640, .067, .067, sx + sg * 0.05, -0.02)], "sud_osc", 30, sub=1))
    hx_, hy_ = sx + sg * 0.052, -0.022
    parts.append(blob("palma", (0.052, 0.034, 0.056), (hx_, hy_, 0.59), "piel", 18))
    for k, off in enumerate((-0.036, -0.012, 0.012, 0.036)):
        ln = (0.060, 0.072, 0.068, 0.054)[k]
        fx = hx_ + off * 0.9
        parts.append(loft("dedo", [(0.57, .0125, .017, fx, hy_ - 0.008), (0.57 - ln * 0.5, .0125, .016, fx, hy_ - 0.016), (0.57 - ln, .010, .013, fx, hy_ - 0.022), (0.57 - ln - 0.01, .006, .008, fx, hy_ - 0.024)], "piel", 10, sub=1))
    parts.append(loft("pulgar", [(0.60, .016, .018, hx_ - sg * 0.052, hy_ - 0.022), (0.565, .015, .017, hx_ - sg * 0.056, hy_ - 0.034), (0.535, .012, .014, hx_ - sg * 0.052, hy_ - 0.044)], "piel", 10, sub=1))
    xform(parts, 1.0, (0, 0, 0), 0.06)
    join(parts, f"brazo_{side}", (sx, 0, SZ + 0.06))

bpy.ops.object.select_all(action="SELECT")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
                          export_image_format="AUTO")
print("OK", OUT)
