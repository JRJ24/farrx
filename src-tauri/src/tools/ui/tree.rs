//! The compact control tree `ui_inspect` returns: traversal caps and text rendering.
//! Generic over the node type so the caps are tested without Windows.

pub const MAX_DEPTH: usize = 8;
pub const MAX_NODES: usize = 300;
const MAX_VALUE_CHARS: usize = 120;
const MAX_NAME_CHARS: usize = 100;

/// What the model sees of a control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub ref_id: String,
    pub depth: usize,
    pub control_type: String,
    pub name: String,
    pub automation_id: String,
    pub enabled: bool,
    /// Text value; always `None` for password fields.
    pub value: Option<String>,
    pub password: bool,
    /// left, top, right, bottom in screen pixels.
    pub rect: [i32; 4],
}

pub struct Walked<T> {
    /// Pre-order (parent before children) with each node's depth.
    pub items: Vec<(usize, T)>,
    /// True when the depth or node cap cut the tree.
    pub truncated: bool,
}

/// Pre-order walk from `root` (depth 0) keeping at most `max_nodes` nodes and `max_depth` levels.
/// `children` lists a node's children; `cancelled` is polled between nodes (S12).
pub fn walk<T>(
    root: T,
    children: &mut dyn FnMut(&T) -> Vec<T>,
    max_depth: usize,
    max_nodes: usize,
    cancelled: &dyn Fn() -> bool,
) -> Walked<T> {
    let mut items: Vec<(usize, T)> = Vec::new();
    let mut truncated = false;
    // Stack of (depth, node); children are pushed reversed so the first child pops first.
    let mut stack: Vec<(usize, T)> = vec![(0, root)];
    while let Some((depth, node)) = stack.pop() {
        if cancelled() {
            truncated = true;
            break;
        }
        if items.len() >= max_nodes {
            truncated = true;
            break;
        }
        let kids = children(&node);
        items.push((depth, node));
        if kids.is_empty() {
            continue;
        }
        if depth >= max_depth {
            truncated = true;
            continue;
        }
        for k in kids.into_iter().rev() {
            stack.push((depth + 1, k));
        }
    }
    Walked { items, truncated }
}

fn one_line(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

/// One line per control: `[ref] Tipo «nombre» id=… (deshabilitado) valor=«…» rect=x,y,w,h`.
pub fn render(app: &str, title: &str, nodes: &[Node], truncated: bool) -> String {
    let mut out = format!(
        "Ventana «{}» de {app}: {} controles{}.\n",
        one_line(title, 80),
        nodes.len(),
        if truncated {
            format!(
                " (árbol recortado a {MAX_NODES} controles y {MAX_DEPTH} niveles; vuelve a inspeccionar una parte concreta si falta algo)"
            )
        } else {
            String::new()
        }
    );
    for n in nodes {
        out.push_str(&"  ".repeat(n.depth));
        out.push_str(&format!("[{}] {}", n.ref_id, n.control_type));
        if !n.name.trim().is_empty() {
            out.push_str(&format!(" «{}»", one_line(&n.name, MAX_NAME_CHARS)));
        }
        if !n.automation_id.is_empty() {
            out.push_str(&format!(" id={}", one_line(&n.automation_id, 60)));
        }
        if !n.enabled {
            out.push_str(" (deshabilitado)");
        }
        if n.password {
            out.push_str(" CONTRASEÑA (valor oculto; no se puede leer ni escribir)");
        } else if let Some(v) = &n.value {
            out.push_str(&format!(" valor=«{}»", one_line(v, MAX_VALUE_CHARS)));
        }
        let [l, t, r, b] = n.rect;
        out.push_str(&format!(" rect={l},{t},{},{}\n", r - l, b - t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Complete tree: every node at depth < `levels` has `branching` children. A node is (depth, id).
    fn tree(levels: usize, branching: usize) -> impl FnMut(&(usize, usize)) -> Vec<(usize, usize)> {
        move |&(d, id): &(usize, usize)| {
            if d >= levels {
                vec![]
            } else {
                (0..branching).map(|i| (d + 1, id * 10 + i)).collect()
            }
        }
    }

    fn never() -> bool {
        false
    }

    #[test]
    fn small_trees_are_returned_whole_in_preorder() {
        let w = walk((0, 1), &mut tree(2, 2), MAX_DEPTH, MAX_NODES, &never);
        assert!(!w.truncated);
        let got: Vec<(usize, usize)> = w.items.iter().map(|(d, n)| (*d, n.1)).collect();
        assert_eq!(
            got,
            [
                (0, 1),
                (1, 10),
                (2, 100),
                (2, 101),
                (1, 11),
                (2, 110),
                (2, 111)
            ]
        );
    }

    #[test]
    fn depth_is_capped_at_eight_levels() {
        let w = walk((0, 0), &mut tree(20, 1), MAX_DEPTH, MAX_NODES, &never);
        assert!(w.truncated);
        assert_eq!(w.items.len(), MAX_DEPTH + 1);
        assert_eq!(w.items.last().unwrap().0, MAX_DEPTH);
    }

    #[test]
    fn node_count_is_capped_at_300() {
        let w = walk((0, 0), &mut tree(3, 20), MAX_DEPTH, MAX_NODES, &never);
        assert!(w.truncated);
        assert_eq!(w.items.len(), MAX_NODES);
    }

    #[test]
    fn a_tree_exactly_at_the_caps_is_not_truncated() {
        let w = walk((0, 0), &mut tree(1, 4), MAX_DEPTH, 5, &never);
        assert!(!w.truncated);
        assert_eq!(w.items.len(), 5);
    }

    #[test]
    fn cancellation_stops_the_walk_between_nodes() {
        let polled = Cell::new(0);
        let cancel = || {
            polled.set(polled.get() + 1);
            polled.get() > 3
        };
        let w = walk((0, 0), &mut tree(3, 5), MAX_DEPTH, MAX_NODES, &cancel);
        assert!(w.truncated);
        assert_eq!(w.items.len(), 3);
    }

    fn node(depth: usize, name: &str) -> Node {
        Node {
            ref_id: format!("e{depth}"),
            depth,
            control_type: "Edit".into(),
            name: name.into(),
            automation_id: "txt".into(),
            enabled: true,
            value: Some("hola".into()),
            password: false,
            rect: [10, 20, 110, 60],
        }
    }

    #[test]
    fn render_lists_type_name_id_value_and_rect_indented() {
        let out = render(
            "notepad.exe",
            "Sin título",
            &[node(0, "Texto"), node(1, "Hijo")],
            false,
        );
        assert!(
            out.starts_with("Ventana «Sin título» de notepad.exe: 2 controles.\n"),
            "{out}"
        );
        assert!(
            out.contains("[e0] Edit «Texto» id=txt valor=«hola» rect=10,20,100,40\n"),
            "{out}"
        );
        assert!(out.contains("\n  [e1] Edit «Hijo»"), "{out}");
        assert!(!out.contains("recortado"));
    }

    #[test]
    fn render_never_shows_password_values_and_marks_the_field() {
        let mut n = node(0, "Contraseña");
        n.password = true;
        n.value = Some("hunter2".into());
        let out = render("app.exe", "t", &[n], false);
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("CONTRASEÑA"), "{out}");
        assert!(!out.contains("valor="), "{out}");
    }

    #[test]
    fn render_flags_disabled_controls_truncation_and_flattens_text() {
        let mut n = node(0, "a\nb\tc");
        n.enabled = false;
        n.value = Some("x".repeat(500));
        let out = render("a.exe", "t", &[n], true);
        assert!(out.contains("«a b c»"), "{out}");
        assert!(out.contains("(deshabilitado)"));
        assert!(out.contains("recortado a 300 controles y 8 niveles"));
        assert!(out.contains(&format!("valor=«{}…»", "x".repeat(MAX_VALUE_CHARS))));
    }
}
