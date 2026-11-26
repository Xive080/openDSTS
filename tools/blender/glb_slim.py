"""Aligera un GLB: reduce las texturas (tope por rol) y las recodifica (albedo/ORM/normal sin alfa -> JPEG; con alfa -> PNG).
El cargador del motor (crate gltf + `image` con features png y jpeg) lee ambos. No toca la geometria ni los materiales.

  flatpak run --user --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/DSTS-engine org.blender.Blender -b \\
     -P /home/deck/DSTS-engine/tools/blender/glb_slim.py -- in=a.glb [out=b.glb (por defecto, sobrescribe in)] [alb=2048] [nrm=1024] [orm=1024]
     [q=90 (JPEG albedo)] [qn=95 (JPEG normal/ORM)] [pngnrm=0 (1: normales en PNG sin perdida)]
Varios archivos: in=a.glb,b.glb,c.glb (con out ausente se sobrescriben).
Tope por rol: solo se reduce (divisiones por 2 exactas -> promedio de 2x2). Imprime tamanos antes/despues.
Nota: Image.save() de Blender; las imagenes se cargan en Non-Color para que no haya conversion de espacio de color al recodificar.
"""
import json
import os
import struct
import sys
import tempfile

import bpy

ARGS = dict(a.split("=", 1) for a in (sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []) if "=" in a)
CAP = {"alb": int(ARGS.get("alb", 2048)), "nrm": int(ARGS.get("nrm", 1024)), "orm": int(ARGS.get("orm", 1024))}
Q_ALB = int(ARGS.get("q", 90))
Q_NRM = int(ARGS.get("qn", 95))
PNG_NRM = ARGS.get("pngnrm", "0") == "1"


def read_glb(path):
    d = open(path, "rb").read()
    jl, _ = struct.unpack_from("<II", d, 12)
    js = json.loads(d[20:20 + jl])
    off = 20 + jl
    bl, _ = struct.unpack_from("<II", d, off)
    return js, d[off + 8:off + 8 + bl]


def write_glb(path, js, blob):
    blob = blob + b"\0" * (-len(blob) % 4)
    js["buffers"] = [{"byteLength": len(blob)}]
    jb = json.dumps(js, separators=(",", ":")).encode()
    jb += b" " * (-len(jb) % 4)
    total = 12 + 8 + len(jb) + 8 + len(blob)
    with open(path, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, total))
        f.write(struct.pack("<II", len(jb), 0x4E4F534A) + jb)
        f.write(struct.pack("<II", len(blob), 0x004E4942) + blob)


def roles(js):
    r = {}
    for m in js.get("materials", []):
        pb = m.get("pbrMetallicRoughness", {})
        for k, role in (("baseColorTexture", "alb"), ("metallicRoughnessTexture", "orm")):
            if k in pb:
                r.setdefault(js["textures"][pb[k]["index"]]["source"], role)
        for k, role in (("normalTexture", "nrm"), ("occlusionTexture", "orm")):
            if k in m:
                r.setdefault(js["textures"][m[k]["index"]]["source"], role)
    return r


def recode(data, mime, role, tmp):
    ext = "png" if "png" in mime else "jpg"
    src = os.path.join(tmp, "in." + ext)
    open(src, "wb").write(data)
    im = bpy.data.images.load(src)
    im.colorspace_settings.name = "Non-Color"
    w, h = im.size
    alpha = False
    if im.channels == 4 and ext == "png":
        px = im.pixels[:]
        alpha = min(px[3::4]) < 0.999
        del px
    cap = CAP[role]
    nw, nh = w, h
    while max(nw, nh) > cap and nw % 2 == 0 and nh % 2 == 0:
        nw //= 2
        nh //= 2
    if (nw, nh) != (w, h):
        im.scale(nw, nh)
    png = alpha or (role == "nrm" and PNG_NRM)
    dst = os.path.join(tmp, "out." + ("png" if png else "jpg"))
    im.file_format = "PNG" if png else "JPEG"
    if png:
        im.save(filepath=dst)
    else:
        im.save(filepath=dst, quality=Q_ALB if role == "alb" else Q_NRM)
    bpy.data.images.remove(im)
    out = open(dst, "rb").read()
    if len(out) >= len(data) and (nw, nh) == (w, h):          # no mejora: se deja el original
        return data, mime, (w, h), (w, h)
    return out, "image/png" if png else "image/jpeg", (w, h), (nw, nh)


def slim(path_in, path_out):
    js, blob = read_glb(path_in)
    rl = roles(js)
    img_bv = {im["bufferView"]: (i, im) for i, im in enumerate(js.get("images", [])) if "bufferView" in im}
    new = []
    tmp = tempfile.mkdtemp(prefix="slim_")
    info = []
    for j, bv in enumerate(js["bufferViews"]):
        data = blob[bv.get("byteOffset", 0):bv.get("byteOffset", 0) + bv["byteLength"]]
        if j in img_bv:
            i, im = img_bv[j]
            data, mime, s0, s1 = recode(data, im.get("mimeType", "image/png"), rl.get(i, "alb"), tmp)
            im["mimeType"] = mime
            info.append((rl.get(i, "alb"), s0, s1, len(data) // 1024))
        new.append(data)
    out = bytearray()
    for j, data in enumerate(new):
        out += b"\0" * (-len(out) % 4)
        js["bufferViews"][j]["byteOffset"] = len(out)
        js["bufferViews"][j]["byteLength"] = len(data)
        out += data
    write_glb(path_out, js, bytes(out))
    return info


if __name__ == "__main__":
    for f in ARGS["in"].split(","):
        o = ARGS.get("out", f)
        before = os.path.getsize(f)
        info = slim(f, o)
        print(f"[slim] {os.path.basename(f)}: {before // 1024} KB -> {os.path.getsize(o) // 1024} KB; " +
              " ".join(f"{r}{s0[0]}x{s0[1]}->{s1[0]}x{s1[1]}({k}K)" for r, s0, s1, k in info))
