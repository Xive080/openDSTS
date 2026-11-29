"""Green Gym: mapa nuevo (replica de la referencia del usuario) -> crates/world/examples/maps/green_gym.dmap
+ /home/deck/DSTS-textures/maps/obj/gym_carteles.glb (carteles con iconos de neón y el texto rojo de la roca).
Terreno/camino/estanque procedurales del motor; rocas del juego (game:*.geom); carteles = GLB con texturas dibujadas con PIL.
Ejes: X derecha, Z hacia el jugador (la referencia mira hacia -Z). Uso: python3 tools/make_green_gym.py"""
import math, numpy as np, trimesh
from PIL import Image, ImageDraw, ImageFont
from trimesh.visual.material import PBRMaterial
OUT_MAP = "/home/deck/DSTS-engine/crates/world/examples/maps/green_gym.dmap"
OBJ = "/home/deck/DSTS-textures/maps/obj/"
FONT = "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc"
def font(sz):
    for p in (FONT, "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"):
        try: return ImageFont.truetype(p, sz, index=0)
        except Exception: pass
    return ImageFont.load_default()

# ---------- carteles ----------
def icon(kind, S=256):
    im = Image.new("RGBA", (S, S), (14, 16, 18, 255)); d = ImageDraw.Draw(im); c = S // 2
    d.rectangle((6, 6, S - 7, S - 7), outline=(60, 70, 66, 255), width=6)
    if kind == "sol":
        for k in range(12):
            a = k * math.pi / 6; d.line((c + 30 * math.cos(a), c + 30 * math.sin(a), c + 86 * math.cos(a), c + 86 * math.sin(a)), fill=(235, 220, 60, 255), width=12)
        d.ellipse((c - 30, c - 30, c + 30, c + 30), fill=(70, 200, 90, 255))
    elif kind == "flechas":
        for o in (-40, 30):
            d.polygon([(c + o - 30, c - 60), (c + o + 30, c), (c + o - 30, c + 60), (c + o - 30, c + 30), (c + o, c), (c + o - 30, c - 30)], fill=(240, 210, 50, 255))
    elif kind == "corazon":
        d.ellipse((c - 70, c - 66, c, c + 4), fill=(235, 60, 150, 255)); d.ellipse((c, c - 66, c + 70, c + 4), fill=(235, 60, 150, 255))
        d.polygon([(c - 68, c - 18), (c + 68, c - 18), (c, c + 76)], fill=(235, 60, 150, 255))
    elif kind == "ciclo":
        d.arc((c - 70, c - 70, c + 70, c + 70), 20, 300, fill=(60, 210, 220, 255), width=18); d.polygon([(c + 66, c - 10), (c + 96, c + 30), (c + 40, c + 34)], fill=(60, 210, 220, 255))
        d.ellipse((c - 24, c - 24, c + 24, c + 24), fill=(60, 210, 220, 255))
    elif kind == "equis":
        d.line((40, 40, S - 40, S - 40), fill=(60, 200, 190, 255), width=22); d.line((S - 40, 40, 40, S - 40), fill=(240, 130, 50, 255), width=22)
        d.ellipse((c - 26, c - 26, c + 26, c + 26), fill=(240, 220, 80, 255))
    elif kind == "dojo":
        d.rectangle((60, 40, S - 60, S - 40), fill=(90, 50, 140, 255)); d.rectangle((90, 70, S - 90, S - 70), fill=(60, 190, 90, 255)); d.text((c, c), "ジ", font=font(110), fill=(250, 240, 120, 255), anchor="mm")
    elif kind == "blanco":
        d.ellipse((50, 50, S - 50, S - 50), outline=(200, 90, 40, 255), width=14); d.ellipse((100, 100, S - 100, S - 100), fill=(200, 90, 40, 255))
    return im
def glow(im):  # emisivo = iconos sin el fondo
    a = np.array(im.convert("RGB")).astype(float); m = (a.max(2) > 90)[..., None]; return Image.fromarray((a * m).astype(np.uint8))
KINDS = ["sol", "flechas", "corazon", "ciclo", "equis", "dojo", "blanco"]
atlas = Image.new("RGBA", (256 * len(KINDS), 256))
for i, k in enumerate(KINDS): atlas.paste(icon(k), (256 * i, 0))
atlas_rgb = atlas.convert("RGB"); emi = glow(atlas)
wood = PBRMaterial(name="madera_cartel", baseColorFactor=[0.25, 0.17, 0.10, 1], roughnessFactor=0.9, metallicFactor=0.0)
face = PBRMaterial(name="cara_cartel", baseColorTexture=atlas_rgb, emissiveTexture=emi, emissiveFactor=[1, 1, 1], roughnessFactor=0.6, metallicFactor=0.0)
sc = trimesh.Scene()
def quad_uv(w, h, kind):
    i = KINDS.index(kind); u0, u1 = i / len(KINDS), (i + 1) / len(KINDS)
    v = np.array([[-w/2, -h/2, 0.0], [w/2, -h/2, 0.0], [w/2, h/2, 0.0], [-w/2, h/2, 0.0]]); f = np.array([[0, 1, 2], [0, 2, 3]])
    m = trimesh.Trimesh(v, f, process=False); m.visual = trimesh.visual.TextureVisuals(uv=np.array([[u0, 0], [u1, 0], [u1, 1], [u0, 1]]), material=face); return m
def board(name, kind, x, z, yaw, w=1.1, h=1.0, hz=1.1, tilt=-12):
    """Cartel: dos postes de madera + tablero oscuro + cara con icono. Posición de mundo (x, z), giro `yaw` (grados)."""
    Ry = trimesh.transformations.rotation_matrix(math.radians(yaw), [0, 1, 0]); T = trimesh.transformations.translation_matrix([x, 0, z]); base = T @ Ry
    for dx in (-w * 0.38, w * 0.38):
        p = trimesh.creation.box(extents=(0.1, hz + h * 0.5, 0.1)); p.apply_translation((dx, (hz + h * 0.5) / 2, 0)); p.visual.material = wood; p.apply_transform(base); sc.add_geometry(p, node_name=f"{name}_poste", geom_name=f"{name}_p{dx:+.1f}")
    fr = trimesh.creation.box(extents=(w + 0.12, h + 0.12, 0.08)); fr.apply_translation((0, 0, -0.045)); fr.visual.material = wood
    q = quad_uv(w, h, kind); Rt = trimesh.transformations.rotation_matrix(math.radians(tilt), [1, 0, 0]); Tt = trimesh.transformations.translation_matrix([0, hz + h / 2, 0])
    for m, nm in ((fr, "marco"), (q, "cara")):
        m.apply_transform(base @ Tt @ Rt); sc.add_geometry(m, node_name=f"{name}_{nm}", geom_name=f"{name}_{nm}")
# colocación (x,z en metros; referencia: 13 px/m, centro de imagen = origen)
B = [("cartel_sol", "sol", -8.6, -11.5, 20, 2.4, 1.6, 1.4), ("cartel_flechas", "flechas", 0.0, -6.7, -15, 1.0, 0.9, 0.8), ("cartel_ciclo", "ciclo", -4.2, -1.8, 25, 1.1, 1.0, 0.9),
     ("cartel_corazon", "corazon", 5.5, -1.5, -20, 1.1, 1.0, 0.9), ("cartel_equis", "equis", -3.0, 3.0, 10, 1.1, 1.0, 0.9), ("cartel_dojo", "dojo", -2.0, 7.5, 0, 1.6, 1.5, 1.0),
     ("cartel_blanco", "blanco", 7.2, -12.6, -25, 1.1, 1.0, 0.8)]
for n, k, x, z, yaw, w, h, hz in B: board(n, k, x, z, yaw, w, h, hz)
# texto rojo sobre la roca (decal con alfa)
dec = Image.new("RGBA", (512, 512), (0, 0, 0, 0)); dd = ImageDraw.Draw(dec); dd.text((256, 150), "グリーン", font=font(140), fill=(215, 30, 28, 255), anchor="mm"); dd.text((256, 340), "ジム", font=font(190), fill=(215, 30, 28, 255), anchor="mm")
dmat = PBRMaterial(name="texto_roca", baseColorTexture=dec, alphaMode="BLEND", emissiveTexture=dec.convert("RGB"), emissiveFactor=[0.35, 0.35, 0.35], roughnessFactor=0.8)
v = np.array([[-1.6, -1.5, 0], [1.6, -1.5, 0], [1.6, 1.5, 0], [-1.6, 1.5, 0]]); dq = trimesh.Trimesh(v, [[0, 1, 2], [0, 2, 3]], process=False)
dq.visual = trimesh.visual.TextureVisuals(uv=np.array([[0, 0], [1, 0], [1, 1], [0, 1]]), material=dmat)
Rd = trimesh.transformations.rotation_matrix(math.radians(-12), [0, 1, 0]) @ trimesh.transformations.rotation_matrix(math.radians(-38), [1, 0, 0])
dq.apply_transform(trimesh.transformations.translation_matrix([10.0, 2.7, 2.4]) @ Rd); sc.add_geometry(dq, node_name="texto_roca", geom_name="texto_roca")
sc.export(OBJ + "gym_carteles.glb")

# ---------- mapa ----------
L = ["dmap 1", "name green_gym", "# Generado por tools/make_green_gym.py. Terreno y rocas del motor/juego; carteles en gym_carteles.glb",
     "camera 0 37.0 33.0 19.5 0 0 0", "sky 0.45 0.62 0.85", "fog 0.62 0.74 0.84 120 400 0.0004", "sun 0.45 0.85 0.35 1.7",
     "ambient 0.70 0.78 0.86 0.42 0.40 0.34", "look 0.36 0.72 0.98 0.25 57343", ""]
def ent(name, kind, **p):
    L.append(f"entity {name} {kind}")
    for k in ("pos", "rot", "scale", "half", "event"):
        if k in p: L.append(f"  {k} {p.pop(k)}")
    for k, v in p.items(): L.append(f"  prop {k.replace('_', ' ', 1) if k=='snap_ground' else k} {v}")
    L.append("")
ent("terreno", "custom proc:terrain", args="26 200 11 0.25 3.5 grass_01_c soil_01_c sandbag_01_c")
ent("estanque", "custom proc:pond", args="2.3 -12.2 3.1 2.7 0.35 -0.1")
ent("camino", "custom proc:path", args="2.6 -16 -2.5 -9 -3.2 -3 -3.6 3 -4.4 9 -5.2 16 -6.5")
for i, (x, z, r) in enumerate([(9.5, 3.0, 3.2), (-8.5, 6.3, 2.4), (-2.0, 9.0, 2.0), (2.3, -8.5, 3.0)]): ent(f"parche_{i}", "custom proc:patch", args=f"{x} {z} {r}")
ent("evitar_estanque", "custom proc:keepout", args="2.3 -12.2 6"); ent("evitar_roca", "custom proc:keepout", args="10 0 5")
ent("carteles", "model ../../../../../DSTS-textures/maps/obj/gym_carteles.glb", pos="0 0 0", collide="none")
# anillo de rocas de la fuente
ring = ["d07cliff01d", "d05rock00", "d07cliff01c", "d07cliff01e"]
for i in range(14):
    a = i / 14 * 2 * math.pi; x, z = 2.3 + 3.9 * math.cos(a), -12.2 + 3.5 * math.sin(a)
    ent(f"fuente_roca_{i}", f"model game:{ring[i % 4]}.geom", pos=f"{x:.2f} 0 {z:.2f}", rot=f"0 {math.sin(a*0.85):.4f} 0 {math.cos(a*0.85):.4f}", scale=f"{0.42+0.08*math.sin(i*2.1):.2f} {0.40+0.08*math.cos(i):.2f} {0.45:.2f}", snap_ground="ground")
ent("luz_fuente", "light point", pos="2.3 1.2 -12.2", color="0.35 0.9 1.0", intensity="14", radius="10")
# roca grande de la derecha
ent("roca_grande", "model game:d05rock00.geom", pos="10.4 0 0.2", scale="1.6 1.6 1.6", snap_ground="ground")
ent("col_roca", "collider sphere 3.1", pos="10.4 1.4 0.2")
ent("col_fuente", "collider box 7.4 1.0 6.6", pos="2.3 0.5 -12.2")
# barril/tocón y objeto rojo (izquierda)
ent("barril", "custom proc:cyl", pos="-8.4 0 6.4", texture="d04woodfloor01_c", args="0.75 1.3 0.55 0.40 0.28", snap_ground="ground")
ent("col_barril", "collider box 1.5 1.3 1.5", pos="-8.4 0.65 6.4")
ent("objeto_rojo", "custom proc:cyl", pos="-10.3 0 1.4", texture="walllow01_c", args="0.8 0.9 0.85 0.12 0.10", snap_ground="ground")
# vallas (postes + travesaños) abajo a la derecha y abajo
def fence(tag, x0, z0, x1, z1):
    n = max(2, int(math.hypot(x1 - x0, z1 - z0) / 1.1)); yaw = math.atan2(-(z1 - z0), x1 - x0)
    for i in range(n + 1):
        x, z = x0 + (x1 - x0) * i / n, z0 + (z1 - z0) * i / n
        ent(f"{tag}_poste_{i}", "custom proc:box", pos=f"{x:.2f} 0 {z:.2f}", texture="d04woodfloor01_c", args="0.16 1.1 0.16 0.25 0.17 0.10", snap_ground="ground", collide="no")
    for j, hgt in enumerate((0.45, 0.85)):
        L.append(f"entity {tag}_rail_{j} custom proc:box\n  pos {(x0+x1)/2:.2f} {hgt} {(z0+z1)/2:.2f}\n  rot 0 {math.sin(yaw/2):.4f} 0 {math.cos(yaw/2):.4f}\n  prop texture d04woodfloor01_c\n  prop args {math.hypot(x1-x0, z1-z0):.2f} 0.1 0.08 0.25 0.17 0.10\n  prop collide no\n")
    cx, cz = (x0 + x1) / 2, (z0 + z1) / 2
    L.append(f"entity col_{tag} collider box {math.hypot(x1-x0, z1-z0):.2f} 1.2 0.3\n  pos {cx:.2f} 0.6 {cz:.2f}\n  rot 0 {math.sin(yaw/2):.4f} 0 {math.cos(yaw/2):.4f}\n")
fence("valla_d", 6.5, 5.6, 12.5, 6.6); fence("valla_a", -9.0, 10.2, -4.0, 9.0)
# árboles de borde (juego)
for i, (x0, z0, x1, z1, n) in enumerate([(-27, -27, 27, -20, 40), (-27, 16, 27, 27, 36), (-27, -20, -22.5, 16, 14), (22.5, -20, 27, 16, 14)]):
    ent(f"arboles_{i}", "custom proc:scatter", args=f"treel01.geom {x0} {z0} {x1} {z1} {n} {i+3} 0.45 0.65")
# muros invisibles del borde
for nm, h in (("muro_n", "26 4 0.5|0 2 -22"), ("muro_s", "26 4 0.5|0 2 22"), ("muro_o", "0.5 4 22|-22 2 0"), ("muro_e", "0.5 4 22|22 2 0")):
    s, p = h.split("|"); ent(nm, f"collider box {s}", pos=p)
# entradas/salidas
ent("inicio", "spawn", pos="13 0.5 11", rot="0 0.92387953 0 -0.38268343")
ent("salida", "trigger", pos="18.5 1.5 15.5", half="3 3 3", event="ir:claro_completo.dmap@desde_gym")
open(OUT_MAP, "w").write("\n".join(L)); print("green_gym.dmap escrito:", len([l for l in L if l.startswith('entity')]), "entidades")
