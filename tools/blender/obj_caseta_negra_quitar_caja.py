"""Regenera claro_casas.glb SIN la caja negra casa1 (y su COL_casa1), que sustituye obj_caseta_negra.py. Salida: maps/claro_casas_sin_caseta.glb (no pisa claro_casas.glb).
  flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude --filesystem=/home/deck/.claude/uploads org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/obj_caseta_negra_quitar_caja.py"""
import sys, runpy, os
sys.argv = ["x", "--", "out=/home/deck/DSTS-textures/maps", "only=props"]
mm = runpy.run_path("/home/deck/DSTS-engine/tools/blender/make_map.py", run_name="mm")
Bld = mm["Bld"]
orig = Bld.box
def box(self, c, size, yaw=0.0, mats=None, tilt=0.0, up=0.0):
    if self.name == "COL_casa1":
        return
    if self.name == "casas" and abs(size[1] - 2.198) < 0.01 and abs(size[0] - 1.70) < 0.02:
        return
    return orig(self, c, size, yaw, mats, tilt, up)
Bld.box = box
mm["init_world"]()
mm["build_props"](None)
mm["export"](mm["COL_P"], "claro_casas_sin_caseta.glb")
