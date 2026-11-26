#!/usr/bin/env python3
"""Genera glTF de prueba (python3 puro): cube.glb, plane.gltf(+bin), hier.glb, map.glb, lampara.glb."""
import json, struct, zlib, sys, os

out = sys.argv[1]
os.makedirs(out, exist_ok=True)

def png(w, h, px):
    raw = b"".join(b"\x00" + bytes(sum((list(px[y*w+x]) for x in range(w)), [])) for y in range(h))
    def ch(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")

def pad(b, p=b"\0"):
    return b + p * (-len(b) % 4)

def glb(j, binb):
    js = pad(json.dumps(j).encode(), b" ")
    bn = pad(binb)
    body = struct.pack("<II", len(js), 0x4E4F534A) + js + struct.pack("<II", len(bn), 0x004E4942) + bn
    return struct.pack("<III", 0x46546C67, 2, 12 + len(body)) + body

class B:
    def __init__(s): s.data = b""; s.views = []; s.acc = []
    def add(s, raw, ctype, count, typ, target=None, mm=False):
        off = len(s.data); s.data += pad(raw)
        s.views.append({"buffer": 0, "byteOffset": off, "byteLength": len(raw), **({"target": target} if target else {})})
        a = {"bufferView": len(s.views)-1, "componentType": ctype, "count": count, "type": typ}
        s.acc.append(a); return len(s.acc)-1
    def view(s, raw):
        off = len(s.data); s.data += pad(raw)
        s.views.append({"buffer": 0, "byteOffset": off, "byteLength": len(raw)}); return len(s.views)-1

def flat(vs): return struct.pack("<%df" % len(sum(map(list, vs), [])), *sum(map(list, vs), []))

# ---- cubo 24 vértices texturizado ----
faces = [  # normal, 4 esquinas (antihorario visto desde fuera)
 ((0,0,1), [(-1,-1,1),(1,-1,1),(1,1,1),(-1,1,1)]),
 ((0,0,-1), [(1,-1,-1),(-1,-1,-1),(-1,1,-1),(1,1,-1)]),
 ((1,0,0), [(1,-1,1),(1,-1,-1),(1,1,-1),(1,1,1)]),
 ((-1,0,0), [(-1,-1,-1),(-1,-1,1),(-1,1,1),(-1,1,-1)]),
 ((0,1,0), [(-1,1,1),(1,1,1),(1,1,-1),(-1,1,-1)]),
 ((0,-1,0), [(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1)]),
]
P, N, UV, I = [], [], [], []
for n, cs in faces:
    base = len(P)
    for c, uv in zip(cs, [(0,1),(1,1),(1,0),(0,0)]):
        P.append(tuple(x*0.5 for x in c)); N.append(n); UV.append(uv)
    I += [base, base+1, base+2, base, base+2, base+3]
b = B()
ap = b.add(flat(P), 5126, 24, "VEC3", 34962)
b.acc[ap]["min"] = [-0.5]*3; b.acc[ap]["max"] = [0.5]*3
an = b.add(flat(N), 5126, 24, "VEC3", 34962)
au = b.add(flat(UV), 5126, 24, "VEC2", 34962)
ai = b.add(struct.pack("<36H", *I), 5123, 36, "SCALAR", 34963)
img = png(2, 2, [(255,0,0,255),(0,255,0,255),(0,0,255,255),(255,255,255,128)])
iv = b.view(img)
j = {"asset": {"version": "2.0", "generator": "make_gltf.py"}, "scene": 0, "scenes": [{"nodes": [0]}],
     "nodes": [{"name": "Cube", "mesh": 0, "extras": {"kind": "prop"}}],
     "meshes": [{"name": "CubeMesh", "primitives": [{"attributes": {"POSITION": ap, "NORMAL": an, "TEXCOORD_0": au}, "indices": ai, "material": 0}]}],
     "materials": [{"name": "Tex", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.25, "roughnessFactor": 0.75}, "doubleSided": True, "alphaMode": "MASK", "alphaCutoff": 0.3}],
     "textures": [{"source": 0}], "images": [{"bufferView": iv, "mimeType": "image/png", "name": "checker"}],
     "bufferViews": b.views, "accessors": b.acc, "buffers": [{"byteLength": len(b.data)}]}
open(f"{out}/cube.glb", "wb").write(glb(j, b.data))

# ---- plano emisivo, .gltf con .bin externo ----
b = B()
P = [(-1,0,-1),(1,0,-1),(1,0,1),(-1,0,1)]
ap = b.add(flat(P), 5126, 4, "VEC3"); an = b.add(flat([(0,1,0)]*4), 5126, 4, "VEC3")
ai = b.add(struct.pack("<6H", 0,2,1,0,3,2), 5123, 6, "SCALAR")
j = {"asset": {"version": "2.0"}, "scenes": [{"nodes": [0]}], "nodes": [{"name": "Plane", "mesh": 0}],
     "meshes": [{"primitives": [{"attributes": {"POSITION": ap, "NORMAL": an}, "indices": ai, "material": 0}]}],
     "materials": [{"name": "Glow", "emissiveFactor": [1.0, 0.5, 0.0], "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 4.0}}, "pbrMetallicRoughness": {"baseColorFactor": [0,0,0,1]}}],
     "extensionsUsed": ["KHR_materials_emissive_strength"],
     "bufferViews": b.views, "accessors": b.acc, "buffers": [{"uri": "plane.bin", "byteLength": len(b.data)}]}
open(f"{out}/plane.bin", "wb").write(b.data)
open(f"{out}/plane.gltf", "w").write(json.dumps(j, indent=1))

# ---- jerarquía: padre rot Y 90°, escala 2, traslación (0,1,0); hijo traslación (1,0,0) con triángulo ----
b = B()
ap = b.add(flat([(0,0,0),(1,0,0),(0,1,0)]), 5126, 3, "VEC3")
ai = b.add(struct.pack("<3H", 0,1,2), 5123, 3, "SCALAR")
s = 0.5 ** 0.5
j = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
     "nodes": [{"name": "Parent", "translation": [0,1,0], "rotation": [0, s, 0, s], "scale": [2,2,2], "children": [1]},
               {"name": "Spawn_Player", "translation": [1,0,0], "mesh": 0, "extras": {"team": 1}}],
     "meshes": [{"primitives": [{"attributes": {"POSITION": ap}, "indices": ai}]}],
     "bufferViews": b.views, "accessors": b.acc, "buffers": [{"byteLength": len(b.data)}]}
open(f"{out}/hier.glb", "wb").write(glb(j, b.data))

# ---- 'mapa' de prueba: suelo con damero, cubo con texturas, esfera metálica, material emisivo, hijo rotado, normal map ----
import math
def checker(n, c1, c2, cells):
    px = []
    for y in range(n):
        for x in range(n):
            px.append(c1 if ((x*cells//n) + (y*cells//n)) % 2 == 0 else c2)
    return px
def bumpnormal(n):
    # patrón de ladrillos/abolladuras: normales desde un campo de altura sinusoidal (OpenGL, Y arriba)
    px = []
    h = lambda x, y: math.sin(x*2*math.pi*4/n)*math.sin(y*2*math.pi*4/n)
    for y in range(n):
        for x in range(n):
            dx = (h(x+1, y) - h(x-1, y)) * 1.2
            dy = (h(x, y-1) - h(x, y+1)) * 1.2   # +Y de la imagen = arriba = V decreciente
            l = math.sqrt(dx*dx + dy*dy + 1)
            px.append((int((dx/l*0.5+0.5)*255), int((dy/l*0.5+0.5)*255), int((1/l*0.5+0.5)*255), 255))
    return px

def uvsphere(r, nu=48, nv=24):
    P, N, UV, T = [], [], [], []
    for j in range(nv+1):
        th = math.pi*j/nv
        for i in range(nu+1):
            ph = 2*math.pi*i/nu
            n = (math.sin(th)*math.cos(ph), math.cos(th), math.sin(th)*math.sin(ph))
            P.append(tuple(r*c for c in n)); N.append(n); UV.append((i/nu, j/nv))
    I = []
    for j in range(nv):
        for i in range(nu):
            a = j*(nu+1)+i; b_ = a+nu+1
            I += [a, a+1, b_, a+1, b_+1, b_]
    return P, N, UV, I

CP, CN, CUV, CI = [], [], [], []
for n_, cs in faces:
    base = len(CP)
    for c, uv in zip(cs, [(0,1),(1,1),(1,0),(0,0)]):
        CP.append(tuple(x*1.0 for x in c)); CN.append(n_); CUV.append(uv)
    CI += [base, base+1, base+2, base, base+2, base+3]
b = B()
def prim(P, N, UV, I, mat, tangents=None):
    ap = b.add(flat(P), 5126, len(P), "VEC3", 34962)
    lo = [min(p[k] for p in P) for k in range(3)]; hi = [max(p[k] for p in P) for k in range(3)]
    b.acc[ap]["min"] = lo; b.acc[ap]["max"] = hi
    an = b.add(flat(N), 5126, len(N), "VEC3", 34962)
    au = b.add(flat(UV), 5126, len(UV), "VEC2", 34962)
    ai = b.add(struct.pack("<%dI" % len(I), *I), 5125, len(I), "SCALAR", 34963)
    return {"attributes": {"POSITION": ap, "NORMAL": an, "TEXCOORD_0": au}, "indices": ai, "material": mat}

# suelo 40x40 (UV 0..8) con normal map, sin tangentes (el motor las genera)
G = 20
ground = prim([(-G,0,-G),(G,0,-G),(G,0,G),(-G,0,G)], [(0,1,0)]*4, [(0,0),(8,0),(8,8),(0,8)], [0,2,1,0,3,2], 0)
# cubo (reutiliza la geometría de arriba)
cube = prim(CP, CN, CUV, CI, 1)
sph = uvsphere(0.9); sphere = prim(*sph, 2)
sph2 = uvsphere(0.6); sphere2 = prim(*sph2, 3)
box = prim(CP, CN, CUV, CI, 1)  # COL_
# pared translúcida (blend) y un panel emisivo
quadP = [(-1,-1,0),(1,-1,0),(1,1,0),(-1,1,0)]
glass = prim(quadP, [(0,0,1)]*4, [(0,1),(1,1),(1,0),(0,0)], [0,1,2,0,2,3], 4)
glow = prim(quadP, [(0,0,1)]*4, [(0,1),(1,1),(1,0),(0,0)], [0,1,2,0,2,3], 5)
cimg = png(8, 8, checker(8, (200,200,200,255), (70,110,60,255), 4))
nimg = png(64, 64, bumpnormal(64))
bimg = png(2, 2, [(230,60,40,255),(240,240,240,255),(240,240,240,255),(230,60,40,255)])
iv = [b.view(cimg), b.view(nimg), b.view(bimg)]
sq = 0.5 ** 0.5
s2 = math.sin(math.radians(30)); c2 = math.cos(math.radians(30))
j = {"asset": {"version": "2.0", "generator": "make_gltf.py"}, "scene": 0, "scenes": [{"nodes": [0,1,2,3,4,5,6,7]}],
     "extensionsUsed": ["KHR_materials_emissive_strength"],
     "nodes": [
        {"name": "Suelo", "mesh": 0},
        {"name": "Cubo", "mesh": 1, "translation": [-3, 1.0, -2], "children": [8]},
        {"name": "EsferaMetal", "mesh": 2, "translation": [0, 0.9, -3]},
        {"name": "EsferaRugosa", "mesh": 3, "translation": [2.2, 0.6, -2.2]},
        {"name": "COL_suelo", "mesh": 4, "translation": [0, -1.0, 0], "scale": [40, 1, 40]},
        {"name": "Vidrio", "mesh": 5, "translation": [-1.5, 1.2, 1.5]},
        {"name": "Panel", "mesh": 6, "translation": [3.5, 1.6, 1.0], "rotation": [0, -s2, 0, c2], "scale": [1.2, 0.9, 1]},
        {"name": "Spawn_Inicio", "translation": [0, 0, 6], "rotation": [0, 1, 0, 0], "extras": {"team": 0}},
        {"name": "CuboHijo", "mesh": 1, "translation": [0, 1.1, 0], "rotation": [0, math.sin(math.radians(22.5)), 0, math.cos(math.radians(22.5))], "scale": [0.6, 0.6, 0.6]},
     ],
     "meshes": [{"name": "SueloM", "primitives": [ground]}, {"name": "CuboM", "primitives": [cube]}, {"name": "Esfera1", "primitives": [sphere]},
                {"name": "Esfera2", "primitives": [sphere2]}, {"name": "ColM", "primitives": [box]}, {"name": "VidrioM", "primitives": [glass]}, {"name": "PanelM", "primitives": [glow]}],
     "materials": [
        {"name": "Suelo", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8}, "normalTexture": {"index": 1, "scale": 1.0}},
        {"name": "Cubo", "pbrMetallicRoughness": {"baseColorTexture": {"index": 2}, "metallicFactor": 0.0, "roughnessFactor": 0.5}},
        {"name": "Metal", "pbrMetallicRoughness": {"baseColorFactor": [0.95, 0.75, 0.35, 1], "metallicFactor": 1.0, "roughnessFactor": 0.25}},
        {"name": "Plastico", "pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.45, 0.9, 1], "metallicFactor": 0.0, "roughnessFactor": 0.35}},
        {"name": "Vidrio", "alphaMode": "BLEND", "doubleSided": True, "pbrMetallicRoughness": {"baseColorFactor": [0.4, 0.8, 1.0, 0.35], "metallicFactor": 0.0, "roughnessFactor": 0.1}},
        {"name": "Brillo", "emissiveFactor": [1.0, 0.45, 0.1], "doubleSided": True, "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 3.0}}, "pbrMetallicRoughness": {"baseColorFactor": [0.05, 0.05, 0.05, 1], "metallicFactor": 0.0}},
     ],
     "textures": [{"source": 0}, {"source": 1}, {"source": 2}],
     "images": [{"bufferView": iv[0], "mimeType": "image/png", "name": "damero"}, {"bufferView": iv[1], "mimeType": "image/png", "name": "bumps"}, {"bufferView": iv[2], "mimeType": "image/png", "name": "cubo"}],
     "bufferViews": b.views, "accessors": b.acc, "buffers": [{"byteLength": len(b.data)}]}
open(f"{out}/map.glb", "wb").write(glb(j, b.data))
# ---- lámpara de poste: poste oscuro + bombilla emisiva + nodo Light_ (luz puntual cálida vía extras) ----
b = B()
post = prim([(x*0.06, (y+1)*1.1, z*0.06) for (x, y, z) in CP], CN, CUV, CI, 0)
bs = uvsphere(0.16)
bulb = prim([(x, y+2.3, z) for (x, y, z) in bs[0]], bs[1], bs[2], bs[3], 1)
cap = prim([(x*0.22, y*0.04+2.62, z*0.22) for (x, y, z) in CP], CN, CUV, CI, 0)
j = {"asset": {"version": "2.0", "generator": "make_gltf.py"}, "scene": 0, "scenes": [{"nodes": [0, 1]}],
     "extensionsUsed": ["KHR_materials_emissive_strength"],
     "nodes": [{"name": "Lampara", "mesh": 0}, {"name": "Light_Bombilla", "translation": [0, 2.3, 0], "extras": {"color": [1.0, 0.62, 0.28], "intensity": 14, "radius": 10}}],
     "meshes": [{"name": "LamparaM", "primitives": [post, cap, bulb]}],
     "materials": [{"name": "Poste", "pbrMetallicRoughness": {"baseColorFactor": [0.08, 0.08, 0.09, 1], "metallicFactor": 0.8, "roughnessFactor": 0.4}},
                   {"name": "Bombilla", "emissiveFactor": [1.0, 0.62, 0.25], "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 6.0}}, "pbrMetallicRoughness": {"baseColorFactor": [0.1, 0.07, 0.04, 1], "metallicFactor": 0.0, "roughnessFactor": 0.5}}],
     "bufferViews": b.views, "accessors": b.acc, "buffers": [{"byteLength": len(b.data)}]}
open(f"{out}/lampara.glb", "wb").write(glb(j, b.data))
print("ok", out)
