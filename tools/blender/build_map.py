#!/usr/bin/env python3
"""Regenera TODO el mapa claro_completo en orden: terreno -> objetos -> (strip) -> aligerado de texturas -> .dmap.
Python 3 estandar (sin numpy): lanza Blender headless (flatpak) para cada paso. Ver docs/BLENDER.md ("Construir el mapa entero").

  python3 tools/blender/build_map.py [--steps terrain,objects,strip,slim,dmap] [--only obj_bano,obj_plaza,...] [--jobs 2]
                                     [--textures /home/deck/DSTS-textures] [--dmap ruta.dmap] [--logs carpeta]

Pasos
  terrain  make_map.py only=terrain      -> maps/claro_terreno.glb (suelo horneado procedural + COL_terreno/COL_pared; sin agua/pared/rocas)
  objects  obj_*.py (en paralelo, --jobs) -> maps/obj/*.glb y maps/claro_bosque.glb / claro_vegetacion.glb; los scripts emiten bloques
           `entity ...` por stdout (photo_ref.emit_entity) que se guardan en el log de cada uno
  strip    obj_strip_nodes.py             -> vacia agua/pared_roca/roca_ de claro_terreno.glb si existieran (no-op con el terreno nuevo)
  slim     glb_slim.py                    -> texturas a tope por rol y JPEG sin alfa (30-60 MB -> 3-10 MB por objeto)
  dmap     dmap_merge.py                  -> fusiona los bloques emitidos en claro_completo.dmap (fichero FUENTE: no se reescribe entero),
           quita la entidad antigua `casas` y actualiza la camara de la cabecera con photo_ref.CAM

Orden de dependencias: el terreno primero (plaza, estanque y acantilado leen su altura); el resto son independientes.
make_map.py solo se usa para el terreno (props/forest antiguos requieren legacy=1)."""
import argparse
import concurrent.futures as cf
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))

# (script, argumentos, nombre del log). Los GLB se escriben en <textures>/maps[/obj].
OBJECTS = [
    ("obj_arboles.py", [], "arboles"),
    ("obj_plaza.py", [], "plaza"),
    ("obj_acantilado.py", [], "acantilado"),
    ("obj_estanque.py", [], "estanque"),
    ("obj_caseta_negra.py", [], "caseta_negra"),
    ("obj_casa_beige.py", [], "casa_beige"),
    ("obj_cobertizo.py", [], "cobertizo"),
    ("obj_bano.py", [], "bano"),
    ("obj_losa.py", [], "losa"),
    ("obj_vallas.py", [], "vallas"),
    ("obj_jardineras.py", [], "jardineras"),
    ("obj_huerto.py", [], "huerto"),
]
# Entidades antiguas que ya no existen (sustituidas por las de los objetos): se quitan del .dmap
REMOVE = ["casas"]
# GLB a aligerar: nombre -> (alb, nrm, orm) topes en px (por defecto 2048, 1024, 1024)
SLIM = {
    "claro_terreno.glb": (4096, 2048, 1024),
    "obj/plaza.glb": (4096, 2048, 2048),
    "obj/acantilado.glb": (2048, 2048, 1024),
    "obj/caseta_negra.glb": (2048, 2048, 1024),
    "claro_bosque.glb": (2048, 1024, 1024),
}


def blender(script, args, log, textures, tmp_dirs):
    cmd = ["flatpak", "run", "--user", f"--filesystem={REPO}", f"--filesystem={textures}", "--filesystem=/home/deck/.claude",
           "org.blender.Blender", "-b", "-P", os.path.join(HERE, script), "--"] + args
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, text=True)
    out = p.stdout + p.stderr
    with open(log, "w") as f:
        f.write(out)
    bad = p.returncode != 0 or "Traceback" in out
    print(f"  {'FALLO' if bad else 'ok   '} {script} {' '.join(args)} ({time.time() - t0:.0f} s) -> {log}", flush=True)
    if bad:
        print("\n".join(out.splitlines()[-15:]))
    return not bad


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--steps", default="terrain,objects,strip,slim,dmap")
    ap.add_argument("--only", default="", help="lista de scripts de objetos (p. ej. obj_bano,obj_losa); por defecto todos")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--textures", default="/home/deck/DSTS-textures")
    ap.add_argument("--dmap", default=os.path.join(REPO, "crates/world/examples/maps/claro_completo.dmap"))
    ap.add_argument("--logs", default="")
    a = ap.parse_args()
    steps = set(a.steps.split(","))
    maps = os.path.join(a.textures, "maps")
    logs = a.logs or os.path.join(maps, "_build_logs")
    os.makedirs(logs, exist_ok=True)
    only = {s if s.endswith(".py") else s + ".py" for s in a.only.split(",") if s}
    ok = True

    if "terrain" in steps:
        print("[terreno]")
        ok &= blender("make_map.py", ["only=terrain", f"out={maps}", f"tex={a.textures}"], os.path.join(logs, "terreno.log"), a.textures, [])
        if not ok:
            sys.exit("terreno fallo")

    if "objects" in steps:
        print("[objetos]")
        jobs = [(s, ar, n) for (s, ar, n) in OBJECTS if not only or s in only]
        with cf.ThreadPoolExecutor(a.jobs) as ex:
            res = list(ex.map(lambda j: blender(j[0], j[1], os.path.join(logs, j[2] + ".log"), a.textures, []), jobs))
        ok &= all(res)

    if "strip" in steps:
        print("[strip]")
        t = os.path.join(maps, "claro_terreno.glb")
        if os.path.exists(t):
            subprocess.run([sys.executable, os.path.join(HERE, "obj_strip_nodes.py"), t, t, "agua", "pared_roca", "roca_"], check=True)

    if "slim" in steps:
        print("[slim]")
        names = [n for n in ["claro_terreno.glb", "claro_bosque.glb", "claro_vegetacion.glb"] +
                 ["obj/" + f for f in sorted(os.listdir(os.path.join(maps, "obj"))) if f.endswith(".glb")] if os.path.exists(os.path.join(maps, n))]
        groups = {}
        for n in names:
            groups.setdefault(SLIM.get(n, (2048, 1024, 1024)), []).append(os.path.join(maps, n))
        for (al, nr, orm), files in groups.items():
            ok &= blender("glb_slim.py", [f"in={','.join(files)}", f"alb={al}", f"nrm={nr}", f"orm={orm}"],
                          os.path.join(logs, f"slim_{al}_{nr}_{orm}.log"), a.textures, [])

    if "dmap" in steps:
        print("[dmap]")
        sys.path.insert(0, HERE)
        import dmap_merge as DM
        txt = ""
        for f in sorted(os.listdir(logs)):
            if f.endswith(".log") and not f.startswith(("slim", "terreno")):
                txt += open(os.path.join(logs, f), errors="replace").read() + "\n"
        txt = re.sub(r"^\d\d:\d\d:\d\d \| .*$", "", txt, flags=re.M)      # lineas de log de Blender: no son bloques
        src = open(os.path.join(HERE, "photo_ref.py")).read()        # photo_ref importa numpy: se leen las constantes por texto
        c = {k: re.search(rf"{k}=([-\d.]+)", src).group(1) for k in ("pitch", "dist", "fov")}
        zn = re.search(r"^ZN = ([-\d.]+)", src, re.M).group(1)
        cam = f"0,{c['pitch']},{c['dist']},{c['fov']},0,0,{zn}"
        DM.merge(a.dmap, DM.parse_blocks(txt), REMOVE, cam)

    print("TODO OK" if ok else "HUBO FALLOS")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
