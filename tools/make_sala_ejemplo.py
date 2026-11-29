#!/usr/bin/env python3
"""Genera el modelo glTF de la zona de ejemplo (un solo sala_ejemplo.gltf con buffer e imagen embebidos en base64; los .png/.bin estan en .gitignore), python3 puro, datos sinteticos.
Uso: python3 tools/make_sala_ejemplo.py crates/world/examples/models
Sala de 8 x 8 m abierta por +Z; suelo, 3 paredes, un pilar metalico. Origen en el suelo, Y arriba, metros.
Nodos COL_* = colision (no se dibujan)."""
import json, struct, zlib, sys, os, base64
out = sys.argv[1]; os.makedirs(out, exist_ok=True)

def png(w, h, px):
    raw = b"".join(b"\x00" + bytes(sum((list(px[y*w+x]) for x in range(w)), [])) for y in range(h))
    def ch(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")
# baldosas 64x64 (color base, sRGB)
px = []
for y in range(64):
    for x in range(64):
        a = ((x // 16) + (y // 16)) % 2
        g = 205 if a else 160
        if x % 16 == 0 or y % 16 == 0: g = 110
        px.append((g, g - 8, g - 20, 255))
PNG = png(64, 64, px)
b64 = lambda b: base64.b64encode(b).decode()

FACES = [((0,0,1),[(-1,-1,1),(1,-1,1),(1,1,1),(-1,1,1)]),((0,0,-1),[(1,-1,-1),(-1,-1,-1),(-1,1,-1),(1,1,-1)]),
 ((1,0,0),[(1,-1,1),(1,-1,-1),(1,1,-1),(1,1,1)]),((-1,0,0),[(-1,-1,-1),(-1,-1,1),(-1,1,1),(-1,1,-1)]),
 ((0,1,0),[(-1,1,1),(1,1,1),(1,1,-1),(-1,1,-1)]),((0,-1,0),[(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1)])]
UV = [(0,1),(1,1),(1,0),(0,0)]
def box(c, h, uvscale=1.0):
    """caja de centro c y semiextensiones h -> (pos, nor, uv, idx); UV en metros * uvscale"""
    P, N, T, I = [], [], [], []
    for n, cs in FACES:
        b = len(P)
        for k, v in enumerate(cs):
            P.append((c[0]+v[0]*h[0], c[1]+v[1]*h[1], c[2]+v[2]*h[2])); N.append(n)
            T.append((UV[k][0]*2*max(h)*uvscale, UV[k][1]*2*max(h)*uvscale))
        I += [b, b+1, b+2, b, b+2, b+3]
    return P, N, T, I

blob = b""; views = []; accs = []; meshes = []
def add(raw, ctype, count, typ, target, mm=None):
    global blob
    off = len(blob); blob += raw + b"\0" * (-len(raw) % 4)
    views.append({"buffer": 0, "byteOffset": off, "byteLength": len(raw), "target": target})
    a = {"bufferView": len(views)-1, "componentType": ctype, "count": count, "type": typ}
    if mm: a["min"], a["max"] = mm
    accs.append(a); return len(accs)-1
def mesh(name, parts, mat):
    P, N, T, I = [], [], [], []
    for p in parts:
        b = len(P); P += p[0]; N += p[1]; T += p[2]; I += [i + b for i in p[3]]
    f = lambda vs: struct.pack("<%df" % (3*len(vs)), *[x for v in vs for x in v])
    mn = [min(v[i] for v in P) for i in range(3)]; mx = [max(v[i] for v in P) for i in range(3)]
    ap = add(f(P), 5126, len(P), "VEC3", 34962, (mn, mx)); an = add(f(N), 5126, len(N), "VEC3", 34962)
    at = add(struct.pack("<%df" % (2*len(T)), *[x for v in T for x in v]), 5126, len(T), "VEC2", 34962)
    ai = add(struct.pack("<%dH" % len(I), *I), 5123, len(I), "SCALAR", 34963)
    meshes.append({"name": name, "primitives": [{"attributes": {"POSITION": ap, "NORMAL": an, "TEXCOORD_0": at}, "indices": ai, "material": mat}]})
    return len(meshes)-1

# sala: suelo 8x8 (y -0.2..0), paredes de 3 m y 0.2 de grosor (fondo -Z, izq -X, der +X)
suelo = box((0,-0.1,0),(4,0.1,4), 0.5)
fondo = box((0,1.5,-3.9),(4,1.5,0.1), 0.5)
izq = box((-3.9,1.5,0),(0.1,1.5,4), 0.5)
der = box((3.9,1.5,0),(0.1,1.5,4), 0.5)
pilar = box((1.5,0.75,-1.5),(0.35,0.75,0.35), 1.0)
m_suelo = mesh("suelo", [suelo], 0)
m_pared = mesh("paredes", [fondo, izq, der], 1)
m_pilar = mesh("pilar", [pilar], 2)
# colision (cajas simples, sin material util)
c_suelo = mesh("COL_suelo", [suelo], 1)
c_pared = mesh("COL_paredes", [fondo, izq, der], 1)
c_pilar = mesh("COL_pilar", [pilar], 1)

mats = [
 {"name": "baldosa", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.55}},
 {"name": "yeso", "pbrMetallicRoughness": {"baseColorFactor": [0.82, 0.78, 0.70, 1], "metallicFactor": 0.0, "roughnessFactor": 0.85}},
 {"name": "metal", "pbrMetallicRoughness": {"baseColorFactor": [0.75, 0.78, 0.82, 1], "metallicFactor": 1.0, "roughnessFactor": 0.30}},
]
nodes = [{"name": n, "mesh": i} for i, n in enumerate(["suelo", "paredes", "pilar", "COL_suelo", "COL_paredes", "COL_pilar"])]
# mallas en orden de creacion: suelo, paredes, pilar, COL_* -> indices 0..5
j = {"asset": {"version": "2.0", "generator": "make_sala_ejemplo.py"}, "scene": 0, "scenes": [{"nodes": list(range(len(nodes)))}],
     "nodes": nodes, "meshes": meshes, "materials": mats, "textures": [{"source": 0, "sampler": 0}], "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
     "images": [{"uri": "data:image/png;base64," + b64(PNG)}], "buffers": [{"uri": "data:application/octet-stream;base64," + b64(blob), "byteLength": len(blob)}], "bufferViews": views, "accessors": accs}
open(os.path.join(out, "sala_ejemplo.gltf"), "w").write(json.dumps(j, indent=1))
