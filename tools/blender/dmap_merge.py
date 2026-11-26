#!/usr/bin/env python3
"""Fusiona bloques `entity ...` en un .dmap FUENTE sin reescribirlo entero (python3 estandar, sin Blender).

  dmap_merge.py mapa.dmap [--remove nombre ...] [--camera "yaw,pitch,dist,fov,tx,ty,tz"] [log1.txt log2.txt ... | -]

Lee de los ficheros (o de stdin con `-`) todas las lineas de bloques `entity NOMBRE ...` (la linea `entity` y las lineas siguientes con
sangria de dos espacios), p. ej. los logs de Blender de los scripts obj_*.py (que los emiten con photo_ref.emit_entity). Cada bloque
reemplaza en sitio al del mismo nombre del .dmap; los nuevos se insertan antes de `entity inicio spawn` (o al final). Todo lo demas
(cabecera, comentarios, luces, entidades que ningun log menciona) queda intacto. --remove quita entidades por nombre.
--camera actualiza la linea `camera` (y el comentario de camaras si se pasa con formato photo_ref.CAM_N_ARG).
Imprime que bloques se reemplazaron / anadieron / quitaron."""
import re
import sys


def parse_blocks(text):
    blocks, cur = {}, None
    for ln in text.splitlines():
        if ln.startswith("entity "):
            cur = ln.split()[1]
            blocks[cur] = [ln]
        elif cur and ln.startswith("  ") and ln.strip():
            blocks[cur].append(ln)
        else:
            cur = None
    return blocks


def merge(path, new_blocks, remove=(), camera=None):
    lines = open(path).read().split("\n")
    out, i, done = [], 0, set()
    rep, rem = [], []
    while i < len(lines):
        ln = lines[i]
        m = re.match(r"entity (\S+)", ln)
        if m:
            name = m.group(1)
            j = i + 1
            while j < len(lines) and lines[j].startswith("  ") and lines[j].strip():
                j += 1
            if name in remove:
                rem.append(name)
                i = j
                if i < len(lines) and not lines[i].strip():
                    i += 1
                continue
            if name in new_blocks:
                out += new_blocks[name]
                done.add(name)
                rep.append(name)
                i = j
                continue
        elif camera and ln.startswith("camera "):
            ln = "camera " + camera.replace(",", " ")
        elif camera and ln.startswith("# Camaras de la foto"):
            ln = "# Camaras de la foto (render_map --size 751x625): NORTE  --cam %s   SUR  --cam %s" % (camera, camera.rsplit(",", 1)[0] + ",0")
        out.append(ln)
        i += 1
    add = [n for n in new_blocks if n not in done]
    if add:
        k = next((n for n, l in enumerate(out) if l.startswith("entity inicio spawn")), len(out))
        ins = []
        for n in add:
            ins += new_blocks[n] + [""]
        out[k:k] = ins
    open(path, "w").write("\n".join(out))
    print(f"[dmap_merge] {path}: reemplazados {rep}; anadidos {add}; quitados {rem}")


if __name__ == "__main__":
    a = sys.argv[1:]
    dmap = a.pop(0)
    remove, camera, srcs = [], None, []
    while a:
        x = a.pop(0)
        if x == "--remove":
            remove.append(a.pop(0))
        elif x == "--camera":
            camera = a.pop(0)
        else:
            srcs.append(x)
    text = "\n".join(sys.stdin.read() if s == "-" else open(s).read() for s in srcs)
    merge(dmap, parse_blocks(text), remove, camera)
