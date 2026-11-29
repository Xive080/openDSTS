"""Agranda las casas del claro para que quepa el personaje (1,45 m) y recoloca el conjunto.
Parte SIEMPRE de claro_completo.dmap.bak_escala (original) y reescribe claro_completo.dmap:
  casa_beige, cobertizo, caseta_negra, bano, losa, vallas, saco: pos' = C + K*(pos-C), `scale K K K`.
  huerto y jardineras: solo se desplazan (KP) para no solaparse con las casas; conservan su tamano.
Uso: python3 tools/escalar_casas.py [K=1.8] [KP=...] [cx=-2.5] [cz=-15.2]"""
import sys, re
A = dict(a.split("=") for a in sys.argv[1:] if "=" in a)
K = float(A.get("K", 1.8)); CX = float(A.get("cx", -2.5)); CZ = float(A.get("cz", -15.2))
BIG = ["casa_beige", "cobertizo", "caseta_negra", "bano", "losa", "vallas", "saco"]
MOVE = {"huerto": (float(A.get("hx", -2.63)), float(A.get("hz", -22.27))),
        "jardinera_1": (float(A.get("j1x", 1.289)), float(A.get("j1z", -22.087))),
        "jardinera_2": (float(A.get("j2x", 2.035)), float(A.get("j2z", -21.358))),
        "jardinera_3": (float(A.get("j3x", 2.939)), float(A.get("j3z", -20.756)))}
P = "/home/deck/DSTS-engine/crates/world/examples/maps/claro_completo.dmap"
L = open(P + ".bak_escala").read().split("\n")
out = []; cur = None
for l in L:
    m = re.match(r"entity (\S+)", l)
    if m: cur = m.group(1)
    if cur in BIG and l.strip().startswith("pos "):
        x, y, z = map(float, l.split()[1:4])
        nx, nz = CX + K * (x - CX), CZ + K * (z - CZ)
        out.append(f"  pos {nx:.3f} {y:.3f} {nz:.3f}"); out.append(f"  scale {K} {K} {K}"); continue
    if cur in MOVE and l.strip().startswith("pos "):
        x, y, z = map(float, l.split()[1:4]); out.append(f"  pos {MOVE[cur][0]:.3f} {y:.3f} {MOVE[cur][1]:.3f}"); continue
    out.append(l)
open(P, "w").write("\n".join(out)); print("ok K=", K)
