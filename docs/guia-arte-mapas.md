# Guia de arte para mapas

Para equipos que crean zonas con arte original y estetica de remaster moderno (PBR, materiales fisicos, luz dinamica; no baja resolucion retro). El motor es agnostico: esta guia solo usa datos sinteticos. Todo lo que sigue esta comprobado contra el codigo (`crates/world`, `crates/render/src/map.rs`, `crates/viewer`, `crates/app`); las cifras de rendimiento se midieron en este equipo (AMD Radeon 890M, Vulkan/RADV, 1280x720, build release).

Complementa a `docs/BLENDER.md` (exportacion desde Blender) y no lo repite entero.

## 1. Escala, unidades y ejes

- 1 unidad = 1 metro. Y arriba, mano derecha (los de glTF). El motor no convierte nada.
- Origen de cada modelo en el suelo (base del objeto en y = 0).
- Camara: yaw 0 mira hacia -Z (la camara se situa en +Z), pitch positivo mira hacia arriba. En `camera yaw pitch dist fov tx ty tz` la camara orbita el objetivo.
- Spawn y personaje: el frente es +Z local; el yaw del spawn sale de `atan2(frente.x, frente.z)` (0 = mira a +Z). Ojo: es lo contrario del yaw 0 de la camara. En Blender el frente es el eje -Y.
- Rotaciones en `.dmap`: `euler x y z` (grados) o `rot x y z w` (cuaternion unitario).
- Referencias humanas para el blockout: puerta 2.0-2.2 m, altura de techo de interior 2.7-3.5 m, escalon 0.15-0.2 m, capsula del jugador radio 0.35 m aprox. (la altura exacta depende del juego; compruebala con `viewer MAPA --player`).

## 2. Formatos de arte

### Modelos
- glTF 2.0: `.glb` o `.gltf` (+`.bin`, +imagenes). Referenciados desde el `.dmap` con ruta relativa al propio `.dmap`.
- Sin: FBX, sparse accessors, KHR_texture_transform, morph targets, camaras ni luces KHR_lights_punctual. Solo UV0. Hasta 4 huesos por vertice. Ver `docs/BLENDER.md` (seccion Limites).
- Triangulos (tiras y abanicos tambien se aceptan). Normales: si faltan se generan suaves; con normal map exporta tangentes (si faltan se generan por UV).
- Nombres con significado dentro del glTF: `COL_*` (colision, no se dibuja), `Light_*` (luz con extras `color`, `intensity`, `radius`, `angle`), `Spawn_*` (spawn; frente +Z).

### Texturas PBR (Principled BSDF / metalico-rugosidad de glTF)
- Color base: PNG o JPEG, sRGB (JPEG solo sin alfa). Sin WebP.
- Metal/rugosidad: textura con rugosidad en G y metal en B, espacio lineal. Oclusion en R de la textura ORM: el cargador la lee del formato pero el render aun no la usa (pendiente segun `BLENDER.md`).
- Normal map: lineal (Non-Color), convencion glTF (Y arriba, OpenGL).
- Emisivo: color + `KHR_materials_emissive_strength`.
- Alpha: Opaque, Mask o Blend. Todo se dibuja a doble cara (no hay culling): los planos de hojas o cristales funcionan, pero los interiores de mallas cerradas cuestan relleno.
- Mips: los genera el motor en CPU al cargar; no hace falta incluirlos.
- Gotcha de Blender: asignar `Non-Color` ANTES de rellenar los pixeles de imagenes generadas (ver `BLENDER.md`).

### Primitivas procedurales (`proc:`) para el blockout
`custom proc:box|roof|arch|cyl|panel` (prop `texture`, prop `args` = dimensiones + `r g b` opcional), `proc:terrain|plateau|pond|path|patch|keepout` y `proc:scatter` (reparte un modelo por un rectangulo con semilla; respeta los `keepout`). Sirven para maquetar sin arte. Aviso: la base de `proc:box` esta en Y en el render y en nav, pero el visor la dibuja centrada (pendiente de unificar), asi que usa glTF para lo que importe medir.

## 3. Formato `.dmap`

Texto, una directiva por linea, `#` comenta. Cabecera obligatoria `dmap 1`. Las lineas sangradas pertenecen a la ultima `entity`. Nombres de entidad sin espacios, unicos. El validador (`World::parse`) da el primer error con numero de linea.

Entorno (todas opcionales):

| Linea | Significado |
|---|---|
| `name NOMBRE` | nombre del mapa |
| `camera yaw pitch dist fov tx ty tz` | camara inicial (vista de edicion/arranque) |
| `sky r g b` | color de fondo |
| `fog r g b near far [densidad]` | niebla lineal; con `densidad > 0` exponencial |
| `sun dx dy dz intensidad [r g b]` | `d` apunta HACIA la luz; el sol ronda 4 de intensidad en HDR |
| `ambient r g b r g b` | hemisferio: cielo y suelo |
| `look expo sat contraste bloom [calidad]` | gradacion por mapa; `calidad` es una mascara (1 SSAO, 2 IBL del cielo, 4 sombras suaves, 8 filmic, 16 follaje; 31 todo) |

Entidades: `entity NOMBRE TIPO [args]` con cuerpo `pos x y z`, `rot x y z w`, `euler x y z`, `scale s` o `scale x y z`, `parent NOMBRE`, `prop CLAVE VALOR`.

| Tipo | Uso |
|---|---|
| `model RUTA` | instancia de un `.glb/.gltf` (relativa al `.dmap`). Se puede instanciar el mismo modelo muchas veces |
| `light point` / `light spot` | `color r g b`, `intensity`, `radius` (alcance), solo spot: `angle` (semiangulo exterior) y `prop inner`, direccion `prop dir x y z` o el eje -Z de la entidad |
| `spawn` | punto de aparicion (frente +Z local) |
| `trigger` | caja: `half hx hy hz` (semiextensiones), `event NOMBRE`; sirve tambien de zona de camara |
| `collider box hx hy hz` / `sphere r` / `mesh ruta` | colision sin dibujo |
| `custom TAG` | `proc:*`, `camera` (posicion reutilizable), `npc`, `emitter`... |

Detalles por instancia (props de `model`):
- `prop collide none|col|mesh`: colision POR INSTANCIA. Por defecto un glTF solo colisiona con sus nodos `COL_*`; `mesh` usa todas las mallas; `none` desactiva. En `proc:*`, `prop collide no`.
- `prop snap ground`: apoya el origen sobre el terreno.
- `anim CLIP [velocidad] [loop|once]`: reproduce una animacion glTF de la entidad (`CLIP` = nombre sin espacios, indice, o `*` la primera; velocidad negativa = al reves). Solo en `model` con archivo glTF; con piel funciona (mallas con esqueleto).
- Una entidad puede tener `parent`; la matriz de mundo compone la cadena.

Reglas que valida el parseo: nombres no vacios ni duplicados, escala distinta de 0, cuaternion unitario, luz con `radius > 0` e `intensity >= 0`, sin ciclos de `parent`, claves de `prop` sin espacios.

## 4. Zonas de camara (props de un trigger)

No hay formato nuevo: se declaran como `prop` de un `trigger`. Al entrar el jugador en la caja se pasa a esa camara con su transicion; al salir, vuelve a la anterior. Con cajas solapadas gana la de mayor `camera_priority` (empate: la primera del mapa).

```
entity vista_sala trigger
  pos 0 1.5 0
  half 3.9 1.5 3.9
  event entrar_sala
  prop camera sala_fija         # nombre de la zona (activa la zona; sin espacios)
  prop camera_mode fixed        # fixed (defecto) | side | iso | third | first | orbit
  prop camera_pos 0 2.7 4.5     # "x y z" o nombre de una entidad `custom camera`
  prop camera_target 0 0.9 -1.5 # "x y z" o entidad; sin el, el frente de la entidad camera
  prop camera_fov 55            # grados, 1..170
  prop camera_blend 0.6         # segundos de transicion (0 = corte; defecto 0.8)
  prop camera_ortho 8           # alto visible en m (solo side/iso)
  prop camera_priority 1        # entero
```

- `fixed` exige `camera_pos` (si no, aviso y la zona se descarta). La camara fija sigue al jugador con la mirada sin perderlo.
- `side`: plano de juego por `camera_target` (o el centro del trigger); la direccion pos->target fija la profundidad; `camera_ortho` la hace ortografica.
- `iso`, `third`, `first`, `orbit`: usan los ajustes del modo; `fov` y `ortho` se aplican.
- Posiciones reutilizables: `entity vista_a custom camera` con `pos`, rotacion y `prop fov`; mira hacia su -Z. Util para colocarlas con el visor.
- Desde eventos: `camera MODO [blend]`, `camera_zone ZONA|off`, `camera_cut`, `camera_look ENT`, `camera_shake`, `camera_fov`, `camera_wait`...
- Se pueden previsualizar con el visor: `viewer MAPA.dmap --cam-zone NOMBRE` (selecciona y enciende la capa `cameras`) o `--cam-view NOMBRE`.

## 5. Eventos `.ev` basicos enlazados a triggers

El `event NOMBRE` de un trigger del `.dmap` es el nombre que escucha `when trigger NOMBRE` en el guion.

```
define flag sala_vista false
event entrada
  when trigger entrar_sala
  if flag sala_vista == false
  set flag sala_vista true
  say "Narrador" "Una sala vacia con un pilar metalico."
  end
```

Otros disparadores: `interact`, `enter` (al entrar en un mapa), `change` (cambia una variable). Comandos: `say`, `choice`, `set`, `add`, `give`, `take [N] else DESTINO`, `wait`, `label`, `goto`, `call`, `end`, y cualquier otra palabra la reenvia al juego. Ejecutar con `app MAPA.dmap --events GUION.ev` (la app necesita `--features events`). El visor edita y valida `.ev` (`viewer GUION.ev`).

## 6. Validar con el visor

Las banderas van DETRAS del fichero.

```
viewer MAPA.dmap --report informe.txt          # valida, escribe el informe y sigue
viewer MAPA.dmap --hide models,fog --show collision,triggers,spawns,cameras
viewer MAPA.dmap --cam-zone sala_fija --player inicio --find-gaps
viewer --help
```

- Capas: models terrain water fog sky light collision lights triggers spawns sound labels props cameras (`--hide` / `--show`, separadas por comas). Pestanas: mundo, datos, entidad, jugador, informe, camaras (`--tab`).
- Informe (`--report`): ERROR / AVISO / INFO, mas la seccion "Zonas de camara". Detecta: modelo con ruta vacia o inexistente, extension inesperada, trigger sin evento (aviso) o con dimension nula (error), collider con dimension nula o `mesh` inexistente, luz sin efecto, mapa sin spawn, colisiones vacias (el jugador atravesaria todo), spawn sin suelo debajo o flotando, avisos de carga del render y avisos de zonas de camara (fixed sin pos, entidad inexistente, zona repetida).
- `--find-gaps [paso]` lanza rayos hacia abajo y marca huecos rodeados de suelo por los que se caeria. `--player NOMBRE|x,y,z` suelta una capsula para probar la colision. `--measure A,B` mide entre entidades.
- Limites conocidos de la validacion: una zona descartada se reporta como "zona desconocida"; `camera_look` con entidad inexistente no lo ve el validador.
- Recarga en caliente: el visor y el validador relee el `.dmap` al guardarlo.

Resultado de la zona de ejemplo: `0 errores, 0 avisos, 0 notas`, 1 zona de camara.

## 7. Presupuestos (medidos en este equipo)

Medicion: `app MAPA.dmap --headless --bench 100` (1280x720; imprime ms de CPU y GPU y el reparto por pasada), y el overlay F3 en la app (o `--overlay` en headless): FPS, ms GPU, ms por pasada (sombras / escena / AO / post), instancias, luces, triangulos y camara. Presupuesto de referencia: 60 fps = 16.7 ms por fotograma.

Cifras reales (GPU mediana, `--bench`, camara de mapa de pruebas):

| Escena | GPU ms | Notas |
|---|---|---|
| Zona de ejemplo (298 tris, 2 luces) | 1.64 | sombras 0.69, escena 0.67, post 0.28 |
| 100 modelos de 2330 tris (233 k tris) | 2.4 | escena 1.42 |
| 400 modelos de 2330 tris (932 k tris) | 4.0 | escena 2.95 |
| 1600 modelos (3.7 M tris, mayoria fuera de camara) | 3.6 | el culling por frustum descarta lo no visible: no es un maximo |
| Zona de ejemplo con `--lights 8 / 32` | 1.61 / 1.62 | |
| Zona de ejemplo con `--lights 128` | 1.94 | +0.3 ms |

Cotas del motor: `MAX_LIGHTS` = 256 luces por fotograma; paleta de huesos 256 por pieza.

Recomendaciones (derivadas de lo medido, con margen para hardware inferior al de pruebas):
- Poligonos visibles por zona: hasta ~500 k tris con holgura; props 500-5 k tris, edificios 20-100 k, un personaje en sala 20-60 k. Usa instancias del mismo glTF.
- Texturas: 1024x1024 para props, 2048x2048 para edificios/terreno; 4096 solo para un hero asset. Memoria aproximada en GPU (RGBA8 con mips, x1.33): 1024 = 5.3 MB, 2048 = 21 MB, 4096 = 85 MB por textura; un material PBR completo (color + normal + metal/rugosidad) es el triple. Agrupa texturas con atlas y comparte materiales. (No se midio memoria de GPU; son calculos.)
- Luces dinamicas: 4-8 cerca de la camara en un interior; el coste medido hasta 128 luces es bajo (0.3 ms), pero cada luz solapada suma relleno. Sol + ambiente para luz base; las luces para acentos. Sin luces que atraviesen paredes: limitalas con `radius`.
- Niebla: barata; sirve para ocultar el borde del mapa.

## 8. Flujo recomendado

1. Blockout: cajas `proc:box` o un glTF primitivo a escala real (metros), origen en el suelo. Define el tamano de la sala y el recorrido.
2. Colision: nodos `COL_*` simples (cajas) en el glTF, o `collider box` en el `.dmap`. No uses la malla de arte como colision (`collide mesh`) salvo que sea ligera. Valida con `viewer MAPA --report ... --show collision --find-gaps --player inicio`.
3. Arte: sustituye el blockout por modelos con texturas PBR; revisa el modelo suelto con `cargo run --release -p render --example render_gltf -- m.glb out.png --show-col`.
4. Luces y entorno: `sun`, `ambient`, `fog`, `look`; luego luces `point/spot`. Prueba `--night`, `--no-lights`, `--exposure` y `look` para ver el rango.
5. Camaras: un trigger por zona con `prop camera*`; ajusta con `viewer MAPA --cam-zone NOMBRE`.
6. Eventos: enlaza triggers con `.ev`; validalo en el visor.
7. Prueba final con la app sin ventana y mira la captura:

```
cargo build --release -p app --features events
target/release/app MAPA.dmap --headless --frames 180 --events GUION.ev \
    --screenshot salida.png --size 1280x720
target/release/app MAPA.dmap --headless --bench 100
```
`--script "w@0.3-3;space@2-2.1"` simula teclas (`tecla@desde-hasta`, segundos) para recorrer la zona antes de la captura; `--overlay` anade el inspector F3 a la captura. El aviso "sin --gamedata" es normal (solo recursos propios del motor).

## 9. Zona de ejemplo minima

Ficheros reales y sinteticos (sin assets de juego):

| Fichero | Contenido |
|---|---|
| `crates/world/examples/maps/zona_ejemplo.dmap` | 1 sala, 1 spawn, 2 luces (punto y foco), 1 trigger con camara fija y evento |
| `crates/world/examples/maps/zona_ejemplo.ev` | evento `entrada` (`when trigger entrar_sala`) con dialogo |
| `crates/world/examples/models/sala_ejemplo.gltf` (un solo fichero, buffer y textura embebidos en base64 porque `*.png` y `*.bin` estan en `.gitignore`) | suelo, 3 paredes y pilar metalico; materiales PBR (baldosa con textura de color, yeso rugoso, metal liso); nodos `COL_*` de colision. Generado por `tools/make_sala_ejemplo.py` |
| `crates/world/tests/zona_ejemplo.rs` | prueba: parseo, ida y vuelta, zona de camara valida, ficheros presentes |

Verificacion (todo OK en este equipo):
```
viewer crates/world/examples/maps/zona_ejemplo.dmap --report informe.txt        # 0 errores, 0 avisos, 1 zona de camara
app crates/world/examples/maps/zona_ejemplo.dmap --headless --frames 180 \
    --events crates/world/examples/maps/zona_ejemplo.ev --screenshot zona.png   # "1 zonas de camara", "[trigger] entrar_sala"
cargo test -p world                                                              # incluye zona_ejemplo
```
La captura muestra la sala desde la camara fija de la zona, con sombras del sol y del foco, baldosas con textura, el pilar metalico y el cuadro de dialogo del evento. Reproduce el modelo con `python3 tools/make_sala_ejemplo.py crates/world/examples/models`.

## 10. Errores frecuentes

- Banderas de CLI delante del fichero: van DETRAS (`viewer MAPA.dmap --report f.txt`).
- Ruta de `model` relativa al directorio del `.dmap`, no al directorio de trabajo; la extension debe ser `.glb`/`.gltf`.
- Modelo sin nodos `COL_*` y sin `prop collide mesh`: el jugador lo atraviesa (el informe avisa "colisiones vacias" si no hay ninguna).
- Escala: modelos en centimetros o con escala 100 de exportacion; exporta en metros (1 u = 1 m). `scale 0` es error.
- Origen del modelo en el centro en vez de en el suelo: aparece enterrado; usa `snap ground` solo con terreno.
- Cuaterniones no unitarios en `rot` (error); usa `euler`.
- Confundir el frente: camara yaw 0 mira a -Z; spawn y personaje miran a +Z.
- Trigger sin `event` (aviso) o con `half` nulo (error); el nombre del `when trigger` en el `.ev` debe coincidir con el `event` del trigger, no con el nombre de la entidad.
- Zona de camara `fixed` sin `camera_pos`; nombres de zona con espacios o repetidos; entidad nombrada en `camera_pos/target` que no existe; el trigger de la zona debe estar en el mapa cargado.
- Normal maps marcados sRGB (se ven mal): deben ser lineales. Texturas JPEG con alfa.
- Spawn flotando o sin suelo debajo: comprueba el informe y `--player`.
- Luces con `radius` enorme: iluminan a traves de paredes y cuestan relleno. Foco: `angle` es el semiangulo, no el cono completo.
- `light` en `.dmap` con `intensity` en unidades de otro motor: aqui es radiancia a 1 m (sol ~4, farol interior ~6 con radio 9 en la zona de ejemplo).
- Esperar que se vea oclusion ambiental en la textura ORM: aun no se usa.
