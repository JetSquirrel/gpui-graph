use gpui::{Hsla, SharedString};

/// A vertex in the graph. Build with [`Node::new`] and the builder methods.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Node {
    /// Unique id; edges refer to nodes by this.
    pub id: SharedString,
    /// Text drawn under the node.
    pub label: SharedString,
    /// Vertex type (e.g. `Person`). Nodes of one category share a palette color.
    pub category: SharedString,
    /// Arbitrary key/value pairs, carried along for the host app (details panels, tooltips).
    pub properties: Vec<(SharedString, SharedString)>,
    /// Community / cluster id, typically computed by the database (Louvain,
    /// label propagation, ...). Members are drawn together, outlined by a hull,
    /// and can be collapsed into one node.
    pub group: Option<SharedString>,
    /// Overrides the category / group color.
    pub color: Option<Hsla>,
    /// Overrides [`NodeSizing`](crate::NodeSizing) with a fixed radius, in world units.
    pub size: Option<f32>,
    /// Paint with a transparent fill; the border takes the node colour.
    pub hollow: bool,
    /// Paint the border as circumferential dash segments.
    pub border_dashed: bool,
    /// Paint a second concentric border outside the node (bridge emphasis).
    pub ring: bool,
    /// Paint the forward tick on the node's ring at angle -90 degrees.
    pub tick: bool,
    /// Paint a filled dot in the node centre (shortlist marker).
    pub centre_dot: bool,
    /// Paint a small bookmark triangle at the upper-right rim.
    pub corner_mark: bool,
}

impl Node {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        category: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            category: category.into(),
            properties: Vec::new(),
            group: None,
            color: None,
            size: None,
            hollow: false,
            border_dashed: false,
            ring: false,
            tick: false,
            centre_dot: false,
            corner_mark: false,
        }
    }

    pub fn property(
        mut self,
        key: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        self.properties.push((key.into(), value.into()));
        self
    }

    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    pub fn size(mut self, radius: f32) -> Self {
        self.size = Some(radius);
        self
    }

    /// Paint with a transparent fill, the border in the node colour.
    pub fn hollow(mut self, hollow: bool) -> Self {
        self.hollow = hollow;
        self
    }

    /// Paint the border as circumferential dash segments.
    pub fn border_dashed(mut self, dashed: bool) -> Self {
        self.border_dashed = dashed;
        self
    }

    /// Paint a second concentric border outside the node.
    pub fn ring(mut self, ring: bool) -> Self {
        self.ring = ring;
        self
    }

    /// Paint the forward tick on the node's ring at angle -90 degrees.
    pub fn tick(mut self, tick: bool) -> Self {
        self.tick = tick;
        self
    }

    /// Paint a filled dot in the node centre.
    pub fn centre_dot(mut self, dot: bool) -> Self {
        self.centre_dot = dot;
        self
    }

    /// Paint a bookmark triangle at the node's upper-right rim.
    pub fn corner_mark(mut self, mark: bool) -> Self {
        self.corner_mark = mark;
        self
    }
}

/// A directed relationship between two nodes. Parallel edges and self-loops are allowed.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Edge {
    pub source: SharedString,
    pub target: SharedString,
    /// Relationship type (e.g. `ACTED_IN`), drawn at the midpoint.
    pub label: SharedString,
    pub properties: Vec<(SharedString, SharedString)>,
}

impl Edge {
    pub fn new(
        source: impl Into<SharedString>,
        target: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            source: source.into(),
            target: target.into(),
            label: label.into(),
            properties: Vec::new(),
        }
    }

    pub fn property(
        mut self,
        key: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        self.properties.push((key.into(), value.into()));
        self
    }
}

/// A batch of nodes and edges, as returned by a query.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct GraphData {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl GraphData {
    pub fn new(nodes: Vec<Node>, edges: Vec<Edge>) -> Self {
        Self { nodes, edges }
    }
}
