//! The edits Oberon's Shader Graph editor makes to a graph (adding,
//! removing, linking, renaming, grouping and moving nodes), free of any
//! interface so they're tested on their own.

// Fresh names count up until one is free, which one always is.
#![allow(clippy::maybe_infinite_iter)]

use std::collections::{BTreeMap, BTreeSet};

use crate::shader_graph::{
    inputs, op_named, valid_id, GraphComment, GraphGroup, GraphKind, GraphNode, Input, ShaderGraph,
};

/// Something a link can feed: a node's input or one of the graph's
/// outputs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Socket {
    /// Input `port` of node `node`.
    Port {
        /// The node's id.
        node: String,
        /// The input's name.
        port: String,
    },
    /// The graph's output called this.
    Output(String),
}

impl Socket {
    /// Input `port` of node `node`.
    #[must_use]
    pub fn port(node: &str, port: &str) -> Self {
        Self::Port {
            node: node.to_string(),
            port: port.to_string(),
        }
    }
}

/// A link between nodes as the editor draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The node it comes from.
    pub from: String,
    /// The parts of it taken (`"rgb"`), if not all.
    pub parts: Option<String>,
    /// What it feeds.
    pub to: Socket,
}

/// The node a link names and the parts it takes (`None`: all of it).
#[must_use]
pub fn split_link(link: &str) -> (&str, Option<&str>) {
    match link.split_once('.') {
        Some((id, parts)) => (id.trim(), Some(parts.trim())),
        None => (link.trim(), None),
    }
}

/// `input` with links to `from` pointing at `to` instead (parts kept).
fn relink(input: &mut Input, from: &str, to: &str) {
    if let Input::Link(link) = input {
        let (id, parts) = split_link(link);
        if id == from {
            *link = match parts {
                Some(p) => format!("{to}.{p}"),
                None => to.to_string(),
            };
        }
    }
}

/// Whether `input` links to one of `ids`.
fn links_to(input: &Input, ids: &BTreeSet<&str>) -> bool {
    matches!(input, Input::Link(link) if ids.contains(split_link(link).0))
}

/// The grid the editor snaps nodes to.
pub const GRID: f32 = 20.0;

/// `v` on the editor's grid.
#[must_use]
pub fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

impl ShaderGraph {
    /// `base` made a valid id no node has: `base`, `base_2`, `base_3`…
    #[must_use]
    pub fn unique_id(&self, base: &str) -> String {
        let mut clean: String = base
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .take(56)
            .collect();
        if clean.is_empty() {
            clean = "node".into();
        }
        if self.node(&clean).is_none() {
            return clean;
        }
        (2..)
            .map(|n| format!("{clean}_{n}"))
            .find(|id| self.node(id).is_none())
            .unwrap_or(clean)
    }

    /// Adds a node running `op` at `at` (with a fresh id, and for `param`,
    /// `number` and `input` nodes a starting value); returns its id, or
    /// `None` when there's no such operation.
    pub fn add_node(&mut self, op: &str, at: [f32; 2]) -> Option<String> {
        let op = op_named(op)?;
        let id = self.unique_id(op.name);
        let mut node = GraphNode {
            at,
            ..GraphNode::new(id.clone(), op.name)
        };
        match op.name {
            "param" => {
                let taken: Vec<&str> = self
                    .nodes
                    .iter()
                    .filter(|n| n.op == "param")
                    .map(|n| n.name.as_str())
                    .collect();
                node.name = (1..)
                    .map(|n| {
                        if n == 1 {
                            "Param".to_string()
                        } else {
                            format!("Param {n}")
                        }
                    })
                    .find(|n| !taken.contains(&n.as_str()))
                    .unwrap_or_default();
                node.value = vec![1.0];
            }
            "number" => node.value = vec![1.0],
            "input" => {
                node.name = match self.kind {
                    GraphKind::Material => "uv",
                    GraphKind::Post => "color",
                }
                .into();
            }
            _ => {}
        }
        self.nodes.push(node);
        Some(id)
    }

    /// Removes nodes, the links to them (those inputs go back to their
    /// defaults) and their places in groups.
    pub fn remove_nodes(&mut self, ids: &[String]) {
        let gone: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        self.nodes.retain(|n| !gone.contains(n.id.as_str()));
        for node in &mut self.nodes {
            node.inputs.retain(|_, input| !links_to(input, &gone));
        }
        self.output.retain(|_, input| !links_to(input, &gone));
        for group in &mut self.groups {
            group.nodes.retain(|n| !gone.contains(n.as_str()));
        }
        self.groups.retain(|g| !g.nodes.is_empty());
    }

    /// Renames node `from` to `to`, following its links and groups.
    ///
    /// # Errors
    /// `to` isn't a usable id or another node has it.
    pub fn rename_node(&mut self, from: &str, to: &str) -> Result<(), String> {
        let to = to.trim();
        if from == to {
            return Ok(());
        }
        if !valid_id(to) {
            return Err(format!(
                "\"{to}\" can't be a node's id: use letters, digits and _ (up to 64)"
            ));
        }
        if self.node(to).is_some() {
            return Err(format!("another node is called \"{to}\""));
        }
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == from) else {
            return Err(format!("there's no node \"{from}\""));
        };
        node.id = to.to_string();
        for node in &mut self.nodes {
            for input in node.inputs.values_mut() {
                relink(input, from, to);
            }
        }
        for input in self.output.values_mut() {
            relink(input, from, to);
        }
        for group in &mut self.groups {
            for n in &mut group.nodes {
                if n == from {
                    *n = to.to_string();
                }
            }
        }
        Ok(())
    }

    /// Whether node `node` reads node `on`, directly or through others.
    #[must_use]
    pub fn depends_on(&self, node: &str, on: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut stack = vec![node];
        while let Some(id) = stack.pop() {
            if id == on {
                return true;
            }
            if !seen.insert(id) {
                continue;
            }
            if let Some(n) = self.node(id) {
                for input in n.inputs.values() {
                    if let Input::Link(link) = input {
                        stack.push(split_link(link).0);
                    }
                }
            }
        }
        false
    }

    /// What feeds `to` (`None`: its default).
    #[must_use]
    pub fn input_of(&self, to: &Socket) -> Option<&Input> {
        match to {
            Socket::Port { node, port } => self.node(node)?.inputs.get(port),
            Socket::Output(name) => self.output.get(name),
        }
    }

    /// Sets what feeds `to` (`None`: back to its default).
    pub fn set_input(&mut self, to: &Socket, input: Option<Input>) {
        let map = match to {
            Socket::Port { node, .. } => match self.nodes.iter_mut().find(|n| n.id == *node) {
                Some(n) => &mut n.inputs,
                None => return,
            },
            Socket::Output(_) => &mut self.output,
        };
        let key = match to {
            Socket::Port { port, .. } => port,
            Socket::Output(name) => name,
        };
        match input {
            Some(i) => {
                map.insert(key.clone(), i);
            }
            None => {
                map.remove(key);
            }
        }
    }

    /// Feeds `to` from node `from` (all of it, or parts like `"from.rgb"`).
    ///
    /// # Errors
    /// There's no such node, or the link would make a loop.
    pub fn connect(&mut self, from: &str, to: &Socket) -> Result<(), String> {
        let (id, _) = split_link(from);
        if self.node(id).is_none() {
            return Err(format!("there's no node \"{id}\""));
        }
        if let Socket::Port { node, .. } = to {
            if self.node(node).is_none() {
                return Err(format!("there's no node \"{node}\""));
            }
            if self.depends_on(id, node) {
                return Err(format!(
                    "linking {id} into {node} would make a loop ({id} already reads {node})"
                ));
            }
        }
        self.set_input(to, Some(Input::Link(from.to_string())));
        Ok(())
    }

    /// Every link between nodes and into the outputs.
    #[must_use]
    pub fn links(&self) -> Vec<Link> {
        let mut out = Vec::new();
        let mut push = |input: &Input, to: Socket| {
            if let Input::Link(link) = input {
                let (from, parts) = split_link(link);
                out.push(Link {
                    from: from.to_string(),
                    parts: parts.map(str::to_string),
                    to,
                });
            }
        };
        for node in &self.nodes {
            for (port, input) in &node.inputs {
                push(input, Socket::port(&node.id, port));
            }
        }
        for (name, input) in &self.output {
            push(input, Socket::Output(name.clone()));
        }
        out
    }

    /// Copies nodes `offset` away, links between them following the copies
    /// (links to other nodes stay); returns the copies' ids.
    pub fn duplicate(&mut self, ids: &[String], offset: [f32; 2]) -> Vec<String> {
        let mut renamed: BTreeMap<String, String> = BTreeMap::new();
        let mut copies = Vec::new();
        for id in ids {
            let Some(node) = self.node(id).cloned() else {
                continue;
            };
            let new_id = self.unique_id(&node.id);
            renamed.insert(node.id.clone(), new_id.clone());
            let mut copy = GraphNode {
                id: new_id,
                at: [node.at[0] + offset[0], node.at[1] + offset[1]],
                ..node
            };
            if copy.op == "param" {
                let base = if copy.name.trim().is_empty() {
                    copy.id.clone()
                } else {
                    copy.name.trim().to_string()
                };
                let taken = |name: &str| {
                    self.nodes
                        .iter()
                        .chain(copies.iter())
                        .any(|n| n.op == "param" && n.name == name)
                };
                copy.name = (2..)
                    .map(|n| format!("{base} {n}"))
                    .find(|n| !taken(n))
                    .unwrap_or(base);
            }
            // Placed now so the next copy's id sees it.
            self.nodes.push(copy.clone());
            copies.push(copy);
        }
        let new_ids: Vec<String> = copies.iter().map(|c| c.id.clone()).collect();
        for node in self.nodes.iter_mut().filter(|n| new_ids.contains(&n.id)) {
            for input in node.inputs.values_mut() {
                for (from, to) in &renamed {
                    if let Input::Link(link) = input {
                        if split_link(link).0 == from {
                            relink(input, from, to);
                            break;
                        }
                    }
                }
            }
        }
        new_ids
    }

    /// Changes node `id`'s operation, keeping the inputs the new one has.
    pub fn set_op(&mut self, id: &str, op: &str) {
        let Some(new_op) = op_named(op) else {
            return;
        };
        let kind = self.kind;
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        if node.op == new_op.name {
            return;
        }
        node.op = new_op.name.to_string();
        node.inputs
            .retain(|port, _| new_op.ports.iter().any(|p| p.name == port));
        match new_op.name {
            "param" | "number" if node.value.is_empty() => node.value = vec![1.0],
            "param" | "number" => {}
            "input" => {
                node.value.clear();
                if !inputs(kind).iter().any(|(n, _)| *n == node.name) {
                    node.name = inputs(kind)
                        .first()
                        .map(|(n, _)| (*n).to_string())
                        .unwrap_or_default();
                }
            }
            _ => {
                node.value.clear();
                node.name.clear();
            }
        }
    }

    /// Moves nodes by `delta` (onto the grid).
    pub fn move_nodes(&mut self, ids: &[String], delta: [f32; 2]) {
        for node in self.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
            node.at = [snap(node.at[0] + delta[0]), snap(node.at[1] + delta[1])];
        }
    }

    /// Puts nodes in a new group called `title` (out of any they were in);
    /// returns its index, or `None` with no nodes.
    pub fn group_nodes(&mut self, ids: &[String], title: &str) -> Option<usize> {
        let ids: Vec<String> = ids
            .iter()
            .filter(|id| self.node(id).is_some())
            .cloned()
            .collect();
        if ids.is_empty() {
            return None;
        }
        for group in &mut self.groups {
            group.nodes.retain(|n| !ids.contains(n));
        }
        self.groups.retain(|g| !g.nodes.is_empty());
        self.groups.push(GraphGroup {
            title: title.to_string(),
            nodes: ids,
        });
        Some(self.groups.len() - 1)
    }

    /// Adds a comment at `at`; returns its index.
    pub fn add_comment(&mut self, text: &str, at: [f32; 2]) -> usize {
        self.comments.push(GraphComment {
            text: text.to_string(),
            at,
        });
        self.comments.len() - 1
    }

    /// Where the editor draws the outputs' node: [`Self::output_at`], or
    /// when that's unset, right of the other nodes.
    #[must_use]
    pub fn output_position(&self) -> [f32; 2] {
        #[allow(clippy::float_cmp)]
        if self.output_at != [0.0; 2] || self.nodes.is_empty() {
            return self.output_at;
        }
        let right = self.nodes.iter().map(|n| n.at[0]).fold(f32::MIN, f32::max);
        let top = self.nodes.iter().map(|n| n.at[1]).fold(f32::MAX, f32::min);
        [snap(right + 260.0), snap(top)]
    }

    /// Lays the nodes out in columns, each left of the nodes reading it,
    /// the outputs' node on the right: the editor's Tidy, and a
    /// starting layout for graphs written without places. Each node gets
    /// room for the editor's picture of it. Comments stay where they are.
    pub fn tidy(&mut self) {
        let index: BTreeMap<String, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
        // Who reads each node (by index; `None`: the outputs).
        let mut readers: Vec<Vec<Option<usize>>> = vec![Vec::new(); self.nodes.len()];
        for link in self.links() {
            let Some(&from) = index.get(&link.from) else {
                continue;
            };
            let to = match &link.to {
                Socket::Port { node, .. } => match index.get(node) {
                    Some(&i) => Some(i),
                    None => continue,
                },
                Socket::Output(_) => None,
            };
            readers[from].push(to);
        }
        // Column: 1 + the furthest reader's column (outputs: 0; unread: 1).
        let mut column: Vec<Option<usize>> = vec![None; self.nodes.len()];
        for i in 0..self.nodes.len() {
            depth(i, &readers, &mut column, &mut Vec::new());
        }
        let columns = column.iter().flatten().copied().max().unwrap_or(0);
        let height = tidy_height;
        // Each column top to bottom in the order of where its readers sit.
        let mut placed_y: Vec<f32> = vec![0.0; self.nodes.len()];
        let output_names: Vec<&str> = crate::shader_graph::outputs(self.kind)
            .iter()
            .map(|(n, _)| *n)
            .collect();
        let order_of_output = |link_to: &Option<usize>, ys: &[f32], i: usize| -> f32 {
            if let Some(r) = link_to {
                return ys[*r];
            }
            // The output row it feeds.
            let feeds = self.output.iter().find_map(|(name, input)| match input {
                Input::Link(l) if split_link(l).0 == self.nodes[i].id => {
                    output_names.iter().position(|n| n == name)
                }
                _ => None,
            });
            #[allow(clippy::cast_precision_loss)]
            let row = feeds.unwrap_or(0) as f32;
            row * 20.0
        };
        let gap = 30.0;
        let mut spots: Vec<[f32; 2]> = vec![[0.0; 2]; self.nodes.len()];
        for c in 1..=columns {
            let mut members: Vec<(f32, usize)> = (0..self.nodes.len())
                .filter(|&i| column[i] == Some(c))
                .map(|i| {
                    let keys: Vec<f32> = readers[i]
                        .iter()
                        .map(|r| order_of_output(r, &placed_y, i))
                        .collect();
                    #[allow(clippy::cast_precision_loss)]
                    let key = if keys.is_empty() {
                        f32::MAX
                    } else {
                        keys.iter().sum::<f32>() / keys.len() as f32
                    };
                    (key, i)
                })
                .collect();
            members.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let total: f32 = members
                .iter()
                .map(|(_, i)| height(&self.nodes[*i]) + gap)
                .sum::<f32>()
                - gap;
            let mut y = -total / 2.0;
            #[allow(clippy::cast_precision_loss)]
            let x = -(c as f32) * 260.0;
            for (_, i) in members {
                let h = height(&self.nodes[i]);
                spots[i] = [snap(x), snap(y)];
                placed_y[i] = y + h / 2.0;
                y += h + gap;
            }
        }
        for (n, at) in self.nodes.iter_mut().zip(spots) {
            n.at = at;
        }
        #[allow(clippy::cast_precision_loss)]
        let out_h = 26.0 + crate::shader_graph::outputs(self.kind).len() as f32 * 20.0;
        self.output_at = [0.0, snap(-out_h / 2.0).min(-GRID)];
    }
}

/// A node's column for [`ShaderGraph::tidy`]: one left of its furthest
/// reader (the outputs are column 0; unread nodes go in column 1).
fn depth(
    i: usize,
    readers: &[Vec<Option<usize>>],
    column: &mut [Option<usize>],
    seen: &mut Vec<usize>,
) -> usize {
    if let Some(c) = column[i] {
        return c;
    }
    if seen.contains(&i) {
        return 1; // a loop (the checks report it)
    }
    seen.push(i);
    let c = 1 + readers[i]
        .iter()
        .map(|r| r.map_or(0, |r| depth(r, readers, column, seen)))
        .max()
        .unwrap_or(0);
    seen.pop();
    column[i] = Some(c);
    c
}

/// How tall [`ShaderGraph::tidy`] makes room for a node: the editor's
/// title, input rows and picture.
fn tidy_height(n: &GraphNode) -> f32 {
    let rows = op_named(&n.op).map_or(1, |op| op.ports.len().max(1));
    #[allow(clippy::cast_precision_loss)]
    let rows = rows as f32;
    26.0 + rows * 20.0 + 6.0 + 104.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader_graph::GraphKind;

    fn glow() -> ShaderGraph {
        ShaderGraph::template(GraphKind::Material)
    }

    #[test]
    fn nodes_get_fresh_ids_and_starting_values() {
        let mut g = glow();
        assert_eq!(g.unique_id("rim"), "rim_2");
        assert_eq!(g.unique_id("Edge Glow!"), "edge_glow_");
        assert_eq!(g.unique_id(""), "node");
        let p = g.add_node("param", [10.0, 20.0]).unwrap();
        let q = g.add_node("param", [0.0, 0.0]).unwrap();
        assert_eq!((p.as_str(), q.as_str()), ("param", "param_2"));
        assert_eq!(g.node(&p).unwrap().name, "Param");
        assert_eq!(g.node(&q).unwrap().name, "Param 2");
        assert_eq!(g.node(&p).unwrap().at, [10.0, 20.0]);
        let i = g.add_node("input", [0.0, 0.0]).unwrap();
        assert_eq!(g.node(&i).unwrap().name, "uv");
        assert!(g.add_node("teleport", [0.0, 0.0]).is_none());
        assert!(g.compile("t").is_ok(), "{:?}", g.compile("t").err());
    }

    #[test]
    fn removing_a_node_drops_its_links_and_group_places() {
        let mut g = glow();
        g.group_nodes(&["rim".into(), "glow".into()], "Rim")
            .unwrap();
        g.remove_nodes(&["glow".into()]);
        assert!(g.node("glow").is_none());
        // edge_glow read glow: that input is back to its default.
        assert!(!g.node("edge_glow").unwrap().inputs.contains_key("a"));
        assert_eq!(g.groups[0].nodes, vec!["rim".to_string()]);
        g.remove_nodes(&["rim".into(), "edge_glow".into()]);
        assert_eq!(g.groups.len(), 0);
        assert!(g.output.is_empty(), "the output read edge_glow");
    }

    #[test]
    fn renaming_follows_links_parts_and_groups() {
        let mut g = glow();
        g.nodes
            .iter_mut()
            .find(|n| n.id == "edge_glow")
            .unwrap()
            .inputs
            .insert("a".into(), Input::Link("glow.rgb".into()));
        g.group_nodes(&["glow".into()], "G");
        g.rename_node("glow", "shine").unwrap();
        assert_eq!(
            g.node("edge_glow").unwrap().inputs["a"],
            Input::Link("shine.rgb".into())
        );
        assert_eq!(g.groups[0].nodes, vec!["shine".to_string()]);
        assert!(g
            .rename_node("shine", "rim")
            .unwrap_err()
            .contains("another"));
        assert!(g
            .rename_node("shine", "no way")
            .unwrap_err()
            .contains("letters"));
        assert!(g.compile("t").is_ok());
    }

    #[test]
    fn links_connect_disconnect_and_refuse_loops() {
        let mut g = glow();
        let links = g.links();
        assert!(links
            .iter()
            .any(|l| l.from == "edge_glow" && l.to == Socket::Output("emissive".into())));
        assert!(links
            .iter()
            .any(|l| l.from == "rim" && l.to == Socket::port("edge_glow", "b")));
        // glow reads rim_colour; rim_colour can't read glow.
        let err = g.connect("glow", &Socket::port("glow", "a")).unwrap_err();
        assert!(err.contains("loop"), "{err}");
        assert!(g.connect("edge_glow", &Socket::port("glow", "b")).is_err());
        g.connect("rim", &Socket::Output("alpha".into())).unwrap();
        assert_eq!(
            g.input_of(&Socket::Output("alpha".into())),
            Some(&Input::Link("rim".into()))
        );
        g.set_input(&Socket::Output("alpha".into()), None);
        assert!(g.input_of(&Socket::Output("alpha".into())).is_none());
        g.set_input(&Socket::port("rim", "power"), Some(Input::Number(8.0)));
        assert_eq!(g.node("rim").unwrap().inputs["power"], Input::Number(8.0));
        assert!(g.connect("ghost", &Socket::Output("color".into())).is_err());
    }

    #[test]
    fn duplicates_keep_their_own_links_and_get_new_param_names() {
        let mut g = glow();
        let ids = g.duplicate(&["rim_colour".into(), "glow".into()], [0.0, 300.0]);
        assert_eq!(ids, vec!["rim_colour_2".to_string(), "glow_2".to_string()]);
        let glow2 = g.node("glow_2").unwrap();
        assert_eq!(glow2.inputs["a"], Input::Link("rim_colour_2".into()));
        // A link to a node that wasn't copied stays.
        assert_eq!(glow2.inputs["b"], Input::Link("rim_brightness".into()));
        assert_eq!(glow2.at, [240.0, 360.0]);
        assert_eq!(g.node("rim_colour_2").unwrap().name, "Rim Colour 2");
        assert!(g.compile("t").is_ok(), "{:?}", g.compile("t").err());
    }

    #[test]
    fn changing_an_operation_keeps_matching_inputs() {
        let mut g = glow();
        g.set_op("glow", "add");
        let n = g.node("glow").unwrap();
        assert_eq!((n.op.as_str(), n.inputs.len()), ("add", 2));
        g.set_op("glow", "noise");
        assert!(g.node("glow").unwrap().inputs.is_empty());
        g.set_op("glow", "number");
        assert_eq!(g.node("glow").unwrap().value, vec![1.0]);
        g.set_op("glow", "input");
        assert_eq!(g.node("glow").unwrap().name, "position");
    }

    #[test]
    fn tidying_puts_nodes_left_of_their_readers_without_overlaps() {
        let mut g = glow();
        for n in &mut g.nodes {
            n.at = [0.0; 2];
        }
        g.tidy();
        let at = |id: &str| g.node(id).unwrap().at;
        let out = g.output_position();
        for link in g.links() {
            let to_x = match &link.to {
                Socket::Port { node, .. } => at(node)[0],
                Socket::Output(_) => out[0],
            };
            assert!(at(&link.from)[0] < to_x, "{link:?}");
        }
        for a in &g.nodes {
            for b in &g.nodes {
                if a.id != b.id && (a.at[0] - b.at[0]).abs() < 1e-3 {
                    assert!((a.at[1] - b.at[1]).abs() >= 150.0, "{} {}", a.id, b.id);
                }
            }
        }
        let before = g.clone();
        g.tidy();
        assert_eq!(g, before, "tidy twice: no change");
    }

    #[test]
    fn moving_grouping_comments_and_the_output_place() {
        let mut g = glow();
        g.move_nodes(&["rim".into()], [33.0, -7.0]);
        assert_eq!(g.node("rim").unwrap().at, [40.0, 240.0]);
        assert_eq!(g.output_position(), [740.0, 0.0]);
        g.output_at = [900.0, 100.0];
        assert_eq!(g.output_position(), [900.0, 100.0]);
        assert_eq!(g.group_nodes(&["ghost".into()], "Nothing"), None);
        let i = g
            .group_nodes(&["rim".into(), "glow".into()], "Rim")
            .unwrap();
        let j = g.group_nodes(&["glow".into()], "Glow").unwrap();
        assert_eq!((i, j), (0, 1));
        assert_eq!(g.groups[0].nodes, vec!["rim".to_string()]);
        g.add_comment("The rim glows", [0.0, -100.0]);
        let text = g.to_ron();
        let back = ShaderGraph::parse(&text).unwrap();
        assert_eq!(back, g, "{text}");
        assert!(text.contains("groups:"), "{text}");
        assert!(g.compile("t").is_ok());
    }
}
