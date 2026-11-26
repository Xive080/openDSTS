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
- `Light_*`: luces; empty o nodo con extras (`color`, `intensity`, `radius`).
- `Spawn_*`: puntos de aparición; **empties** con extras (`team`, `kind`...). Orientación: eje -Y de Blender (+Z glTF) = frente.
- Otros prefijos propuestos: `Trigger_*`, `Nav_*`. Los prefijos los interpreta el motor, no el cargador.

## Coordenadas
glTF es Y arriba, mano derecha, metros. El cargador devuelve eso tal cual; `to_engine_space(&scene, &AxisConvention{..})` convierte (base de ejes con signos, escala, flip V, transposición de matrices). La convención por defecto es identidad; el eje real del motor está por determinar.

## Límites
- Sin sparse accessors, KHR_texture_transform, morph targets, cámaras ni luces KHR_lights_punctual.
- Solo UV0; CUBICSPLINE se degrada a lineal (sin tangentes); canales `weights` ignorados.
- Si faltan normales se generan suaves. Líneas/puntos se descartan.
- Texturas embebidas o externas PNG/JPEG; hasta 4 influencias de hueso por vértice (JOINTS_0/WEIGHTS_0).
