"""Protagonista v2: recreación desde cero del personaje de las fotos 1 y 2 del usuario (gorro con placa y letras,
sudadera amarilla con capucha, placa de identificación, bolsillo canguro con placa, pantalón morado ancho con dobladillo,
zapatillas grises con tiras rojas, mochila negra), con proporciones medidas en la foto 2 (~2,4 cabezas, 1,45 m con gorro).

Medidas (foto 2, 612 px de alto = 1,45 m; 1 px = 2,37 mm):
  gorro 1,17-1,45 · cara 0,84-1,17 · hombros 0,86 · bajo de sudadera 0,50 · dobladillo 0,15-0,28 · suelo 0.

El aspecto "Time Stranger" (sombreado anime por bandas + contorno) se aplica en el render (tools de foto), no en el GLB.
Salida: GLB con piezas torso, brazo_I, brazo_D, pierna_I, pierna_D (origen en la articulación). Frente = -Y.
Uso: blender -b -P obj_protagonista_v2.py -- salida.glb
"""
import bpy, bmesh, sys, math
from mathutils import Vector, Matrix

OUT = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "/tmp/protagonista_v2.glb"
bpy.ops.wm.read_factory_settings(use_empty=True)

# ------------------------------------------------------------------ util color
def hx(h):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (1, 3, 5))

def lin(h):
    return tuple(((x + 0.055) / 1.055) ** 2.4 if x > 0.04045 else x / 12.92 for x in hx(h))

def mixc(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))

def ss(e0, e1, x):
    t = max(0.0, min(1.0, (x - e0) / (e1 - e0)))
    return t * t * (3 - 2 * t)

def mat(name, rgb, rough=0.8, metal=0.0, img=None):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*rgb, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    if img is not None:
        t = m.node_tree.nodes.new("ShaderNodeTexImage")
        t.image = img
        m.node_tree.links.new(t.outputs["Color"], b.inputs["Base Color"])
    return m

def paint(name, w, h, fn):
    im = bpy.data.images.new(name, w, h)
    px = []
    for y in range(h):
        for x in range(w):
            px += [*fn(x / w, y / h), 1.0]
    im.pixels = px
    im.pack()
    return im

# ------------------------------------------------------------------ cara (u izq->der, v abajo->arriba)
SKIN = hx("#f0c8a0")
def face(u, v):
    c = SKIN
    for sg, cx in ((-1, 0.335), (1, 0.665)):
        # mejillas: rubor suave + tres marcas (pecas) como en la foto 1
        d = math.hypot((u - (cx + sg * 0.06)) / 0.09, (v - 0.36) / 0.05)
        c = mixc(c, hx("#eea08e"), (1 - ss(0.2, 1.0, d)) * 0.45)
        for k in range(3):
            fx, fy = cx + sg * (0.035 + 0.025 * k), 0.385 - 0.012 * k
            c = mixc(c, hx("#b9805c"), 1 - ss(0.004, 0.008, math.hypot(u - fx, v - fy)))
        # ojo grande de anime
        px_, py_ = (u - cx) / 0.115, (v - 0.50) / 0.125
        yu = 0.95 - 0.10 * px_ * sg * -1 - 0.25 * px_ * px_
        yl = -0.85 + 0.35 * px_ * px_
        if abs(px_) < 1.0 and yl - 0.05 < py_ < yu + 0.16:
            if py_ > yu:                       # línea gruesa del párpado / pestañas
                c = hx("#2a1a12")
            elif py_ < yl:
                c = mixc(c, hx("#9a6a52"), 0.7)
            else:
                e = mixc(hx("#fbf6f0"), hx("#cfc3bb"), ss(0.3, 0.95, py_))
                di = math.hypot((px_ + 0.05 * sg) / 0.62, (py_ - 0.02) / 0.80)
                if di < 1.0:
                    iris = mixc(hx("#6b4423"), hx("#c7955c"), ss(-0.7, 0.5, -py_ + 0.0) * 0.0 + ss(-0.6, 0.7, -py_))
                    iris = mixc(iris, hx("#3a2414"), ss(0.78, 1.0, di))
                    iris = mixc(iris, hx("#1a0f08"), 1 - ss(0.32, 0.40, math.hypot((px_ + 0.05 * sg) / 0.62, (py_ - 0.06) / 0.80)))
                    e = mixc(e, iris, 1 - ss(0.95, 1.0, di))
                e = mixc(e, hx("#6a4a3a"), (1 - ss(0.0, 0.22, yu - py_)) * 0.55)
                for (bx, by, br) in ((-0.22, 0.38, 0.17), (0.20, -0.30, 0.08)):
                    e = mixc(e, (1, 1, 1), 1 - ss(br * 0.75, br, math.hypot(px_ - bx, (py_ - by) * 0.85)))
                c = e
        # cejas finas (asoman bajo el flequillo)
        bx_, by_ = (u - cx) / 0.10, (v - 0.70) / 0.02
        arc = by_ - (0.6 - 0.6 * bx_ * bx_) + sg * bx_ * 0.6
        c = mixc(c, hx("#3a2617"), (1 - ss(0.6, 1.1, abs(arc))) * (1 - ss(0.9, 1.0, abs(bx_))))
    # nariz: pequeña sombra
    c = mixc(c, hx("#d9a27f"), (1 - ss(0.0, 1.0, math.hypot((u - 0.505) / 0.018, (v - 0.385) / 0.012))) * 0.8)
    # boca: línea corta, gesto neutro con media sonrisa
    mx, my = (u - 0.50) / 0.055, (v - 0.27) / 0.01
    curve = my - (0.8 * mx * mx) + 0.4 * mx
    c = mixc(c, hx("#9c5a4a"), (1 - ss(0.5, 1.3, abs(curve))) * (1 - ss(0.85, 1.0, abs(mx))))
    return c

# chapa del pecho (roja/blanca con C)
def emblem(u, v):
    x, y = u - 0.5, v - 0.5
    d = math.hypot(x, y) * 2
    if d > 0.92:
        return hx("#b3262d")
    if d > 0.70:
        return hx("#f3efe6")
    a = math.atan2(y, x)
    if 0.30 < d < 0.55 and not (-0.6 < a < 0.6):
        return hx("#b3262d")
    return hx("#f3efe6")

# placa del gorro: marco y dibujo pixelado como en la foto 1
def hatplate(u, v):
    c = mixc(hx("#e3e5e8"), hx("#a9adb4"), v * 0.4 + 0.2)
    if 0.08 < u < 0.92 and 0.10 < v < 0.90 and not (0.14 < u < 0.86 and 0.16 < v < 0.84):
        c = hx("#5d6168")
    gx, gy = int((u - 0.18) / 0.064), int((v - 0.20) / 0.075)
    pat = ["1111111111", "1000110001", "1011111101", "1010000101", "1011111101", "1000110001", "1101111011", "1111111111"]
    if 0 <= gx < 10 and 0 <= gy < 8 and pat[7 - gy][gx] == "0":
        c = hx("#2f3238")
    return c

M = {
    "piel": mat("piel", lin("#f0c8a0"), 0.6),
    "cara": mat("cara", (1, 1, 1), 0.6, img=paint("cara", 256, 256, face)),
    "pelo": mat("pelo", lin("#3a2a1e"), 0.55),
    "gorro": mat("gorro", lin("#4b4b50"), 0.95),
    "banda": mat("banda", lin("#3b3b40"), 0.9),
    "placa": mat("placa", (1, 1, 1), 0.35, 0.6, img=paint("placa_gorro", 128, 96, hatplate)),
    "letra": mat("letra", lin("#b3262d"), 0.4),
    "sud": mat("sudadera", lin("#f2c419"), 0.9),
    "sud_o": mat("sudadera_sombra", lin("#c99a10"), 0.9),
    "sud_int": mat("capucha_int", lin("#2c3550"), 0.9),
    "metal": mat("metal", lin("#c8cad0"), 0.3, 0.9),
    "cord": mat("cordon", lin("#9a9ca3"), 0.7),
    "blanco": mat("blanco", lin("#eeeae2"), 0.7),
    "negro": mat("negro", lin("#222226"), 0.8),
    "emblema": mat("emblema", (1, 1, 1), 0.6, img=paint("emblema", 64, 64, emblem)),
    "pant": mat("pantalon", lin("#3b3454"), 0.95),
    "dobl": mat("dobladillo", lin("#b6b2c6"), 0.95),
    "zapa": mat("zapatilla", lin("#dcdad5"), 0.6),
    "suela": mat("suela", lin("#c9c3b4"), 0.8),
    "rojo": mat("rojo", lin("#b3262d"), 0.5),
    "mochila": mat("mochila", lin("#222226"), 0.8),
    "mochila_r": mat("mochila_r", lin("#6e1d22"), 0.8),
}

# ------------------------------------------------------------------ util modelado
def smooth(o):
    for p in o.data.polygons:
        p.use_smooth = True

def subsurf(o, lv=1):
    md = o.modifiers.new("ss", "SUBSURF")
    md.levels = md.render_levels = lv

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

def new_obj(name, bm, m, sub):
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

def loft(name, rings, m, segs=32, axis="z", sub=1, caps=(True, True), disp=None, n=0):
    """rings: (t, rx, ry, cx, cy); axis z: sección XY a lo largo de Z; axis y: sección XZ a lo largo de Y"""
    if n:
        pts = catmull([Vector(r) for r in rings], n)
        rings = [tuple(p) for p in pts]
    bm = bmesh.new()
    grid = []
    for (t, rx, ry, cx, cy) in rings:
        row = []
        for j in range(segs):
            a = 2 * math.pi * j / segs
            k = disp(a, t) if disp else 1.0
            px, py = cx + rx * k * math.cos(a), cy + ry * k * math.sin(a)
            row.append(bm.verts.new((px, py, t) if axis == "z" else (px, t, py)))
        grid.append(row)
    for i in range(len(grid) - 1):
        for j in range(segs):
            bm.faces.new((grid[i][j], grid[i][(j + 1) % segs], grid[i + 1][(j + 1) % segs], grid[i + 1][j]))
    if caps[0]:
        bm.faces.new(grid[0][::-1])
    if caps[1]:
        bm.faces.new(grid[-1])
    return new_obj(name, bm, m, sub)

def tube(name, pts, rad, m, segs=16, n=20, disp=None, sub=1, caps=(True, True)):
    """tubo por una trayectoria libre; rad: [(t, rx, ry)] con t de 0 a 1"""
    path = catmull([Vector(p) for p in pts], n)
    def rr(t):
        for (t0, a0, b0), (t1, a1, b1) in zip(rad, rad[1:]):
            if t0 <= t <= t1:
                k = ss(0, 1, (t - t0) / max(t1 - t0, 1e-6))
                return a0 + (a1 - a0) * k, b0 + (b1 - b0) * k
        return rad[-1][1], rad[-1][2]
    bm = bmesh.new()
    grid, nv = [], None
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
            k = disp(a, t) if disp else 1.0
            row.append(bm.verts.new(c + nv * (rx * k * math.cos(a)) + bv * (ry * k * math.sin(a))))
        grid.append(row)
    for i in range(n - 1):
        for j in range(segs):
            bm.faces.new((grid[i][j], grid[i][(j + 1) % segs], grid[i + 1][(j + 1) % segs], grid[i + 1][j]))
    if caps[0]:
        bm.faces.new(grid[0][::-1])
    if caps[1]:
        bm.faces.new(grid[-1])
    return new_obj(name, bm, m, sub)

def blob(name, size, loc, m, seg=24, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=seg // 2, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(location=True, scale=True, rotation=True)
    o.data.materials.append(M[m])
    smooth(o)
    return o

def rbox(name, size, loc, m, r=0.01, rot=(0, 0, 0), sub=0, flat=False):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(location=True, scale=True, rotation=True)
    o.data.materials.append(M[m])
    bv = o.modifiers.new("bev", "BEVEL")
    bv.width, bv.segments, bv.limit_method = r, 3, "NONE"
    if sub:
        subsurf(o, sub)
    if not flat:
        smooth(o)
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

def rot_objs(objs, mtx, pivot):
    pv = Vector(pivot)
    T = Matrix.Translation(pv) @ mtx.to_4x4() @ Matrix.Translation(-pv)
    for o in objs:
        o.data.transform(T)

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

def clamp01(x):
    return max(0.0, min(1.0, x))

# ================================================================== piernas (cadera 0,52)
HIP = 0.52
SH = [(0.095, .062, .052, 0.0, 0.075), (0.05, .082, .066, 0.0, 0.088), (-0.03, .092, .072, 0.0, 0.082), (-0.12, .094, .062, 0.0, 0.066),
      (-0.19, .082, .048, 0.0, 0.052), (-0.235, .052, .032, 0.0, 0.042)]
def shoe_at(yy):
    for r0, r1 in zip(SH, SH[1:]):
        if r1[0] <= yy <= r0[0]:
            k = (yy - r0[0]) / (r1[0] - r0[0])
            return [r0[i] + (r1[i] - r0[i]) * k for i in (1, 2, 4)]
    return [SH[-1][1], SH[-1][2], SH[-1][4]]

for side, sx in (("I", 0.098), ("D", -0.098)):
    sg = 1 if sx > 0 else -1
    def pdisp(a, t, sg=sg):
        knee = 0.04 * math.sin(t * 60.0 + a * 2) * clamp01(1 - abs(t - 0.36) / 0.10)
        fold = 0.03 * math.sin(a * 3 + sg + t * 12) * clamp01((t - 0.28) / 0.2)
        return 1 + knee + fold
    parts = [loft("pierna", [(HIP + 0.02, .112, .110, sx * 0.9, 0), (0.45, .112, .106, sx, 0), (0.36, .116, .110, sx, -0.004), (0.29, .122, .115, sx, -0.006)],
                  "pant", 36, disp=pdisp, n=16)]
    parts.append(loft("dobl", [(0.295, .126, .120, sx, -0.006), (0.275, .140, .133, sx, -0.006), (0.215, .142, .135, sx, -0.006), (0.160, .138, .131, sx, -0.006), (0.148, .128, .121, sx, -0.006)],
                      "dobl", 36, disp=lambda a, t: 1 + 0.03 * math.sin(a * 5) * clamp01((t - 0.24) / 0.04), n=10))
    sh = [(y, rx, ry, sx, cz) for (y, rx, ry, _x, cz) in SH]
    parts.append(loft("zapa", sh, "zapa", 32, axis="y", n=14))
    parts.append(loft("suela", [(0.100, .066, .020, sx, 0.020), (0.0, .098, .024, sx, 0.022), (-0.13, .100, .023, sx, 0.022), (-0.22, .066, .018, sx, 0.019), (-0.247, .040, .014, sx, 0.016)],
                      "suela", 32, axis="y", n=10))
    # tiras rojas cruzadas sobre el empeine y talón rojo
    for y0 in (-0.02, -0.075, -0.13):
        for dirn in (1, -1):
            pts = []
            for i_ in range(7):
                f_ = i_ / 6.0
                dx_ = (f_ * 2 - 1) * 0.080
                yy = y0 + dirn * (f_ - 0.5) * 0.050
                rx_, ry_, cz_ = shoe_at(yy)
                pts.append((sx + dx_, yy, cz_ + ry_ * math.sqrt(max(0.03, 1 - (dx_ / rx_) ** 2)) + 0.008))
            parts.append(tube("tira", pts, [(0, .016, .006), (1, .016, .006)], "rojo", segs=8, n=14, sub=0))
    parts.append(blob("talon", (0.050, 0.020, 0.040), (sx, 0.095, 0.090), "rojo", 16))
    shoe_parts = parts[2:]
    rot_objs(shoe_parts, Matrix.Rotation(math.radians(10 * sg), 3, "Z"), (sx, 0.0, 0.0))
    join(parts, f"pierna_{side}", (sx, 0, HIP))

# ================================================================== torso (sudadera, capucha, bolsillo, chapas, mochila)
t = []
def hwr(a, tt):
    return 1 + 0.035 * math.sin(a * 4 + tt * 30.0) * clamp01((0.80 - tt) / 0.2) + 0.025 * math.sin(tt * 70.0 + a) * clamp01((0.62 - tt) / 0.1)
t.append(loft("cuerpo", [(0.50, .185, .150, 0, 0), (0.54, .205, .162, 0, 0), (0.62, .202, .158, 0, 0), (0.72, .196, .150, 0, 0.005),
                          (0.80, .192, .142, 0, 0.008), (0.85, .165, .126, 0, 0.010), (0.875, .100, .090, 0, 0.010)], "sud", 44, disp=hwr, n=20))
t.append(loft("bajo", [(0.475, .175, .142, 0, 0), (0.49, .200, .160, 0, 0), (0.535, .206, .165, 0, 0), (0.55, .196, .156, 0, 0)], "sud_o", 44,
              disp=lambda a, tt: 1 + 0.015 * math.sin(a * 22), n=8))
# capucha: rollo grueso alrededor del cuello que sube por detrás
hood = loft("capucha", [(0.80, .135, .122, 0, 0.0), (0.835, .172, .152, 0, 0.0), (0.875, .168, .148, 0, 0.004), (0.905, .128, .114, 0, 0.006), (0.895, .098, .088, 0, 0.006)],
            "sud", 40, caps=(True, False), disp=lambda a, tt: 1 + 0.05 * math.sin(a * 5 + 1.2), n=12)
hood_in = loft("capucha_int", [(0.84, .098, .086, 0, 0.006), (0.905, .100, .088, 0, 0.006)], "sud_int", 28, sub=0)
hood_b = blob("capucha_atras", (0.150, 0.070, 0.115), (0, 0.140, 0.915), "sud", 24)
rot_objs([hood, hood_in, hood_b], Matrix.Rotation(math.radians(-14), 3, "X"), (0, 0, 0.83))
t += [hood, hood_in, hood_b]
# bolsillo canguro: parche con borde oscuro y placa blanca con dos botones
t.append(blob("bolsillo_b", (0.145, 0.030, 0.078), (0, -0.140, 0.615), "sud_o", 28))
t.append(blob("bolsillo", (0.136, 0.026, 0.069), (0, -0.147, 0.618), "sud", 28))
t.append(rbox("placa_bolsillo", (0.090, 0.012, 0.034), (0, -0.172, 0.650), "blanco", 0.005))
for sx_ in (-0.026, 0.026):
    t.append(rbox("boton", (0.014, 0.008, 0.014), (sx_, -0.178, 0.650), "negro", 0.002))
# placa de identificación con cadena y cordones grises
t.append(rbox("chapa_id", (0.048, 0.010, 0.060), (0.0, -0.158, 0.745), "metal", 0.008, flat=True))
for sx_ in (0.055, -0.055):
    t.append(tube("cadena", [(sx_, -0.105, 0.86), (sx_ * 0.8, -0.140, 0.81), (sx_ * 0.3, -0.156, 0.775)], [(0, .004, .004), (1, .004, .004)], "metal", segs=6, n=10, sub=0))
for sx_ in (0.040, -0.040):
    t.append(tube("cordon", [(sx_, -0.135, 0.85), (sx_ * 1.15, -0.155, 0.80), (sx_ * 1.3, -0.160, 0.75)], [(0, .006, .006), (1, .006, .006)], "cord", segs=8, n=10, sub=0))
    t.append(blob("puntera", (0.008, 0.008, 0.016), (sx_ * 1.3, -0.161, 0.738), "metal", 10))
# chapa roja/blanca en el pecho (lado derecho del chico = izquierda de la imagen)
em = loft("emblema", [(-0.130, .048, .048, -0.110, 0.775), (-0.148, .050, .050, -0.110, 0.775), (-0.153, .044, .044, -0.110, 0.775)], "emblema", 36, axis="y", sub=0, caps=(False, True))
planar_uv(em, lambda c: ((c.x + 0.110) / 0.10 + 0.5, (c.z - 0.775) / 0.10 + 0.5))
t.append(em)
# mochila negra con lateral granate y tirantes
t.append(rbox("mochila", (0.30, 0.15, 0.36), (0.02, 0.235, 0.67), "mochila", 0.05, sub=1))
t.append(rbox("mochila_lat", (0.31, 0.10, 0.12), (0.02, 0.245, 0.58), "mochila_r", 0.03, sub=1))
for sx_ in (0.105, -0.105):
    t.append(tube("tirante", [(sx_, 0.14, 0.84), (sx_ * 1.05, 0.02, 0.89), (sx_ * 1.10, -0.120, 0.83), (sx_ * 1.16, -0.150, 0.72), (sx_ * 1.22, -0.120, 0.60)],
                  [(0, .028, .010), (1, .026, .010)], "negro", segs=10, n=18))

# ---- cabeza (centro 1,00; barbilla 0,84; frente bajo la banda del gorro 1,17)
HZ = 1.00
RX, RY, RZ = 0.165, 0.150, 0.170
bpy.ops.mesh.primitive_uv_sphere_add(segments=64, ring_count=48, location=(0, 0, 0))
head = bpy.context.object
head.name = "cabeza"
head.data.materials.append(M["cara"])
bm = bmesh.new()
bm.from_mesh(head.data)
uvl = bm.loops.layers.uv.get("UVMap") or bm.loops.layers.uv.new("UVMap")
for v in bm.verts:
    x, y, z = v.co.x, v.co.y, v.co.z
    X, Y, Z = x * RX, y * RY, z * RZ
    if z < 0:                       # mandíbula redondeada y algo estrecha
        f = 1 - 0.28 * (-z) ** 1.6
        X *= f
        Y = Y * (1 - 0.10 * (-z))
    if y < 0:                       # mofletes
        Y *= 1 + 0.05 * math.exp(-((z + 0.30) / 0.30) ** 2) * (1 - abs(x))
    v.co = Vector((X, Y, Z + HZ))
for f in bm.faces:
    for l in f.loops:
        c = l.vert.co
        front = c.y < -0.02
        u = c.x / 0.30 + 0.5 if front else 0.02
        vv = (c.z - HZ) / 0.30 + 0.5 if front else 0.02
        l[uvl].uv = (min(max(u, 0.01), 0.99), min(max(vv, 0.01), 0.99))
bm.to_mesh(head.data)
bm.free()
smooth(head)
t.append(head)
for sx_ in (0.160, -0.160):
    t.append(blob("oreja", (0.020, 0.032, 0.042), (sx_, 0.010, HZ - 0.005), "piel", 16))
t.append(blob("nariz", (0.013, 0.014, 0.016), (0, -RY * 0.98, HZ - 0.035), "piel", 14))
t.append(loft("cuello", [(0.80, .060, .056, 0, 0.01), (0.89, .058, .054, 0, 0.01)], "piel", 20, sub=0))

# pelo: flequillo en mechones puntiagudos que caen hasta las cejas, laterales que tapan las orejas, nuca
def hsurf(x, zr):
    k = 1 - (x / RX) ** 2 - (zr / RZ) ** 2
    return -RY * math.sqrt(max(k, 0.02)) * 1.03
def spike(base, tip, w, d=0.45):
    (bx, by, bz), (tx, ty, tz) = base, tip
    rings = []
    for f_, k in ((0.0, 1.0), (0.4, 0.92), (0.75, 0.58), (1.0, 0.08)):
        rings.append((bz + (tz - bz) * f_, w * k, w * d * k, bx + (tx - bx) * f_, by + (ty - by) * f_))
    return loft("mechon", rings, "pelo", 10)
for i, fx in enumerate((-0.135, -0.105, -0.075, -0.045, -0.015, 0.015, 0.045, 0.075, 0.105, 0.135)):
    zb = 0.175
    zt = 0.085 - 0.014 * ((i * 7) % 3) + 0.03 * (abs(fx) / 0.135) ** 2
    xt = fx * 1.04 + (0.012 if i % 2 else -0.012)
    t.append(spike((fx, hsurf(fx, 0.12) - 0.01, HZ + zb), (xt, hsurf(xt, zt) - 0.008, HZ + zt), 0.040))
for sx_ in (0.150, -0.150):
    for k, (zb, zt, dx) in enumerate(((0.16, -0.050, 0.0), (0.15, -0.075, 0.02), (0.14, -0.040, 0.04))):
        bxx = sx_ * (1 - 0.05 * k)
        t.append(spike((bxx, hsurf(bxx * 0.9, 0.05) * 0.4 + dx, HZ + zb), (sx_ * 1.06, hsurf(sx_ * 0.9, zt) * 0.35 + dx + 0.01, HZ + zt), 0.042, 0.55))
t.append(blob("nuca", (0.172, 0.150, 0.150), (0, 0.020, HZ + 0.040), "pelo", 28))

# gorro: cúpula de huevo con costillas + banda gruesa acolchada + placa + letras
HB = 1.165
hat = [(HB, .182, .170), (HB + 0.05, .188, .176), (HB + 0.11, .186, .175), (HB + 0.17, .172, .163), (HB + 0.22, .142, .136), (HB + 0.26, .098, .094), (HB + 0.282, .050, .048), (HB + 0.29, .012, .012)]
t.append(loft("gorro", [(a_, b_, c_, 0, 0.012 * (a_ - HB) / 0.29) for (a_, b_, c_) in hat], "gorro", 96,
              disp=lambda a, tt: 1 + 0.025 * math.sin(a * 28) * clamp01((HB + 0.29 - tt) / 0.06) + 0.006 * math.sin(a * 112 + tt * 300), n=26))
t.append(loft("banda", [(HB - 0.012, .184, .174, 0, 0.002), (HB - 0.004, .198, .188, 0, 0.002), (HB + 0.120, .201, .191, 0, 0.002), (HB + 0.130, .190, .180, 0, 0.002)],
              "banda", 112, disp=lambda a, tt: 1 + 0.025 * math.sin(a * 26) + 0.010 * math.sin(tt * 200), n=10))
pl = rbox("placa_gorro", (0.118, 0.014, 0.090), (0, -0.196, HB + 0.058), "placa", 0.004, flat=True)
planar_uv(pl, lambda c: (c.x / 0.118 + 0.5, (c.z - HB - 0.058) / 0.090 + 0.5))
t.append(pl)
for rx_, rz_ in ((-0.05, -0.036), (0.05, -0.036), (-0.05, 0.036), (0.05, 0.036)):
    t.append(blob("remache", (0.006, 0.004, 0.006), (rx_, -0.205, HB + 0.058 + rz_), "metal", 8))
def letter3d(ch, deg, z, r=0.200, h=0.085):
    cu = bpy.data.curves.new("l" + ch, "FONT")
    cu.body = ch
    cu.size = h
    cu.extrude = 0.006
    cu.bevel_depth = 0.004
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
    a_ = math.radians(deg)
    o.data.transform(Matrix.Rotation(math.radians(90), 4, "X"))
    o.data.transform(Matrix.Rotation(a_, 4, "Z"))
    o.data.transform(Matrix.Translation((r * math.sin(a_), -r * math.cos(a_), z)))
    o.data.materials.append(M["letra"])
    smooth(o)
    return o
for ch, dg in (("E", -42), ("R", -28), ("D", 28), ("I", 40), ("G", 51), ("I", 63), ("T", 74), ("A", 87), ("L", 100)):
    t.append(letter3d(ch, dg, HB + 0.058))
join(t, "torso", (0, 0, 0.60))

# ================================================================== brazos (hombro 0,83): mangas abultadas, puño ancho, manos grandes
SZ = 0.83
def hand(wrist, d, side, curl=0.95, tsg=1, k=1.35):
    wrist, d = Vector(wrist), Vector(d).normalized()
    side = (Vector(side) - d * Vector(side).dot(d)).normalized()
    nrm = d.cross(side)
    out = []
    pm = blob("palma", (1, 1, 1), (0, 0, 0), "piel", 18)
    pm.data.transform(Matrix.Diagonal((0.042 * k, 0.024 * k, 0.046 * k, 1)))
    B = Matrix((side, nrm, d)).transposed().to_4x4()
    pm.data.transform(Matrix.Translation(wrist + d * 0.040 * k) @ B)
    out.append(pm)
    for i_, off in enumerate((-0.027, -0.009, 0.009, 0.027)):
        ln = (0.048, 0.060, 0.057, 0.044)[i_] * k
        st = wrist + d * 0.078 * k + side * off * k
        pts = [st, st + d * ln * 0.45 + nrm * ln * curl * 0.20, st + d * ln * 0.70 + nrm * ln * curl * 0.62, st + d * ln * 0.62 + nrm * ln * curl * 1.0]
        out.append(tube("dedo", pts, [(0, .0105 * k, .0115 * k), (1, .0085 * k, .0090 * k)], "piel", segs=10, n=10))
    tb = wrist + d * 0.030 * k + side * 0.034 * k * tsg
    out.append(tube("pulgar", [tb, tb + d * 0.030 * k + side * 0.010 * k * tsg + nrm * 0.010 * k, tb + d * 0.050 * k + nrm * 0.030 * k],
                    [(0, .013 * k, .014 * k), (1, .009 * k, .010 * k)], "piel", segs=10, n=8))
    return out
for side, sx in (("I", 0.190), ("D", -0.190)):
    sg = 1 if sx > 0 else -1
    pts = [(sx * 0.80, 0.0, SZ + 0.030), (sx * 1.05, 0.0, SZ - 0.020), (sx * 1.32, 0.000, 0.74), (sx * 1.40, -0.030, 0.68), (sx * 1.38, -0.060, 0.635)]
    def sdisp(a, tt, sg=sg):
        return 1 + 0.05 * math.sin(a * 3 + tt * 14 + sg) + 0.06 * math.sin(tt * 40.0) * clamp01((tt - 0.4) / 0.4)
    parts = [tube("manga", pts, [(0, .075, .078), (0.2, .090, .092), (0.6, .088, .090), (1.0, .086, .088)], "sud", segs=28, n=30, disp=sdisp)]
    wr = Vector((sx * 1.38, -0.060, 0.635))
    dr = Vector((-0.10 * sg, -0.25, -0.96))
    dn = dr.normalized()
    parts.append(tube("puno", [wr - dn * 0.030, wr, wr + dn * 0.022], [(0, .084, .086), (0.5, .088, .090), (1, .070, .072)], "sud_o", segs=28, n=8,
                      disp=lambda a, tt: 1 + 0.03 * math.sin(a * 16)))
    parts += hand(wr + dn * 0.010, dr, Vector((sg * 1.0, -0.3, 0.0)), curl=0.95, tsg=-sg)
    join(parts, f"brazo_{side}", (sx, 0, SZ))

bpy.ops.object.select_all(action="SELECT")
bpy.ops.export_scene.gltf(filepath=OUT, export_format="GLB", use_selection=True, export_apply=True, export_yup=True, export_image_format="AUTO")
print("OK", OUT)
