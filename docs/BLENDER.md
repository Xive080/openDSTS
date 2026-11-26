# Flujo Blender -> motor (glTF 2.0)

Crate: `crates/gltf` (`Gltf::load(path) -> Scene`, `to_engine_space`). Inspección: `cargo run -p gltf --example gltf_info -- mapa.glb`.

## Exportar
Archivo -> Exportar -> glTF 2.0 (.glb). Opciones:
- Formato: **glTF Binario (.glb)** (o .gltf con .bin; ambos se cargan).
- Transformar: **+Y Up** activado. Metros, 1 unidad = 1 m.
- Malla: **Aplicar modificadores**, Normales activadas, **Tangentes** activadas (si el material usa normal map), Colores de vértice si se usan.
- Material: Exportar materiales; imágenes en **PNG** (JPEG solo para fondos sin alfa). Sin WebP.
- Animación/Skinning: solo si el modelo lo necesita (esqueleto, rotación/traslación/escala).
- Triangulación: el cargador acepta triángulos, tiras y abanicos; Blender exporta triángulos.

## Materiales (Principled BSDF)
Se leen: Base Color (+ textura, sRGB), Metallic, Roughness (textura metal/rugosidad: G/B), Normal (Normal Map), Emission (color + Strength, vía `KHR_materials_emissive_strength`), Alpha (Opaque/Mask/Blend), Backface Culling (desactivado = `double_sided`). Oclusión: textura en canal R de la textura ORM.

## Convención de nombres (mapas)
Los nodos conservan `name` y `extras` (Propiedades personalizadas de Blender; activar "Propiedades personalizadas" al exportar).
- `COL_*`: geometría de colisión (no se dibuja; se usa como malla de colisión).
- `Light_*`: luces; empty o nodo con extras `color` [r,g,b], `intensity` (radiancia a 1 m; el sol ronda 4), `radius` (alcance, m) y opcional `angle` (semiángulo exterior en grados: foco que apunta a -Z del nodo) y `inner`. Ver `render::lights`.
- `Spawn_*`: puntos de aparición; **empties** con extras (`team`, `kind`...). Orientación: eje -Y de Blender (+Z glTF) = frente.
- Otros prefijos propuestos: `Trigger_*`, `Nav_*`. Los prefijos los interpreta el motor, no el cargador.

## Coordenadas
glTF es Y arriba, mano derecha, metros. El cargador devuelve eso tal cual; `to_engine_space(&scene, &AxisConvention{..})` convierte (base de ejes con signos, escala, flip V, transposición de matrices). La convención por defecto es identidad; el eje real del motor está por determinar.

## Límites
- Sin sparse accessors, KHR_texture_transform, morph targets, cámaras ni luces KHR_lights_punctual (usa nodos `Light_*` con extras).
- Solo UV0; CUBICSPLINE se degrada a lineal (sin tangentes); canales `weights` ignorados.
- Si faltan normales se generan suaves. Líneas/puntos se descartan.
- Texturas embebidas o externas PNG/JPEG; hasta 4 influencias de hueso por vértice (JOINTS_0/WEIGHTS_0).

## Verlo en el motor
- Un modelo/mapa glTF suelto: `cargo run --release -p render --example render_gltf -- mapa.glb salida.png [--yaw g --pitch g] [--target x,y,z --dist m]` (PBR, sombras, mips; `--show-col` dibuja los `COL_*`). Código: `render::gltf_scene` (`Renderer::load_gltf`).
  Materiales: color base x factor (sRGB), metal/rugosidad (G/B, lineal), normal (tangentes generadas por UV si faltan), emisivo, alpha Opaque/Mask/Blend. Sin culling (todo a doble cara). Pendiente: oclusión, colores de vértice, KHR_texture_transform, piel/animación en el mapa.
- Un `.dmap`: `render_map mapa.dmap salida.png [--cam yaw,pitch,dist,fov,tx,ty,tz]`. Una entidad `model ruta.glb` (relativa al .dmap) o `game:nombre.geom`. Prop `collide none|col|mesh` (por defecto, en glTF, solo los nodos `COL_*` colisionan). Los nodos `Spawn_*` crean puntos de aparición. Reglas completas en `crates/render/src/map.rs`. Ejemplo: `crates/world/examples/maps/prueba_gltf.dmap` (el glb de prueba sale de `tools/make_gltf.py`).
- Recorrerlo: `app mapa.dmap` (ventana; WASD, ratón, Espacio, Esc, F1 sombras, F2 niebla, F3 cámara libre, F4 bloom, F5 modo noche, F6 luces) o sin ventana: `app mapa.dmap --headless --frames 240 --script "w@0.3-3;space@2-2.1" --screenshot out.png`.
- Ejes: el motor usa los de glTF (Y arriba, mano derecha, metros); no hace falta convertir. Frente del personaje/spawn = +Z glTF (eje -Y de Blender).

## Luces, niebla y postproceso (fase 58)
- `.dmap`: `light point|spot` con `color`, `intensity`, `radius`, `angle` (foco, semiángulo exterior), prop `inner` y prop `dir x y z` (o el eje -Z de la entidad). `fog r g b near far densidad` aplica niebla exponencial uniforme si `densidad > 0`.
- Línea de órdenes (`render_map`, `render_gltf`, `app`): `--night`, `--no-lights`, `--no-tiles`, `--lights N` (prueba de carga), `--lamp x,y,z,int,radio[,r,g,b]`, `--spot ...`, `--no-bloom`, `--bloom x`, `--bloom-threshold x`, `--exposure x`, `--saturation x`, `--contrast x`, `--tint r,g,b`. `app --bench N` imprime ms de GPU.

## Blender headless (probado con Blender 5.3.0, flatpak de usuario)
```
flatpak run --user --filesystem=/home/deck/DSTS-engine org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/make_houses.py -- /home/deck/DSTS-engine/crates/world/examples/models [cabana_pequena cabana_ancha caseta_solar losa_hex tablon]
```
- El script se pasa con ruta ABSOLUTA (dentro del sandbox el cwd es /app/blender). Cada ruta que use debe estar bajo un `--filesystem=...`. `--` separa los argumentos del script (`sys.argv`). Volcado opcional de las texturas: `TEX_DUMP=carpeta` (variable de entorno heredada por flatpak; la carpeta debe estar bajo un `--filesystem`).
- `tools/blender/make_houses.py` genera 5 GLB (4,9 MB en total): `cabana_pequena`, `cabana_ancha`, `caseta_solar`, `losa_hex`, `tablon`. Modelado paramétrico con bmesh (cajas con chaflán, vigas, marcos, arco elíptico, prismas), UV por proyección por cara en metros, y texturas procedurales con numpy (madera, pizarra/teja, chapa ondulada con normal map, celdas solares, chapa de rombos, hormigón) enlazadas a Principled BSDF por nodos Image Texture + Normal Map.
- Mapa de ejemplo que las usa: `crates/world/examples/maps/claro_blender.dmap` (el claro con las cajas proc sustituidas).

### Exportación que funciona (`bpy.ops.export_scene.gltf`)
`export_format='GLB', use_selection=True, export_apply=True, export_yup=True, export_texcoords=True, export_normals=True, export_tangents=True, export_materials='EXPORT', export_image_format='AUTO' (-> PNG sin alfa), export_cameras=False, export_lights=False, export_extras=True`.

### Trampas encontradas
- **Imágenes generadas**: fijar `colorspace_settings.name='Non-Color'` ANTES de `pixels.foreach_set`; si se cambia después (incluso a sRGB) el búfer queda en negro (el GLB sale con texturas de 1 KB negras). Los normal maps deben ser Non-Color (el cargador los lee como `srgb=false`); los de color, sRGB (por defecto).
- **Tangentes**: el exportador avisa "Could not calculate tangents" y no las emite si la malla tiene n-gons (el hexágono): triangular con `bmesh.ops.triangulate` antes de `to_mesh`. El cargador ya funciona sin tangentes (el motor las genera), pero así coinciden con Blender.
- **Ejes**: el exportador con `export_yup=True` convierte Blender (x, y, z) a glTF (x, z, -y). El script modela en coordenadas del motor y convierte con `B(v)=(x,-z,y)`; así X/Y/Z del GLB son exactamente las del modelo (Y arriba, frente de la puerta = +Z, origen en el suelo). No hizo falta `to_engine_space`.
- **Escala**: 1 unidad Blender = 1 m, sin factor. **Doble cara**: `use_backface_culling=False` en el material -> `doubleSided` (el motor dibuja todo a doble cara igualmente). **sRGB**: las texturas de color salen marcadas sRGB y se ven correctas en `render_gltf`.
- `Material.use_nodes` está marcado como obsoleto (se retirará en Blender 6.0); en 5.3 sigue funcionando (aviso inofensivo).
- Peso: PNG 512² con ruido ≈ 150-300 KB cada uno; por eso las texturas de la casa grande suman ~1,9 MB. Bajar a 256² o menos ruido si hace falta.
- Colisión: nodos `COL_*` (cajas) incluidos en cada GLB; el motor no los dibuja.

### Compatibilidad con el cargador y el render (verificado)
`gltf_info` carga los 5 GLB sin cambios en `crates/gltf` (normales, tangentes, UV0, 2 texturas por material). Limitaciones restantes: sin `KHR_texture_transform` (por eso las UV se escriben ya en metros), metal/rugosidad solo como constantes (se podría empaquetar una textura ORM), sin oclusión ni vértice-color en el render, un único UV set. Con `render_gltf` conviene `--no-fog --no-bloom` para ver los colores reales del modelo.

## Mapa completo replicando una foto (tools/blender/make_map.py + photo_ref.py)
```
flatpak run --user --filesystem=/home/deck/DSTS-engine --filesystem=/home/deck/DSTS-textures --filesystem=/home/deck/.claude/uploads \
  org.blender.Blender -b -P /home/deck/DSTS-engine/tools/blender/make_map.py -- [ref=foto.webp out=carpeta dmap=ruta ppm=48 only=terrain|props|forest|dmap]
```
- Genera `claro_terreno.glb` (suelo horneado, agua, pared de roca, rocas d07cliff, `COL_terreno`/`COL_pared`), `claro_casas.glb` (casas, bano, jardineras, `COL_*`) y `claro_bosque.glb` (arboles del juego con LOD + `COL_troncos`) en `/home/deck/DSTS-textures/maps/` (FUERA del repo: llevan texturas del juego y de la foto) y escribe `crates/world/examples/maps/claro_completo.dmap` (referencias relativas; si los GLB estan en otra carpeta, edita la ruta o usa `out=`).
- Calibracion de camara (photo_ref.py): pitch 35 (relacion de ejes de los discos/tapa), fov 35, dist 18 (escala supuesta: 55 px/m; la escala real es indeterminada con una sola foto). Capturas Norte: `render_map ... --size 751x625 --cam 0,35,18,35,0,0,-18.8`; Sur: `--cam 0,35,18,35,0,0,0`.
- Las mascaras de color de la foto (agua, plaza, tierra, arboles) se rectifican al suelo; plaza y huerto se hornean con los pixeles de la foto; las casas salen de esquinas medidas a mano (`MEASURE`); los arboles son discos sobre la mascara de arboles.
- Superposicion: se genero con un script de Blender (mezcla 50 % + bordes) en `/home/deck/.claude/jobs/05277c64/tmp/render/claro_completo_superposicion_{N,S}.png`.
