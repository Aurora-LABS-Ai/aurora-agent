//! Diagrams: columns of nodes, the links between them, and tracing a path.

use std::collections::HashSet;

use super::expr::Call;
use super::model::{Column, DiagramNode, Edge, NodeAt, PartKind};
use super::reader::Reader;
use crate::text::{read_tone, split_tone, Tone};

const MAX_COLUMNS: usize = 6;
const MAX_NODES: usize = 8;

struct Link {
    target: String,
    label: Option<String>,
    tone: Option<Tone>,
}

/// `"Target -> label [tone]"`, `"Target | label"` or `"Target"`.
fn link(raw: &str) -> Link {
    let (stripped, tone) = split_tone(raw);
    let (target, label) = stripped
        .split_once("->")
        .or_else(|| stripped.split_once('|'))
        .unwrap_or((stripped, ""));
    let label = label.trim();
    Link {
        target: target.trim().to_string(),
        label: (!label.is_empty()).then(|| label.to_string()),
        tone,
    }
}

/// A node's name as a link spells it: no backticks, any case, single spaces.
fn name(text: &str) -> String {
    text.replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

enum Found {
    One(NodeAt),
    Several,
    None,
}

fn find(columns: &[Column], target: &str, from: usize) -> Found {
    let wanted = name(target);
    if wanted.is_empty() {
        return Found::None;
    }
    // The next column first, then the nearest, a column ahead before one back.
    let mut order: Vec<usize> = (0..columns.len()).collect();
    order.sort_by_key(|&c| {
        if c == from + 1 {
            -1
        } else {
            (c.abs_diff(from) * 2) as isize + isize::from(c < from)
        }
    });
    for c in order {
        if let Some(n) = columns[c].nodes.iter().position(|n| name(&n.title) == wanted) {
            return Found::One((c, n));
        }
    }
    // Half of a title such as "OtaInstaller / FileReceiver".
    let mut partial = Vec::new();
    for (c, column) in columns.iter().enumerate() {
        for (n, node) in column.nodes.iter().enumerate() {
            let title = name(&node.title);
            let pieces: Vec<&str> = title
                .split(['/', ',', '(', ')'])
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .collect();
            if pieces.len() > 1 && pieces.contains(&wanted.as_str()) {
                partial.push((c, n));
            }
        }
    }
    match partial.as_slice() {
        [only] => Found::One(*only),
        [] => Found::None,
        _ => Found::Several,
    }
}

// An explicit file path can be an endpoint without its own Node. Keep it
// separate from declared nodes: a later link to "bank" must not resolve to
// an inferred "output/bank". No filesystem lookup or link activation.
fn path_endpoint(paths: &mut Vec<DiagramNode>, target: &str) -> Option<usize> {
    let path = target.trim_matches('`');
    if !path.contains(['/', '\\']) || path.contains("://") || path.contains(char::is_whitespace) {
        return None;
    }
    if path.split(['/', '\\']).filter(|s| !s.is_empty()).count() < 2 {
        return None;
    }
    if let Some(index) = paths.iter().position(|node| node.title == path) {
        return Some(index);
    }
    if paths.len() >= MAX_NODES {
        return None;
    }
    paths.push(DiagramNode { title: path.to_string(), caption: None, tone: None, badge: None });
    Some(paths.len() - 1)
}

pub(super) fn diagram(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, _) = reader.titled(&call.args);
    let mut columns: Vec<Column> = Vec::new();
    let mut links: Vec<Vec<Option<Vec<Link>>>> = Vec::new();
    for column in reader.calls(list, "Column", key) {
        if columns.len() >= MAX_COLUMNS {
            reader.problem(format!("{key} — more than {MAX_COLUMNS} columns"));
            break;
        }
        let (label, node_list, _) = reader.titled(&column.args);
        let mut nodes = Vec::new();
        let mut node_links = Vec::new();
        for node in reader.calls(node_list, "Node", key) {
            let Some(raw_title) = reader.words(node.args.first()) else {
                reader.problem(format!(
                    "{key} — a node is Node(\"Title\", \"Optional caption\")"
                ));
                continue;
            };
            if nodes.len() >= MAX_NODES {
                reader.problem(format!(
                    "{key} — more than {MAX_NODES} nodes in \"{label}\""
                ));
                break;
            }
            let (node_title, title_tone) = split_tone(&raw_title);
            let second = node.args.get(1);
            let second_is_list = reader.list(second).is_some();
            let caption = if second_is_list {
                None
            } else {
                reader.words(second)
            };
            let link_list = node.kw(&["to", "links"]).or_else(|| {
                if second_is_list {
                    second
                } else {
                    node.args.get(2)
                }
            });
            let to = reader.list(link_list);
            let tone = read_tone(&reader.raw(node.kw(&["tone"])).unwrap_or_default());
            let badge = reader.words(node.kw(&["badge"]));
            nodes.push(DiagramNode {
                title: node_title.to_string(),
                caption,
                tone: tone.or(title_tone),
                badge,
            });
            node_links.push(to.map(|to| {
                to.iter()
                    .filter_map(|t| reader.words(Some(t)))
                    .map(|t| link(&t))
                    .collect()
            }));
        }
        if !nodes.is_empty() {
            columns.push(Column { label, nodes });
            links.push(node_links);
        }
    }
    if columns.is_empty() {
        return None;
    }

    let mut paths = Vec::new();
    let mut edges = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |from: NodeAt, to: NodeAt, label: Option<String>, tone: Option<Tone>| {
        if from != to && seen.insert((from, to)) {
            edges.push(Edge {
                from,
                to,
                label,
                tone,
            });
        }
    };
    // With no link named anywhere, each column feeds the next.
    let named = links.iter().flatten().any(Option::is_some);
    for (c, column) in columns.iter().enumerate() {
        for (n, node) in column.nodes.iter().enumerate() {
            if !named {
                let next = columns.get(c + 1).map_or(0, |next| next.nodes.len());
                for m in 0..next {
                    add((c, n), (c + 1, m), None, None);
                }
                continue;
            }
            for link in links[c][n].iter().flatten() {
                let (title, target) = (&node.title, &link.target);
                let found = match find(&columns, target, c) {
                    Found::None if columns.len() < MAX_COLUMNS => path_endpoint(&mut paths, target)
                        .map_or(Found::None, |n| Found::One((columns.len(), n))),
                    other => other,
                };
                match found {
                    Found::Several => reader.problem(format!("{key} — \"{title}\" links to \"{target}\", which names more than one node")),
                    Found::None => reader.problem(format!("{key} — \"{title}\" links to \"{target}\", which is not a node in this diagram")),
                    Found::One(to) => add((c, n), to, link.label.clone(), link.tone),
                }
            }
        }
    }
    if !paths.is_empty() {
        columns.push(Column { label: "Referenced paths".into(), nodes: paths });
    }
    let subtitle = reader.words(call.kw(&["subtitle"]));
    Some(PartKind::Diagram {
        title,
        subtitle,
        columns,
        edges,
    })
}

/// Every node and edge upstream and downstream of `start`: what a diagram
/// lights when the reader picks a node.
pub fn trace(start: NodeAt, edges: &[Edge]) -> (HashSet<NodeAt>, HashSet<usize>) {
    let mut nodes = HashSet::from([start]);
    let mut lit = HashSet::new();
    for forward in [true, false] {
        let mut frontier = HashSet::from([start]);
        while !frontier.is_empty() {
            let mut next = HashSet::new();
            for (i, edge) in edges.iter().enumerate() {
                let (from, to) = if forward {
                    (edge.from, edge.to)
                } else {
                    (edge.to, edge.from)
                };
                if frontier.contains(&from) && !lit.contains(&i) {
                    lit.insert(i);
                    nodes.insert(to);
                    next.insert(to);
                }
            }
            frontier = next;
        }
    }
    (nodes, lit)
}
