use std::collections::VecDeque;
use std::sync::Arc;

use crate::math::Transform;
use crate::mesh::MeshGeometry;
use crate::paint::PaintStrokeDelta;
use crate::scene::{NodeId, Scene, SceneNode};

#[derive(Clone, Debug)]
pub enum UndoCommand {
    Transform {
        node_id: NodeId,
        before: Transform,
        after: Transform,
    },
    RenameNode {
        node_id: NodeId,
        before: String,
        after: String,
    },
    ToggleVisibility {
        node_id: NodeId,
        before: bool,
        after: bool,
    },
    ReparentNode {
        node_id: NodeId,
        before_parent: Option<NodeId>,
        before_transform: Transform,
        after_parent: Option<NodeId>,
        after_transform: Transform,
    },
    DeleteNodes {
        nodes: Vec<SceneNode>,
    },
    AddNode {
        node: SceneNode,
    },
    ReplaceMesh {
        node_id: NodeId,
        before: Arc<MeshGeometry>,
        after: Arc<MeshGeometry>,
    },
    PaintDelta(PaintStrokeDelta),
}

impl UndoCommand {
    pub fn approx_bytes(&self) -> usize {
        match self {
            Self::Transform { .. } | Self::ToggleVisibility { .. } | Self::ReparentNode { .. } => 128,
            Self::RenameNode { before, after, .. } => 64 + before.len() + after.len(),
            Self::DeleteNodes { nodes } => nodes.len() * 256,
            Self::AddNode { .. } => 256,
            Self::ReplaceMesh { before, after, .. } => {
                // Meshes are Arc-shared; count lightweight reference overhead unless uniquely owned.
                let mut b = 128;
                if Arc::strong_count(before) == 1 {
                    b += before.approx_bytes();
                }
                if Arc::strong_count(after) == 1 {
                    b += after.approx_bytes();
                }
                b
            }
            Self::PaintDelta(d) => 64 + d.before_rgba.len() + d.after_rgba.len(),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Transform { .. } => "Transform",
            Self::RenameNode { .. } => "Rename",
            Self::ToggleVisibility { .. } => "Visibility",
            Self::ReparentNode { .. } => "Reparent",
            Self::DeleteNodes { .. } => "Delete",
            Self::AddNode { .. } => "Add Part",
            Self::ReplaceMesh { .. } => "Mesh / UV Edit",
            Self::PaintDelta(_) => "Paint Stroke",
        }
    }
}

/// Byte- and count-capped Undo/Redo history tailored for 6GB RAM tablets.
pub struct HistoryManager {
    undo_stack: VecDeque<UndoCommand>,
    redo_stack: VecDeque<UndoCommand>,
    pub max_entries: usize,
    pub max_bytes: usize,
}

impl Default for HistoryManager {
    fn default() -> Self {
        Self::new(50, 128 * 1024 * 1024)
    }
}

impl HistoryManager {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            max_entries,
            max_bytes,
        }
    }

    pub fn push(&mut self, cmd: UndoCommand) {
        self.redo_stack.clear();
        self.undo_stack.push_back(cmd);
        self.enforce_budget();
    }

    fn enforce_budget(&mut self) {
        while self.undo_stack.len() > self.max_entries {
            self.undo_stack.pop_front();
        }
        while self.undo_stack.len() > 1 && self.total_bytes() > self.max_bytes {
            self.undo_stack.pop_front();
        }
    }

    pub fn total_bytes(&self) -> usize {
        self.undo_stack.iter().map(|c| c.approx_bytes()).sum::<usize>()
            + self.redo_stack.iter().map(|c| c.approx_bytes()).sum::<usize>()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_count(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_count(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, scene: &mut Scene) -> Option<&'static str> {
        let cmd = self.undo_stack.pop_back()?;
        let label = cmd.label();
        apply_command(scene, &cmd, true);
        self.redo_stack.push_back(cmd);
        Some(label)
    }

    pub fn redo(&mut self, scene: &mut Scene) -> Option<&'static str> {
        let cmd = self.redo_stack.pop_back()?;
        let label = cmd.label();
        apply_command(scene, &cmd, false);
        self.undo_stack.push_back(cmd);
        self.enforce_budget();
        Some(label)
    }
}

fn apply_command(scene: &mut Scene, cmd: &UndoCommand, is_undo: bool) {
    match cmd {
        UndoCommand::Transform { node_id, before, after } => {
            if let Some(n) = scene.nodes.get_mut(&node_id.0) {
                n.local_transform = if is_undo { *before } else { *after };
            }
        }
        UndoCommand::RenameNode { node_id, before, after } => {
            if let Some(n) = scene.nodes.get_mut(&node_id.0) {
                n.name = if is_undo { before.clone() } else { after.clone() };
            }
        }
        UndoCommand::ToggleVisibility { node_id, before, after } => {
            if let Some(n) = scene.nodes.get_mut(&node_id.0) {
                n.visible = if is_undo { *before } else { *after };
            }
        }
        UndoCommand::ReparentNode {
            node_id,
            before_parent,
            before_transform,
            after_parent,
            after_transform,
        } => {
            let (target_parent, target_t) = if is_undo {
                (*before_parent, *before_transform)
            } else {
                (*after_parent, *after_transform)
            };
            scene.reparent(*node_id, target_parent, false);
            if let Some(n) = scene.nodes.get_mut(&node_id.0) {
                n.local_transform = target_t;
            }
        }
        UndoCommand::DeleteNodes { nodes } => {
            if is_undo {
                // Re-insert parent-first.
                for n in nodes.iter().rev() {
                    scene.insert_existing_node(n.clone());
                }
                if let Some(first) = nodes.last() {
                    scene.selected_node = Some(first.id);
                }
            } else if let Some(root) = nodes.last() {
                scene.delete_node_recursive(root.id);
            }
        }
        UndoCommand::AddNode { node } => {
            if is_undo {
                scene.delete_node_recursive(node.id);
            } else {
                scene.insert_existing_node(node.clone());
                scene.selected_node = Some(node.id);
            }
        }
        UndoCommand::ReplaceMesh { node_id, before, after } => {
            if let Some(n) = scene.nodes.get_mut(&node_id.0) {
                n.mesh = Some(Arc::clone(if is_undo { before } else { after }));
            }
        }
        UndoCommand::PaintDelta(d) => {
            if let Some(mat) = scene.materials.get_mut(&d.material_id) {
                if let Some(layer) = mat.paint_layers.iter_mut().find(|l| l.id == d.layer_id) {
                    let pixels = if is_undo { &d.before_rgba } else { &d.after_rgba };
                    layer.texture.write_rect(d.rect, pixels);
                    mat.composite_channel(d.channel, &mut scene.textures, Some(d.rect));
                }
            }
        }
    }
}
