#!/usr/bin/env python3
"""Quita de la escena de un GLB los nodos cuyo nombre empiece por los prefijos dados (los datos quedan sin referenciar).
Uso: obj_strip_nodes.py entrada.glb salida.glb prefijo [prefijo ...]    (p.ej. agua pared_roca roca_)
Sirve para que claro_terreno.glb no dibuje la pared/rocas/agua antiguas cuando las sustituyen acantilado.glb y estanque.glb."""
import json
import struct
import sys

src, dst, *pre = sys.argv[1:]
d = open(src, "rb").read()
ln, _ = struct.unpack_from("<II", d, 12)
js = json.loads(d[20:20 + ln])
drop = {i for i, n in enumerate(js["nodes"]) if any(n.get("name", "").startswith(p) for p in pre)}
for s in js["scenes"]:
    s["nodes"] = [i for i in s["nodes"] if i not in drop]
for i in drop:
    js["nodes"][i].pop("mesh", None)        # el cargador del motor recorre todos los nodos: se vacian
    js["nodes"][i].pop("skin", None)
for n in js["nodes"]:
    if "children" in n:
        n["children"] = [c for c in n["children"] if c not in drop]
nb = json.dumps(js, separators=(",", ":")).encode()
nb += b" " * (-len(nb) % 4)
rest = d[20 + ln:]
open(dst, "wb").write(d[:8] + struct.pack("<I", 12 + 8 + len(nb) + len(rest)) + struct.pack("<II", len(nb), 0x4E4F534A) + nb + rest)
print(f"quitados {len(drop)} nodos")
