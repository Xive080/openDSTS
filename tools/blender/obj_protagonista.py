"""Protagonista (chico con gorro gris, sudadera amarilla, pantalón morado, mochila negra) para el motor.

Réplica de las dos referencias del usuario (render 3D y primer plano): cabeza grande tipo chibi, gorro gris oscuro con
banda de cuadros rojo/blanco, flequillo castaño, sudadera amarilla con bolsillo canguro, emblema rojo, colgante gris,
pantalón morado de campana con dobladillo claro, zapatillas blancas con rojo, manos grandes.

Salida: un GLB con 6 piezas articulables (origen en la articulación): torso, brazo_I, brazo_D, pierna_I, pierna_D
(la cabeza va dentro de torso). El motor las anima por nombre. Frente = -Y de Blender (= +Z glTF), pies en z=0.
Uso: blender -b -P obj_protagonista.py -- salida.glb
"""
import bpy, bmesh, sys, math
from mathutils import Vector

OUT = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "/tmp/protagonista.glb"
bpy.ops.wm.read_factory_settings(use_empty=True)

# ------------------------------------------------------------------ materiales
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
        t.interpolation = "Closest"
        m.node_tree.links.new(t.outputs["Color"], b.inputs["Base Color"])
    return m

def lin(h):  # sRGB hex -> lineal
    c = [int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(((x + 0.055) / 1.055) ** 2.4 if x > 0.04045 else x / 12.92 for x in c)

def paint(name, w, h, fn):
    im = bpy.data.images.new(name, w, h)
    px = []
    for y in range(h):
        for x in range(w):
            c = fn(x, h - 1 - y)
            px += [*lin(c), 1.0]
    im.pixels = px
    im.pack()
    return im

# cara 48x40 (pixel art suave como el original): fondo piel, ojos marrones grandes con brillo, cejas, pecas, boca
def face(x, y):
    skin = "#f0cfa6"
    for cx in (14, 33):
        # ojo: elipse oscura con iris marrón y brillo
        dx, dy = (x - cx) / 6.0, (y - 21) / 7.2
        d = dx * dx + dy * dy
        if d < 1.0:
            if (x - cx + 2) ** 2 + (y - 24) ** 2 < 3:
                return "#ffffff"
            if d < 0.45:
                return "#8a5c3a" if y < 21 else "#a8764c"
            return "#3a2418"
        if 0.9 < d < 1.35 and y > 20:
            return "#3a2418"  # párpado
    for cx in (14, 33):
        if abs(x - cx) < 6 and 31 <= y <= 32:
            return "#5b3b25"  # ceja
    for (px_, py_) in ((6, 15), (9, 13), (38, 15), (41, 13), (7, 12), (40, 12)):
        if (x - px_) ** 2 + (y - py_) ** 2 < 1.6:
            return "#c9946a"  # pecas
    if 22 <= x <= 25 and y == 10:
        return "#b0785a"  # boca
    return skin

# banda del gorro 64x12: pantallas rojo/blanco/negro con "píxeles"
def band(x, y):
    cell = x // 8
    base = ["#2a2a2e", "#b3262b", "#b3262b", "#e9e6dc", "#e9e6dc", "#b3262b", "#b3262b", "#2a2a2e"][cell % 8]
    if base == "#e9e6dc":
        if 27 <= x <= 36 and 2 <= y <= 9 and (x + y) % 3 != 0:
            return "#3a3a40"  # pictograma de pantalla
    if base == "#b3262b":
        if (x + y) % 5 == 0:
            return "#8c1c20"
    return base

M = {
    "piel": mat("piel", lin("#f0cfa6"), 0.75),
    "pelo": mat("pelo", lin("#4a2f1e"), 0.8),
    "gorro": mat("gorro", lin("#3c3c42"), 0.95),
    "banda": mat("banda", (1, 1, 1), 0.7, img=paint("banda", 64, 12, band)),
    "cara": mat("cara", (1, 1, 1), 0.75, img=paint("cara", 48, 40, face)),
    "sud": mat("sudadera", lin("#ffca00"), 0.92),
    "sud_osc": mat("sudadera_sombra", lin("#d9a200"), 0.92),
    "cuerda": mat("cuerda", lin("#8d8f96"), 0.6, 0.3),
    "colg": mat("colgante", lin("#b9bcc4"), 0.35, 0.8),
    "rojo": mat("rojo", lin("#c0262c"), 0.7),
    "blanco": mat("blanco", lin("#ece9e0"), 0.8),
    "pant": mat("pantalon", lin("#4b4672"), 0.95),
    "dobl": mat("dobladillo", lin("#a9a6c4"), 0.95),
    "mochila": mat("mochila", lin("#1d1d22"), 0.85),
    "suela": mat("suela", lin("#cfcac0"), 0.9),
    "gris": mat("zapa_gris", lin("#aeb0b8"), 0.85),
}

# ------------------------------------------------------------------ utilidades
def finish(o, m, bevel=0.012, smooth=True):
    o.data.materials.append(M[m] if isinstance(m, str) else m)
    if smooth:
        for p in o.data.polygons:
            p.use_smooth = True
    if bevel:
        bm = o.modifiers.new("bev", "BEVEL")
        bm.width, bm.segments, bm.limit_method = bevel, 2, "ANGLE"
    return o

def box(name, size, loc, m, bevel=0.015, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    return finish(o, m, bevel)

def ball(name, size, loc, m, seg=24):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=seg // 2, location=loc)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    return finish(o, m, 0)

def cyl(name, r1, r2, h, loc, m, seg=20, rot=(0, 0, 0), bevel=0.01):
    bpy.ops.mesh.primitive_cone_add(vertices=seg, radius1=r1, radius2=r2, depth=h, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    return finish(o, m, bevel)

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

# ------------------------------------------------------------------ piernas (origen en la cadera)
HIP = 0.60
legs = {}
for side, sx in (("I", 0.105), ("D", -0.105)):
    p = [
        cyl("pierna", 0.095, 0.125, 0.44, (sx, 0, HIP - 0.22), "pant", rot=(0, 0, 0)),
        cyl("dobl", 0.130, 0.140, 0.09, (sx, 0, 0.115), "dobl"),
        box("zapa", (0.17, 0.33, 0.085), (sx, -0.055, 0.052), "blanco", 0.03),
        box("suela", (0.175, 0.34, 0.03), (sx, -0.055, 0.016), "suela", 0.01),
        box("punta", (0.175, 0.10, 0.07), (sx, -0.175, 0.045), "blanco", 0.03),
        box("lazo", (0.10, 0.07, 0.02), (sx, -0.02, 0.1), "rojo", 0.008),
        box("franja", (0.178, 0.04, 0.045), (sx, 0.065, 0.05), "rojo", 0.008),
    ]
    legs[side] = join(p, f"pierna_{side}", (sx, 0, HIP))

# ------------------------------------------------------------------ torso + cabeza + mochila (origen en la cintura)
SH = 1.0
t = []
t.append(box("cuerpo", (0.40, 0.27, 0.42), (0, 0, 0.805), "sud", 0.07))
t.append(box("bajo", (0.415, 0.285, 0.05), (0, 0, 0.615), "sud_osc", 0.02))
t.append(cyl("capucha", 0.185, 0.17, 0.07, (0, 0.015, 1.02), "sud_osc", 24, bevel=0.02))
t.append(box("bolsillo", (0.25, 0.04, 0.12), (0, -0.138, 0.71), "sud_osc", 0.02))
t.append(box("bolsillo_b", (0.235, 0.012, 0.105), (0, -0.157, 0.708), "sud", 0.01))
for sx in (0.055, -0.055):
    t.append(box("boton", (0.035, 0.012, 0.035), (sx, -0.164, 0.722), "blanco", 0.005))
t.append(box("colgante", (0.075, 0.018, 0.085), (0, -0.152, 0.86), "colg", 0.01))
for sx in (0.045, -0.045):
    t.append(box("cuerda", (0.012, 0.012, 0.15), (sx, -0.146, 0.95), "cuerda", 0.004, rot=(0, math.radians(-14 if sx > 0 else 14), 0)))
for sx in (0.062, -0.062):
    t.append(box("cord2", (0.012, 0.012, 0.11), (sx, -0.141, 0.95), "cuerda", 0.004))
t.append(cyl("emblema", 0.055, 0.055, 0.014, (0.115, -0.138, 0.9), "rojo", 24, rot=(math.radians(90), 0, 0), bevel=0))
t.append(cyl("emb_b", 0.036, 0.036, 0.016, (0.115, -0.139, 0.9), "blanco", 24, rot=(math.radians(90), 0, 0), bevel=0))
t.append(cyl("emb_c", 0.020, 0.020, 0.018, (0.115, -0.140, 0.9), "rojo", 24, rot=(math.radians(90), 0, 0), bevel=0))
# mochila negra (se ve por los lados y detrás)
t.append(box("mochila", (0.34, 0.14, 0.40), (0, 0.205, 0.82), "mochila", 0.04))
for sx in (0.13, -0.13):
    t.append(box("tirante", (0.035, 0.03, 0.40), (sx * 1.12, -0.138, 0.84), "mochila", 0.01))
t.append(box("mochila_r", (0.34, 0.02, 0.06), (0, 0.28, 0.9), "rojo", 0.01))
# cabeza (esfera con la cara proyectada de frente; fuera de la cara el UV cae en píxeles de piel)
HZ = 1.20
RX, RY, RZ = 0.190, 0.172, 0.170
head = ball("cabeza", (RX, RY, RZ), (0, 0, HZ), "cara", 40)
bm = bmesh.new()
bm.from_mesh(head.data)
uvl = bm.loops.layers.uv.verify()
W, H = 0.27, 0.235
for f in bm.faces:
    for l in f.loops:
        c = l.vert.co
        front = c.y < -0.02
        u = (c.x / W + 0.5) if front else 0.0
        v = ((c.z - HZ + 0.005) / H + 0.5) if front else 0.0
        l[uvl].uv = (min(max(u, 0.02), 0.98), min(max(v, 0.02), 0.98))
bm.to_mesh(head.data)
bm.free()
t.append(head)
# flequillo bajo el gorro y patillas
for i, sx in enumerate((-0.13, -0.065, 0.0, 0.065, 0.13)):
    t.append(box("mecha", (0.075, 0.03, 0.06 + 0.012 * (i % 2)), (sx, -0.158 + 0.018 * abs(sx) * 6, HZ + 0.065), "pelo", 0.012, rot=(math.radians(-6), 0, math.radians(sx * -170))))
for sx in (0.178, -0.178):
    t.append(box("patilla", (0.035, 0.07, 0.15), (sx, -0.02, HZ + 0.0), "pelo", 0.014))
t.append(box("nuca", (0.30, 0.05, 0.14), (0, 0.15, HZ + 0.05), "pelo", 0.02))
# gorro gris con banda de cuadros rojo/blanco al frente
t.append(cyl("gorro", 0.205, 0.195, 0.20, (0, 0.004, HZ + 0.17), "gorro", 40, bevel=0.03))
top = ball("gorro_top", (0.195, 0.19, 0.06), (0, 0.004, HZ + 0.265), "gorro", 24)
t.append(top)
bpy.ops.mesh.primitive_cylinder_add(vertices=48, radius=0.2085, depth=0.075, location=(0, 0.004, HZ + 0.1))
bd = bpy.context.object
bd.name = "banda"
for p in bd.data.polygons:
    p.use_smooth = True
bm = bmesh.new()
bm.from_mesh(bd.data)
uvl = bm.loops.layers.uv.verify()
for f in bm.faces:
    for l in f.loops:
        a = math.atan2(l.vert.co.y, l.vert.co.x)  # frente = -Y -> a = -90º
        l[uvl].uv = (((a + math.pi / 2) / math.pi) * 0.5 + 0.5, 0.5 if abs(f.normal.z) > 0.5 else (l.vert.co.z / 0.075 + 0.5))
bm.to_mesh(bd.data)
bm.free()
bd.data.materials.append(M["banda"])
t.append(bd)
torso = join(t, "torso", (0, 0, 0.60))

# ------------------------------------------------------------------ brazos (origen en el hombro)
arms = {}
for side, sx in (("I", 0.255), ("D", -0.255)):
    sg = 1 if sx > 0 else -1
    p = [
        ball("hombro", (0.105, 0.10, 0.10), (sx, 0, 0.965), "sud", 20),
        cyl("manga", 0.095, 0.085, 0.27, (sx + sg * 0.03, -0.01, 0.82), "sud", rot=(0, math.radians(-10 * sg), 0), bevel=0.02),
        cyl("puno", 0.088, 0.088, 0.045, (sx + sg * 0.06, -0.02, 0.675), "sud_osc", rot=(0, math.radians(-10 * sg), 0), bevel=0.01),
        box("mano", (0.115, 0.095, 0.14), (sx + sg * 0.075, -0.04, 0.585), "piel", 0.03, rot=(0, math.radians(-10 * sg), 0)),
        box("pulgar", (0.045, 0.05, 0.085), (sx + sg * 0.035, -0.095, 0.61), "piel", 0.015),
    ]
    arms[side] = join(p, f"brazo_{side}", (sx, 0, 0.965))

# ------------------------------------------------------------------ exportar
bpy.ops.object.select_all(action="SELECT")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
                          export_image_format="AUTO")
print("OK", OUT)
