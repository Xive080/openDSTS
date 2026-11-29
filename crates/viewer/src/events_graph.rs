//! Grafo de eventos: cada evento es un nodo y cada `goto`/`call`/`take ... else`/opción de `choice` hacia otro evento
//! es una arista. La disposición es por capas (sin dependencias de grafos) y determinista:
//!
//! 1. Se descartan las aristas de retroceso (DFS en el orden del guion) para tener un grafo acíclico.
//! 2. Capa de un nodo = camino más largo desde una raíz; las raíces son los eventos sin entrantes.
//! 3. El orden dentro de cada capa se afina con pasadas de baricentro (empates por índice).
//! 4. Cada nodo ocupa su celda de una rejilla `capa x posición`, así que **nunca se solapan**.
//!
//! Se señalan eventos huérfanos (sin `when` ni entrantes), saltos rotos (destino que no existe, dibujado como nodo
//! fantasma) y eventos implicados en bucles sin espera (según el validador). El dibujo usa solo `ui::Ui`
//! (rectángulos y texto): las aristas son segmentos ortogonales.
use events::{Cmd, Issue, Script};
use std::collections::{BTreeMap, BTreeSet};
use ui::{Rect, Ui};

/// Tipo de arista.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind {
    Goto,
    Call,
    Choice,
}

/// Nodo (evento o destino inexistente).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    /// Línea del `event` (0 en un fantasma).
    pub line: usize,
    pub ghost: bool,
    pub orphan: bool,
    pub loops: bool,
    pub layer: usize,
    /// Posición dentro de la capa.
    pub slot: usize,
    /// Resumen de sus disparadores.
    pub whens: String,
    /// Posición fijada a mano (del fichero lateral de disposición); `None` = la de la rejilla automática.
    pub pos: Option<(f32, f32)>,
}

/// Arista dirigida entre índices de nodo.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    pub broken: bool,
    /// Retrocede o se queda en la misma capa (se dibuja rodeando).
    pub back: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub layers: usize,
}

const NODE_W: f32 = 190.0;
const NODE_H: f32 = 64.0;
const GAP_X: f32 = 90.0;
const GAP_Y: f32 = 34.0;

/// Construye el grafo y su disposición.
pub fn build(sc: &Script, issues: &[Issue]) -> Graph {
    let mut g = Graph::default();
    let idx: BTreeMap<&str, usize> = sc.events.iter().enumerate().map(|(i, e)| (e.name.as_str(), i)).collect();
    for e in &sc.events {
        let whens = e.whens.iter().map(|w| format!("{} {}", w.kind.word(), w.name)).collect::<Vec<_>>().join(", ");
        g.nodes.push(Node { name: e.name.clone(), line: e.line, ghost: false, orphan: false, loops: false, layer: 0, slot: 0, whens, pos: None });
    }
    let mut seen: BTreeSet<(usize, usize, EdgeKind)> = BTreeSet::new();
    let mut ghosts: BTreeMap<String, usize> = BTreeMap::new();
    let mut add = |g: &mut Graph, from: usize, target: &str, kind: EdgeKind, own_label: bool| {
        if own_label {
            return;
        }
        let (to, broken) = match idx.get(target) {
            Some(&t) => (t, false),
            None => {
                let n = g.nodes.len();
                let t = *ghosts.entry(target.to_string()).or_insert_with(|| {
                    g.nodes.push(Node { name: target.to_string(), line: 0, ghost: true, orphan: false, loops: false, layer: 0, slot: 0, whens: String::new(), pos: None });
                    n
                });
                (t, true)
            }
        };
        if seen.insert((from, to, kind)) {
            g.edges.push(Edge { from, to, kind, broken, back: false });
        }
    };
    for (i, e) in sc.events.iter().enumerate() {
        // instrucciones alcanzables desde las etiquetas de cada opción de `choice` (hasta un goto/end incondicional)
        let mut via_choice: BTreeSet<usize> = BTreeSet::new();
        for ins in &e.body {
            if let Cmd::Choice { options, .. } = &ins.cmd {
                for (_, lab) in options {
                    let Some(&start) = e.labels.get(lab) else { continue };
                    for (k, x) in e.body.iter().enumerate().skip(start) {
                        via_choice.insert(k);
                        if matches!(x.cmd, Cmd::End { cond: None } | Cmd::Goto { cond: None, .. }) {
                            break;
                        }
                    }
                }
            }
        }
        for (k, ins) in e.body.iter().enumerate() {
            let ck = if via_choice.contains(&k) { EdgeKind::Choice } else { EdgeKind::Goto };
            match &ins.cmd {
                Cmd::Goto { target, .. } => add(&mut g, i, target, ck, e.labels.contains_key(target)),
                Cmd::Take { otherwise: Some(t), .. } => add(&mut g, i, t, ck, e.labels.contains_key(t)),
                Cmd::Call { event, .. } => add(&mut g, i, event, EdgeKind::Call, false),
                _ => {}
            }
        }
    }
    for is in issues.iter().filter(|x| x.msg.contains("bucle sin espera")) {
        if let Some(&i) = idx.get(is.event.as_str()) {
            g.nodes[i].loops = true;
        }
    }
    let has_in: BTreeSet<usize> = g.edges.iter().filter(|e| e.from != e.to).map(|e| e.to).collect();
    for (i, n) in g.nodes.iter_mut().enumerate() {
        n.orphan = !n.ghost && n.whens.is_empty() && !has_in.contains(&i);
    }
    layout(&mut g);
    g
}

/// Capas y posiciones (ver la documentación del módulo).
pub fn layout(g: &mut Graph) {
    let n = g.nodes.len();
    // 1. aristas de retroceso por DFS iterativo en orden de índice
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, e) in g.edges.iter().enumerate() {
        out[e.from].push(k);
    }
    let mut state = vec![0u8; n];
    let mut back: BTreeSet<usize> = BTreeSet::new();
    let has_in: BTreeSet<usize> = g.edges.iter().filter(|e| e.from != e.to).map(|e| e.to).collect();
    let order: Vec<usize> = (0..n).filter(|i| !has_in.contains(i)).chain(0..n).collect();
    for &root in &order {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some(&(v, i)) = stack.last() {
            if i < out[v].len() {
                stack.last_mut().unwrap().1 += 1;
                let k = out[v][i];
                let t = g.edges[k].to;
                if t == v || state[t] == 1 {
                    back.insert(k);
                } else if state[t] == 0 {
                    state[t] = 1;
                    stack.push((t, 0));
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    // 2. capas por camino más largo sobre las aristas directas
    let mut layer = vec![0usize; n];
    for _ in 0..n.max(1) {
        let mut changed = false;
        for (k, e) in g.edges.iter().enumerate() {
            if !back.contains(&k) && layer[e.to] < layer[e.from] + 1 {
                layer[e.to] = layer[e.from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let layers = layer.iter().copied().max().map_or(0, |m| m + 1);
    // 3. orden dentro de capa: índice inicial y pasadas de baricentro
    let mut cols: Vec<Vec<usize>> = vec![Vec::new(); layers];
    for i in 0..n {
        cols[layer[i]].push(i);
    }
    let mut pos = vec![0f32; n];
    let renum = |cols: &Vec<Vec<usize>>, pos: &mut Vec<f32>| {
        for c in cols {
            for (s, &v) in c.iter().enumerate() {
                pos[v] = s as f32;
            }
        }
    };
    renum(&cols, &mut pos);
    for pass in 0..6 {
        let down = pass % 2 == 0;
        let range: Vec<usize> = if down { (1..layers).collect() } else { (0..layers.saturating_sub(1)).rev().collect() };
        for l in range {
            let mut keyed: Vec<(f32, usize)> = cols[l]
                .iter()
                .map(|&v| {
                    let ns: Vec<f32> = g
                        .edges
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| !back.contains(k))
                        .filter_map(|(_, e)| if down && e.to == v { Some(pos[e.from]) } else if !down && e.from == v { Some(pos[e.to]) } else { None })
                        .collect();
                    (if ns.is_empty() { pos[v] } else { ns.iter().sum::<f32>() / ns.len() as f32 }, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
            cols[l] = keyed.into_iter().map(|x| x.1).collect();
            renum(&cols, &mut pos);
        }
    }
    for (l, c) in cols.iter().enumerate() {
        for (s, &v) in c.iter().enumerate() {
            g.nodes[v].layer = l;
            g.nodes[v].slot = s;
        }
    }
    for (k, e) in g.edges.iter_mut().enumerate() {
        e.back = back.contains(&k) || g.nodes[e.to].layer <= g.nodes[e.from].layer;
    }
    g.layers = layers;
}

impl Graph {
    /// Rectángulo del nodo en unidades del grafo.
    pub fn node_rect(&self, i: usize) -> (f32, f32, f32, f32) {
        let n = &self.nodes[i];
        if let Some((x, y)) = n.pos {
            return (x, y, NODE_W, NODE_H);
        }
        (n.layer as f32 * (NODE_W + GAP_X), n.slot as f32 * (NODE_H + GAP_Y), NODE_W, NODE_H)
    }
    /// Extensión total (ancho, alto).
    pub fn extent(&self) -> (f32, f32) {
        let mut max = (NODE_W, NODE_H);
        for i in 0..self.nodes.len() {
            let (x, y, w, h) = self.node_rect(i);
            max = (max.0.max(x + w), max.1.max(y + h + GAP_Y * 0.9));
        }
        max
    }
    /// Esquinas (mínima, máxima) que abarcan todos los nodos, en unidades del grafo.
    pub fn bounds(&self) -> ((f32, f32), (f32, f32)) {
        if self.nodes.is_empty() {
            return ((0.0, 0.0), (NODE_W, NODE_H));
        }
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for i in 0..self.nodes.len() {
            let (x, y, w, h) = self.node_rect(i);
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x + w), hi.1.max(y + h + GAP_Y * 0.9));
        }
        (lo, hi)
    }
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// Vista del grafo: desplazamiento y zoom en unidades de interfaz.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub pan: (f32, f32),
    pub zoom: f32,
}
impl View {
    /// Encaja el grafo entero en `area` (con margen).
    pub fn fit(g: &Graph, area: Rect) -> View {
        let (lo, hi) = g.bounds();
        let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
        let z = ((area.w - 40.0) / w).min((area.h - 40.0) / h).clamp(0.2, 1.4);
        View { pan: (area.x + (area.w - w * z) / 2.0 - lo.0 * z, area.y + (area.h - h * z) / 2.0 - lo.1 * z), zoom: z }
    }
}

/// Qué se resalta al dibujar.
#[derive(Default)]
pub struct Marks<'a> {
    pub selected: Option<usize>,
    /// Índice de la arista seleccionada.
    pub edge: Option<usize>,
    /// Evento en ejecución en el depurador.
    pub running: Option<&'a str>,
    /// Eventos que reaccionan al último disparador.
    pub reacting: &'a [String],
}

/// Rectángulo del «puerto» de salida de un nodo (círculo en su borde derecho): arrastrar desde él crea una arista.
pub fn port_rect(r: Rect) -> Rect {
    let d = (r.h * 0.28).max(8.0);
    Rect::new(r.x + r.w - d * 0.5, r.y + r.h / 2.0 - d / 2.0, d, d)
}

/// Rectángulos de pantalla de todos los nodos para una vista.
pub fn screen_rects(g: &Graph, view: View) -> Vec<Rect> {
    (0..g.nodes.len())
        .map(|i| {
            let (x, y, w, h) = g.node_rect(i);
            Rect::new(view.pan.0 + x * view.zoom, view.pan.1 + y * view.zoom, w * view.zoom, h * view.zoom)
        })
        .collect()
}

/// Los cuatro puntos del camino de la arista `k` (pantalla); la misma geometría la usan el dibujo y la selección por clic.
pub fn edge_points(g: &Graph, rects: &[Rect], k: usize, z: f32) -> [(f32, f32); 4] {
    let e = &g.edges[k];
    let (a, b) = (rects[e.from], rects[e.to]);
    // desplaza las aristas paralelas para que no se tapen
    let off = ((k % 5) as f32 - 2.0) * 3.0 * z;
    if !e.back {
        let p0 = (a.x + a.w, a.y + a.h / 2.0 + off);
        let p1 = (b.x, b.y + b.h / 2.0 + off);
        let mx = p0.0 + (GAP_X * z) * 0.5 + off;
        [p0, (mx, p0.1), (mx, p1.1), p1]
    } else {
        let low = a.y.max(b.y) + a.h + (14.0 + (k % 4) as f32 * 5.0) * z;
        let p0 = (a.x + a.w / 2.0 + off, a.y + a.h);
        let p1 = (b.x + b.w / 2.0 + off, b.y + b.h);
        [p0, (p0.0, low), (p1.0, low), p1]
    }
}

/// Arista más cercana al punto `m` (pantalla) a menos de `tol`, si la hay.
pub fn hit_edge(g: &Graph, view: View, m: (f32, f32), tol: f32) -> Option<usize> {
    let rects = screen_rects(g, view);
    let mut best: Option<(f32, usize)> = None;
    for (k, e) in g.edges.iter().enumerate() {
        if e.from == e.to {
            continue;
        }
        let pts = edge_points(g, &rects, k, view.zoom);
        for w in pts.windows(2) {
            let (x0, x1) = (w[0].0.min(w[1].0), w[0].0.max(w[1].0));
            let (y0, y1) = (w[0].1.min(w[1].1), w[0].1.max(w[1].1));
            let dx = (x0 - m.0).max(0.0).max(m.0 - x1);
            let dy = (y0 - m.1).max(0.0).max(m.1 - y1);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= tol && best.map_or(true, |b| d < b.0) {
                best = Some((d, k));
            }
        }
    }
    best.map(|b| b.1)
}

pub fn seg(ui: &mut Ui, a: (f32, f32), b: (f32, f32), t: f32, c: [f32; 4]) {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    ui.fill_rect(Rect::new(x0 - t / 2.0, y0 - t / 2.0, (x1 - x0) + t, (y1 - y0) + t), c);
}

fn edge_color(e: &Edge) -> [f32; 4] {
    if e.broken {
        return [1.0, 0.3, 0.3, 1.0];
    }
    match e.kind {
        EdgeKind::Goto => [0.55, 0.75, 1.0, 0.95],
        EdgeKind::Call => [0.5, 0.9, 0.55, 0.95],
        EdgeKind::Choice => [1.0, 0.8, 0.4, 0.95],
    }
}

/// Dibuja el grafo en `area` (recortando los nodos que quedan fuera) y devuelve los rectángulos de pantalla de los nodos.
pub fn draw(ui: &mut Ui, g: &Graph, view: View, area: Rect, marks: &Marks) -> Vec<Rect> {
    let z = view.zoom;
    let map = |x: f32, y: f32| (view.pan.0 + x * z, view.pan.1 + y * z);
    let rects: Vec<Rect> = (0..g.nodes.len())
        .map(|i| {
            let (x, y, w, h) = g.node_rect(i);
            let (sx, sy) = map(x, y);
            Rect::new(sx, sy, w * z, h * z)
        })
        .collect();
    let inside = |p: (f32, f32)| area.contains(p.0, p.1);
    let th = (2.0 * z.max(0.6)).max(1.5);
    // aristas
    for (k, e) in g.edges.iter().enumerate() {
        if e.from == e.to {
            continue;
        }
        let mut c = edge_color(e);
        let sel = marks.edge == Some(k);
        let t = if sel { th * 2.2 } else { th };
        if sel {
            c = [1.0, 1.0, 1.0, 1.0];
        }
        let pts = edge_points(g, &rects, k, z);
        if !e.back {
            for w in pts.windows(2) {
                if inside(w[0]) || inside(w[1]) {
                    seg(ui, w[0], w[1], t, c);
                }
            }
            let p1 = pts[3];
            ui.fill_rect(Rect::new(p1.0 - 8.0 * z.max(0.7), p1.1 - 4.0 * z.max(0.7), 8.0 * z.max(0.7), 8.0 * z.max(0.7)), c);
        } else {
            let cc = if sel { c } else { [c[0], c[1], c[2], 0.6] };
            for w in pts.windows(2) {
                seg(ui, w[0], w[1], t, cc);
            }
            let p1 = pts[3];
            ui.fill_rect(Rect::new(p1.0 - 4.0 * z.max(0.7), p1.1, 8.0 * z.max(0.7), 8.0 * z.max(0.7)), c);
        }
    }
    // nodos
    let mut st = ui.text_style();
    for (i, n) in g.nodes.iter().enumerate() {
        let r = rects[i];
        if r.x + r.w < area.x || r.y + r.h < area.y || r.x > area.x + area.w || r.y > area.y + area.h {
            continue;
        }
        let running = marks.running == Some(n.name.as_str());
        let reacting = marks.reacting.iter().any(|x| *x == n.name);
        let (fill, border) = if n.ghost {
            ([0.35, 0.08, 0.08, 1.0], [1.0, 0.3, 0.3, 1.0])
        } else if n.loops {
            ([0.34, 0.16, 0.04, 1.0], [1.0, 0.6, 0.15, 1.0])
        } else if n.orphan {
            ([0.2, 0.2, 0.08, 1.0], [0.9, 0.85, 0.3, 1.0])
        } else {
            ([0.13, 0.17, 0.24, 1.0], [0.35, 0.45, 0.6, 1.0])
        };
        let (bw, border) = if running { (3.0, [0.4, 1.0, 0.5, 1.0]) } else if marks.selected == Some(i) { (3.0, [1.0, 1.0, 1.0, 1.0]) } else if reacting { (3.0, [0.4, 0.8, 1.0, 1.0]) } else { (1.5, border) };
        ui.rounded_rect(r, 8.0 * z, fill, bw, border);
        if r.w > 60.0 {
            st.size = (17.0 * z).max(9.0);
            st.color = [1.0, 1.0, 1.0, 1.0];
            let fit = |t: &str, size: f32| -> String {
                let max = (((r.w - 14.0 * z) / (size * 0.74)).floor() as usize).max(3);
                if t.chars().count() <= max { t.to_string() } else { t.chars().take(max - 1).collect::<String>() + "~" }
            };
            ui.text(r.x + 8.0 * z, r.y + 6.0 * z, &fit(&n.name, st.size), &st, None);
            st.size = (13.0 * z).max(8.0);
            st.color = [0.7, 0.75, 0.85, 1.0];
            let tag = if n.ghost { "(no existe)".to_string() } else if n.loops { "bucle sin espera".to_string() } else if n.orphan { "huerfano".to_string() } else { n.whens.clone() };
            ui.text(r.x + 8.0 * z, r.y + 32.0 * z, &fit(&tag, st.size), &st, None);
        }
        if !n.ghost {
            let pr = port_rect(r);
            ui.rounded_rect(pr, pr.w / 2.0, [0.25, 0.5, 0.85, 1.0], 1.0, [1.0, 1.0, 1.0, 0.8]);
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;
    use events::{validate, ValidateOpts};

    const SRC: &str = "define var x 0\nevent inicio\n  when enter m\n  say \"a\" \"b\"\n  call medio\n  goto fin if x == 1\n  goto roto\nevent medio\n  say \"\" \"m\"\n  choice \"?\" a=a b=b\n  label a\n  goto fin\n  label b\n  goto inicio\nevent fin\n  say \"\" \"f\"\nevent solo\n  say \"\" \"z\"\nevent espera\n  when trigger t\n  label q\n  goto q\n";

    fn g() -> Graph {
        let sc = Script::parse(SRC).unwrap();
        build(&sc, &validate(&sc, &ValidateOpts::default()))
    }
    fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn nodos_aristas_y_marcas() {
        let g = g();
        let name = |i: usize| g.nodes[i].name.as_str();
        assert!(g.edges.iter().any(|e| name(e.from) == "inicio" && name(e.to) == "medio" && e.kind == EdgeKind::Call));
        assert!(g.edges.iter().any(|e| name(e.from) == "inicio" && name(e.to) == "fin" && e.kind == EdgeKind::Goto));
        assert!(g.edges.iter().any(|e| name(e.from) == "medio" && name(e.to) == "fin" && e.kind == EdgeKind::Choice));
        let roto = g.edges.iter().find(|e| e.broken).unwrap();
        assert_eq!(name(roto.to), "roto");
        assert!(g.nodes[roto.to].ghost);
        let n = |s: &str| &g.nodes[g.index_of(s).unwrap()];
        assert!(n("solo").orphan, "sin when ni entrantes");
        assert!(!n("inicio").orphan && !n("medio").orphan && !n("fin").orphan);
        assert!(n("espera").loops, "bucle sin espera");
        // el retroceso medio -> inicio se dibuja rodeando
        assert!(g.edges.iter().any(|e| name(e.from) == "medio" && name(e.to) == "inicio" && e.back));
        assert!(n("inicio").layer < n("medio").layer && n("medio").layer < n("fin").layer);
    }
    #[test]
    fn sin_solapes_y_determinista() {
        let g1 = g();
        let g2 = g();
        assert_eq!(g1, g2);
        for i in 0..g1.nodes.len() {
            for j in i + 1..g1.nodes.len() {
                assert!(!overlap(g1.node_rect(i), g1.node_rect(j)), "{} solapa con {}", g1.nodes[i].name, g1.nodes[j].name);
            }
        }
    }
    #[test]
    fn guion_grande_sin_solapes() {
        let mut s = String::new();
        for i in 0..40 {
            s += &format!("event e{i}\n  when trigger t{i}\n  call e{}\n  goto e{} if 1 == 1\n  say \"\" \"x\"\n", (i * 7 + 3) % 40, (i * 3 + 1) % 40);
        }
        let sc = Script::parse(&s).unwrap();
        let g = build(&sc, &[]);
        assert_eq!(g.nodes.len(), 40);
        for i in 0..g.nodes.len() {
            for j in i + 1..g.nodes.len() {
                assert!(!overlap(g.node_rect(i), g.node_rect(j)));
            }
        }
        assert_eq!(g, build(&sc, &[]));
    }
}
