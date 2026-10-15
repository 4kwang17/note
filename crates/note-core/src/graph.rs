//! The page graph: live pages as nodes, `[[links]]` and (optionally) parent → sub-page
//! edges, and a force-directed layout to draw it with.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use crate::api::{Id, Page, PageLink};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// A `[[link]]`, in either direction.
    Link,
    /// Parent → sub-page.
    Tree,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphNode {
    pub id: Id,
    /// The page title, or "Untitled".
    pub title: String,
    pub icon: Option<String>,
    /// Edges shown at this node.
    pub degree: usize,
}

/// An edge between two pages, in the direction it was first seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GraphEdge {
    pub source: Id,
    pub target: Id,
    pub kind: EdgeKind,
}

/// The page graph (see [`build_graph`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

/// The graph of the live (not trashed) pages, in page order. Links in both directions
/// collapse into one edge, and so does a link along a tree edge (kept as the link); links
/// to a page itself or to trashed pages are dropped. `tree_edges` adds parent → sub-page
/// edges, `hide_orphans` drops nodes without an edge.
pub fn build_graph(
    pages: &[Page],
    links: &[PageLink],
    tree_edges: bool,
    hide_orphans: bool,
) -> GraphData {
    let mut live: Vec<&Page> = Vec::new();
    let mut index: HashMap<Id, usize> = HashMap::new();
    for p in pages.iter().filter(|p| p.is_live()) {
        match index.get(&p.id) {
            Some(&i) => live[i] = p,
            None => {
                index.insert(p.id, live.len());
                live.push(p);
            }
        }
    }
    let mut seen: HashSet<(Id, Id)> = HashSet::new();
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut add = |source: Id, target: Id, kind: EdgeKind| {
        if source != target
            && index.contains_key(&source)
            && index.contains_key(&target)
            && seen.insert((source.min(target), source.max(target)))
        {
            edges.push(GraphEdge {
                source,
                target,
                kind,
            });
        }
    };
    for l in links {
        add(l.source, l.target, EdgeKind::Link);
    }
    if tree_edges {
        for p in &live {
            if let Some(parent) = p.parent_id {
                add(parent, p.id, EdgeKind::Tree);
            }
        }
    }
    let mut degree: HashMap<Id, usize> = HashMap::new();
    for e in &edges {
        *degree.entry(e.source).or_default() += 1;
        *degree.entry(e.target).or_default() += 1;
    }
    let nodes = live
        .iter()
        .map(|p| GraphNode {
            id: p.id,
            title: p.display_title().to_string(),
            icon: p.icon.clone(),
            degree: degree.get(&p.id).copied().unwrap_or(0),
        })
        .filter(|n| !hide_orphans || n.degree > 0)
        .collect();
    GraphData { nodes, edges }
}

/// The ids directly connected to `id`.
pub fn neighbours(edges: &[GraphEdge], id: Id) -> HashSet<Id> {
    edges
        .iter()
        .filter_map(|e| {
            if e.source == id {
                Some(e.target)
            } else if e.target == id {
                Some(e.source)
            } else {
                None
            }
        })
        .collect()
}

/// The radius a node is drawn with: it grows with the node's degree.
pub fn node_radius(degree: usize) -> f32 {
    radius(degree) as f32
}

fn radius(degree: usize) -> f64 {
    4.0 + (degree as f64).sqrt() * 2.5
}

/// Repulsion between every two nodes (d3 many-body strength).
const CHARGE: f64 = -220.0;
/// Pull of every node toward the origin.
const CENTER_STRENGTH: f64 = 0.05;
/// Room kept around each node's radius.
const COLLIDE_PADDING: f64 = 10.0;
/// Rest length and stiffness of link springs.
const LINK_SPRING: (f64, f64) = (90.0, 0.6);
/// Rest length and stiffness of tree springs.
const TREE_SPRING: (f64, f64) = (60.0, 0.3);
/// Share of its velocity a node keeps each tick (d3 velocity decay 0.4).
const VELOCITY_KEPT: f64 = 0.6;
/// Below this alpha the layout is at rest.
const ALPHA_MIN: f64 = 0.001;
/// 1 − ALPHA_MIN^(1/300): from alpha 1 to rest in 300 ticks.
const ALPHA_DECAY: f64 = 0.022_762_779_044_189_33;
/// The alpha the layout heads for while a node is held.
const DRAG_ALPHA_TARGET: f64 = 0.3;
/// The alpha after the graph changes.
const REHEAT_ALPHA: f64 = 0.5;
/// How far around a neighbour a new node may start.
const SEED_SPREAD: f64 = 30.0;

#[derive(Clone, Debug)]
struct Body {
    id: Id,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    /// Collision radius: drawn radius plus padding.
    radius: f64,
    held: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spring {
    source: usize,
    target: usize,
    length: f64,
    stiffness: f64,
    /// Share of the correction the target takes: more for the less connected end.
    bias: f64,
}

/// d3's linear congruential generator, for deterministic jitter.
#[derive(Clone, Debug)]
struct Lcg(u64);

impl Lcg {
    fn random(&mut self) -> f64 {
        self.0 = (1_664_525 * self.0 + 1_013_904_223) % (1 << 32);
        self.0 as f64 / (1u64 << 32) as f64
    }

    /// A tiny random offset that separates nodes on top of each other.
    fn jiggle(&mut self) -> f64 {
        (self.random() - 0.5) * 1e-6
    }
}

/// A force-directed layout of a [`GraphData`] for a canvas, ticked once per frame. It is
/// d3-force's model with the web app's settings: many-body repulsion, springs along edges
/// (links longer and stiffer than tree edges), a gentle pull to the origin, collision
/// between node circles, velocity decay, and an "alpha" that scales the forces and cools
/// to rest in about 300 ticks. Repulsion and collision compare every two nodes, which is
/// fine below about 1,500 nodes. Deterministic: the same calls give the same positions.
#[derive(Clone, Debug)]
pub struct ForceLayout {
    bodies: Vec<Body>,
    index: HashMap<Id, usize>,
    springs: Vec<Spring>,
    alpha: f64,
    alpha_target: f64,
    rng: Lcg,
}

impl Default for ForceLayout {
    fn default() -> Self {
        ForceLayout {
            bodies: Vec::new(),
            index: HashMap::new(),
            springs: Vec::new(),
            alpha: 1.0,
            alpha_target: 0.0,
            rng: Lcg(1),
        }
    }
}

/// d3's starting spiral (phyllotaxis) for the `i`-th node without a position.
fn spiral(i: usize) -> (f64, f64) {
    let radius = 10.0 * (0.5 + i as f64).sqrt();
    let angle = i as f64 * PI * (3.0 - 5f64.sqrt());
    (radius * angle.cos(), radius * angle.sin())
}

impl ForceLayout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the graph's current nodes and edges. Known nodes keep their positions and
    /// speeds; a new node starts near a neighbour that already has a position, or else on
    /// the spiral around the origin. A changed graph reheats the layout (alpha 1 for the
    /// first graph, at least 0.5 after); the same graph again changes nothing.
    pub fn sync(&mut self, data: &GraphData) {
        let was_empty = self.bodies.is_empty();
        let old = std::mem::take(&mut self.bodies);
        let old_index = std::mem::take(&mut self.index);
        let mut anchors: HashMap<Id, Id> = HashMap::new();
        for e in &data.edges {
            for (node, other) in [(e.source, e.target), (e.target, e.source)] {
                if !old_index.contains_key(&node) && old_index.contains_key(&other) {
                    anchors.entry(node).or_insert(other);
                }
            }
        }
        for (i, n) in data.nodes.iter().enumerate() {
            if self.index.contains_key(&n.id) {
                continue;
            }
            let radius = radius(n.degree) + COLLIDE_PADDING;
            let body = match old_index.get(&n.id) {
                Some(&j) => Body {
                    radius,
                    ..old[j].clone()
                },
                None => {
                    let (x, y) = match anchors.get(&n.id).map(|a| &old[old_index[a]]) {
                        Some(a) => (
                            a.x + (self.rng.random() - 0.5) * SEED_SPREAD,
                            a.y + (self.rng.random() - 0.5) * SEED_SPREAD,
                        ),
                        None => spiral(i),
                    };
                    Body {
                        id: n.id,
                        x,
                        y,
                        vx: 0.0,
                        vy: 0.0,
                        radius,
                        held: None,
                    }
                }
            };
            self.index.insert(n.id, self.bodies.len());
            self.bodies.push(body);
        }

        let ends: Vec<(usize, usize, EdgeKind)> = data
            .edges
            .iter()
            .filter_map(|e| {
                Some((
                    *self.index.get(&e.source)?,
                    *self.index.get(&e.target)?,
                    e.kind,
                ))
            })
            .filter(|(s, t, _)| s != t)
            .collect();
        let mut count = vec![0usize; self.bodies.len()];
        for &(s, t, _) in &ends {
            count[s] += 1;
            count[t] += 1;
        }
        let springs: Vec<Spring> = ends
            .into_iter()
            .map(|(source, target, kind)| {
                let (length, stiffness) = match kind {
                    EdgeKind::Link => LINK_SPRING,
                    EdgeKind::Tree => TREE_SPRING,
                };
                Spring {
                    source,
                    target,
                    length,
                    stiffness,
                    bias: count[source] as f64 / (count[source] + count[target]) as f64,
                }
            })
            .collect();

        let changed = springs != self.springs
            || old.len() != self.bodies.len()
            || old.iter().zip(&self.bodies).any(|(a, b)| a.id != b.id);
        self.springs = springs;
        if changed {
            self.alpha = self.alpha.max(if was_empty { 1.0 } else { REHEAT_ALPHA });
        }
        self.update_target();
    }

    /// One tick. Returns whether the layout is still moving; once at rest further ticks do
    /// nothing until [`sync`](Self::sync), [`reheat`](Self::reheat) or [`pin`](Self::pin).
    pub fn step(&mut self) -> bool {
        if self.bodies.is_empty() || (self.alpha < ALPHA_MIN && self.alpha_target < ALPHA_MIN) {
            return false;
        }
        self.alpha += (self.alpha_target - self.alpha) * ALPHA_DECAY;
        self.repel();
        self.center();
        self.collide();
        self.pull();
        for b in &mut self.bodies {
            if let Some((x, y)) = b.held {
                (b.x, b.y, b.vx, b.vy) = (x, y, 0.0, 0.0);
            } else {
                b.vx *= VELOCITY_KEPT;
                b.vy *= VELOCITY_KEPT;
                b.x += b.vx;
                b.y += b.vy;
            }
        }
        self.alpha >= ALPHA_MIN
    }

    /// Lets the layout settle again (alpha at least 0.5).
    pub fn reheat(&mut self) {
        self.alpha = self.alpha.max(REHEAT_ALPHA);
    }

    /// Holds a node at a position (while it's dragged), or lets it go with `None`. While any
    /// node is held the layout stays warm, so its neighbours follow.
    pub fn pin(&mut self, id: Id, at: Option<(f32, f32)>) {
        let Some(&i) = self.index.get(&id) else {
            return;
        };
        let b = &mut self.bodies[i];
        b.held = at.map(|(x, y)| (f64::from(x), f64::from(y)));
        if let Some((x, y)) = b.held {
            (b.x, b.y, b.vx, b.vy) = (x, y, 0.0, 0.0);
        }
        self.update_target();
    }

    pub fn position(&self, id: Id) -> Option<(f32, f32)> {
        self.index
            .get(&id)
            .map(|&i| (self.bodies[i].x as f32, self.bodies[i].y as f32))
    }

    /// Every node's position, in the graph's node order.
    pub fn positions(&self) -> impl Iterator<Item = (Id, (f32, f32))> + '_ {
        self.bodies.iter().map(|b| (b.id, (b.x as f32, b.y as f32)))
    }

    fn update_target(&mut self) {
        self.alpha_target = if self.bodies.iter().any(|b| b.held.is_some()) {
            DRAG_ALPHA_TARGET
        } else {
            0.0
        };
    }

    /// Many-body repulsion, ∝ 1 / distance (distances under 1 are softened).
    fn repel(&mut self) {
        let strength = CHARGE * self.alpha;
        for i in 0..self.bodies.len() {
            for j in i + 1..self.bodies.len() {
                let mut x = self.bodies[j].x - self.bodies[i].x;
                let mut y = self.bodies[j].y - self.bodies[i].y;
                let mut l = x * x + y * y;
                if x == 0.0 {
                    x = self.rng.jiggle();
                    l += x * x;
                }
                if y == 0.0 {
                    y = self.rng.jiggle();
                    l += y * y;
                }
                if l < 1.0 {
                    l = l.sqrt();
                }
                let w = strength / l;
                self.bodies[i].vx += x * w;
                self.bodies[i].vy += y * w;
                self.bodies[j].vx -= x * w;
                self.bodies[j].vy -= y * w;
            }
        }
    }

    fn center(&mut self) {
        let k = CENTER_STRENGTH * self.alpha;
        for b in &mut self.bodies {
            b.vx -= b.x * k;
            b.vy -= b.y * k;
        }
    }

    /// Pushes overlapping circles apart (where they are heading), the smaller one further.
    fn collide(&mut self) {
        for i in 0..self.bodies.len() {
            let (xi, yi, ri) = (
                self.bodies[i].x + self.bodies[i].vx,
                self.bodies[i].y + self.bodies[i].vy,
                self.bodies[i].radius,
            );
            for j in i + 1..self.bodies.len() {
                let other = &self.bodies[j];
                let r = ri + other.radius;
                let mut x = xi - other.x - other.vx;
                let mut y = yi - other.y - other.vy;
                let mut l = x * x + y * y;
                if l >= r * r {
                    continue;
                }
                let share = other.radius * other.radius / (ri * ri + other.radius * other.radius);
                if x == 0.0 {
                    x = self.rng.jiggle();
                    l += x * x;
                }
                if y == 0.0 {
                    y = self.rng.jiggle();
                    l += y * y;
                }
                let d = l.sqrt();
                let push = (r - d) / d;
                (x, y) = (x * push, y * push);
                self.bodies[i].vx += x * share;
                self.bodies[i].vy += y * share;
                self.bodies[j].vx -= x * (1.0 - share);
                self.bodies[j].vy -= y * (1.0 - share);
            }
        }
    }

    /// Springs pull (or push) the ends of each edge toward its rest length.
    fn pull(&mut self) {
        for s in &self.springs {
            let (a, b) = (&self.bodies[s.source], &self.bodies[s.target]);
            let mut x = b.x + b.vx - a.x - a.vx;
            let mut y = b.y + b.vy - a.y - a.vy;
            if x == 0.0 {
                x = self.rng.jiggle();
            }
            if y == 0.0 {
                y = self.rng.jiggle();
            }
            let l = (x * x + y * y).sqrt();
            let k = (l - s.length) / l * self.alpha * s.stiffness;
            (x, y) = (x * k, y * k);
            self.bodies[s.target].vx -= x * s.bias;
            self.bodies[s.target].vy -= y * s.bias;
            self.bodies[s.source].vx += x * (1.0 - s.bias);
            self.bodies[s.source].vy += y * (1.0 - s.bias);
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use uuid::Uuid;

    use super::*;
    use crate::api::Access;

    fn id(name: char) -> Id {
        Uuid::from_u128(name as u128)
    }

    fn page(name: char, parent: Option<char>, trashed: bool) -> Page {
        let at: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
        Page {
            id: id(name),
            workspace_id: Uuid::nil(),
            parent_id: parent.map(id),
            title: name.to_ascii_uppercase().to_string(),
            icon: None,
            position: name.to_string(),
            created_by: None,
            created_at: at,
            updated_at: at,
            deleted_at: trashed.then_some(at),
            daily_date: None,
            daily_root: false,
            access: Access::Full,
        }
    }

    fn pages() -> Vec<Page> {
        vec![
            page('a', None, false),
            page('b', Some('a'), false),
            page('c', None, false),
            page('d', None, false),
            page('t', None, true),
        ]
    }

    fn link(source: char, target: char) -> PageLink {
        PageLink {
            source: id(source),
            target: id(target),
        }
    }

    fn links() -> Vec<PageLink> {
        // The reverse a ← c collapses into a → c; the trashed target and the self-link are dropped.
        vec![
            link('a', 'c'),
            link('c', 'a'),
            link('c', 't'),
            link('d', 'd'),
        ]
    }

    fn edge(source: char, target: char, kind: EdgeKind) -> GraphEdge {
        GraphEdge {
            source: id(source),
            target: id(target),
            kind,
        }
    }

    #[test]
    fn links_plus_tree_edges_with_degrees() {
        let g = build_graph(&pages(), &links(), true, false);
        assert_eq!(
            g.edges,
            [
                edge('a', 'c', EdgeKind::Link),
                edge('a', 'b', EdgeKind::Tree)
            ]
        );
        let degrees: Vec<(Id, usize)> = g.nodes.iter().map(|n| (n.id, n.degree)).collect();
        assert_eq!(
            degrees,
            [(id('a'), 2), (id('b'), 1), (id('c'), 1), (id('d'), 0)]
        );
        assert_eq!(g.nodes[0].title, "A");
    }

    #[test]
    fn without_tree_edges_and_hiding_orphans() {
        let g = build_graph(&pages(), &links(), false, true);
        assert_eq!(g.edges, [edge('a', 'c', EdgeKind::Link)]);
        assert_eq!(
            g.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            [id('a'), id('c')]
        );
    }

    #[test]
    fn a_link_along_a_tree_edge_is_drawn_once_as_a_link() {
        let g = build_graph(&pages(), &[link('b', 'a')], true, false);
        assert_eq!(g.edges, [edge('b', 'a', EdgeKind::Link)]);
    }

    #[test]
    fn untitled_pages_and_trashed_parents() {
        let mut untitled = page('e', Some('t'), false);
        untitled.title.clear();
        let g = build_graph(&[page('t', None, true), untitled], &[], true, false);
        assert_eq!(
            (g.nodes[0].title.as_str(), g.nodes[0].degree),
            ("Untitled", 0)
        );
        assert!(g.edges.is_empty());
    }

    #[test]
    fn neighbours_in_both_directions() {
        let g = build_graph(&pages(), &links(), true, false);
        assert_eq!(
            neighbours(&g.edges, id('a')),
            HashSet::from([id('b'), id('c')])
        );
        assert_eq!(neighbours(&g.edges, id('b')), HashSet::from([id('a')]));
        assert!(neighbours(&g.edges, id('d')).is_empty());
    }

    /// Nodes 0..n with the given edges (as links).
    fn graph(n: u128, edges: &[(u128, u128)]) -> GraphData {
        let edges: Vec<GraphEdge> = edges
            .iter()
            .map(|&(s, t)| GraphEdge {
                source: Uuid::from_u128(s),
                target: Uuid::from_u128(t),
                kind: EdgeKind::Link,
            })
            .collect();
        let nodes = (0..n)
            .map(|i| {
                let id = Uuid::from_u128(i);
                GraphNode {
                    id,
                    title: i.to_string(),
                    icon: None,
                    degree: edges
                        .iter()
                        .filter(|e| e.source == id || e.target == id)
                        .count(),
                }
            })
            .collect();
        GraphData { nodes, edges }
    }

    fn settle(layout: &mut ForceLayout) -> usize {
        let mut ticks = 0;
        while layout.step() {
            ticks += 1;
            assert!(ticks < 5000, "never settles");
        }
        ticks
    }

    fn at(layout: &ForceLayout, i: u128) -> (f32, f32) {
        layout.position(Uuid::from_u128(i)).unwrap()
    }

    fn distance(layout: &ForceLayout, a: u128, b: u128) -> f32 {
        let ((ax, ay), (bx, by)) = (at(layout, a), at(layout, b));
        (ax - bx).hypot(ay - by)
    }

    const RINGS: [(u128, u128); 10] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (4, 0),
        (5, 6),
        (6, 7),
        (7, 8),
        (8, 9),
        (9, 5),
    ];

    #[test]
    fn layout_settles_in_about_300_ticks_and_then_stays_put() {
        let mut layout = ForceLayout::new();
        assert!(!layout.step());
        layout.sync(&graph(12, &RINGS));
        let ticks = settle(&mut layout);
        assert!((295..=305).contains(&ticks), "{ticks}");
        let before: Vec<_> = layout.positions().collect();
        assert_eq!(before.len(), 12);
        assert!(
            before
                .iter()
                .all(|(_, (x, y))| x.is_finite() && y.is_finite())
        );
        assert!(!layout.step());
        assert_eq!(layout.positions().collect::<Vec<_>>(), before);
    }

    #[test]
    fn connected_nodes_end_closer_than_unconnected_ones() {
        let mut layout = ForceLayout::new();
        layout.sync(&graph(12, &RINGS));
        settle(&mut layout);
        let linked: f32 = RINGS
            .iter()
            .map(|&(a, b)| distance(&layout, a, b))
            .sum::<f32>()
            / RINGS.len() as f32;
        let mut unlinked = Vec::new();
        for a in 0..12 {
            for b in a + 1..12 {
                if !RINGS.contains(&(a, b)) && !RINGS.contains(&(b, a)) {
                    unlinked.push(distance(&layout, a, b));
                }
            }
        }
        let unlinked = unlinked.iter().sum::<f32>() / unlinked.len() as f32;
        assert!(linked < unlinked, "{linked} vs {unlinked}");
        assert!((60.0..140.0).contains(&linked), "{linked}");
        // No two node circles overlap much.
        for a in 0..12 {
            for b in a + 1..12 {
                assert!(distance(&layout, a, b) > 20.0);
            }
        }
    }

    #[test]
    fn a_pinned_node_stays_put_and_the_rest_follows() {
        let mut layout = ForceLayout::new();
        layout.sync(&graph(12, &RINGS));
        settle(&mut layout);
        let gap = |layout: &ForceLayout| (at(layout, 1).0 - 400.0).hypot(at(layout, 1).1 + 300.0);
        let before = gap(&layout);
        layout.pin(Uuid::from_u128(0), Some((400.0, -300.0)));
        assert_eq!(at(&layout, 0), (400.0, -300.0));
        for _ in 0..200 {
            assert!(layout.step(), "held layouts stay warm");
        }
        assert_eq!(at(&layout, 0), (400.0, -300.0));
        assert!(
            gap(&layout) < before / 2.0,
            "the neighbour follows: {before} → {}",
            gap(&layout)
        );
        layout.pin(Uuid::from_u128(0), None);
        settle(&mut layout);
        assert_ne!(at(&layout, 0), (400.0, -300.0));
        layout.pin(Uuid::from_u128(99), Some((0.0, 0.0)));
        assert!(!layout.step());
    }

    #[test]
    fn sync_keeps_known_nodes_and_seeds_new_ones_near_a_neighbour() {
        let mut layout = ForceLayout::new();
        layout.sync(&graph(12, &RINGS));
        settle(&mut layout);
        layout.sync(&graph(12, &RINGS));
        assert!(!layout.step(), "the same graph doesn't reheat");

        let before: Vec<_> = layout.positions().collect();
        let mut grown = RINGS.to_vec();
        grown.push((3, 12));
        layout.sync(&graph(14, &grown));
        assert_eq!(layout.positions().take(12).collect::<Vec<_>>(), before);
        let ((x, y), (nx, ny)) = (at(&layout, 12), at(&layout, 3));
        assert!((x - nx).abs() <= 15.0 && (y - ny).abs() <= 15.0);
        assert!(
            at(&layout, 13).0.hypot(at(&layout, 13).1) < 50.0,
            "a node without neighbours starts on the spiral"
        );
        assert!(layout.step());
        settle(&mut layout);
        assert!(distance(&layout, 3, 12) < 140.0);

        layout.sync(&graph(4, &[(0, 1)]));
        assert_eq!(layout.positions().count(), 4);
        assert_eq!(layout.position(Uuid::from_u128(5)), None);
    }

    #[test]
    fn layout_is_deterministic() {
        let run = || {
            let mut layout = ForceLayout::new();
            layout.sync(&graph(
                30,
                &[(0, 1), (1, 2), (2, 0), (3, 4), (10, 20), (20, 29)],
            ));
            for _ in 0..50 {
                layout.step();
            }
            layout.positions().collect::<Vec<_>>()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn reheat_wakes_a_settled_layout() {
        let mut layout = ForceLayout::new();
        layout.sync(&graph(3, &[(0, 1)]));
        settle(&mut layout);
        layout.reheat();
        let ticks = settle(&mut layout) + 1;
        assert!((200..=300).contains(&ticks), "{ticks}");
    }
}
