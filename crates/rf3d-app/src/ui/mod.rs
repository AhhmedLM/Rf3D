pub mod files_ui;
pub mod inspector;
pub mod outliner;
pub mod uv_view;

use std::collections::HashSet;
use std::path::PathBuf;

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};
use rf3d_core::{
    AutoUnwrapConfig, BrushSettings, ExportOptions, NodeId,
};

use crate::renderer::overlay::GizmoMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTool {
    Select,
    Move,
    Rotate,
    Scale,
    FaceSelect,
    Paint,
}

impl ActiveTool {
    pub fn gizmo_mode(&self) -> GizmoMode {
        match self {
            Self::Move => GizmoMode::Move,
            Self::Rotate => GizmoMode::Rotate,
            Self::Scale => GizmoMode::Scale,
            _ => GizmoMode::None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Move => "Move",
            Self::Rotate => "Rotate",
            Self::Scale => "Scale",
            Self::FaceSelect => "Faces",
            Self::Paint => "Paint",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Transform,
    Material,
    Uv,
    Faces,
    Paint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceSelectMode {
    Single,
    Brush,
    Linked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDialogKind {
    OpenProject,
    SaveProject,
    ImportModels,
    LoadTexture { material_id: u32, slot_idx: u8 },
    ExportScene,
}

#[derive(Clone, Debug)]
pub struct UiState {
    pub tool: ActiveTool,
    pub tab: InspectorTab,
    pub uv_split_open: bool,
    pub uv_split_ratio: f32,
    pub show_outliner_narrow: bool,
    pub show_inspector_narrow: bool,
    pub show_light_popover: bool,
    pub face_select_mode: FaceSelectMode,
    pub face_brush_radius_px: f32,
    pub face_linked_angle_deg: f32,
    pub new_group_name: String,
    pub unwrap_cfg: AutoUnwrapConfig,
    pub atlas_size: u32,
    pub atlas_padding: u32,
    pub atlas_all_visible: bool,
    pub brush: BrushSettings,
    pub active_paint_layer_id: Option<u32>,
    pub rename_node: Option<(NodeId, String)>,
    pub snap_target_node: Option<NodeId>,
    pub selected_uv_islands: HashSet<usize>,
    pub uv_drag_rotate_deg: f32,
    pub uv_drag_scale: f32,
    pub file_dialog: Option<FileDialogKind>,
    pub browser_dir: PathBuf,
    pub browser_filename: String,
    pub export_opts: ExportOptions,
    pub status_toast: Option<(String, bool)>, // (message, is_error)
    pub current_project_path: Option<PathBuf>,
    pub pending_events: Vec<UiAction>,
}

impl UiState {
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            tool: ActiveTool::Select,
            tab: InspectorTab::Material,
            uv_split_open: false,
            uv_split_ratio: 0.44,
            show_outliner_narrow: false,
            show_inspector_narrow: false,
            show_light_popover: false,
            face_select_mode: FaceSelectMode::Linked,
            face_brush_radius_px: 28.0,
            face_linked_angle_deg: 28.0,
            new_group_name: "Group_1".to_string(),
            unwrap_cfg: AutoUnwrapConfig::default(),
            atlas_size: 1024,
            atlas_padding: 4,
            atlas_all_visible: true,
            brush: BrushSettings::default(),
            active_paint_layer_id: None,
            rename_node: None,
            snap_target_node: None,
            selected_uv_islands: HashSet::new(),
            uv_drag_rotate_deg: 0.0,
            uv_drag_scale: 1.0,
            file_dialog: None,
            browser_dir: start_dir,
            browser_filename: "scene.rf3d".to_string(),
            export_opts: ExportOptions::default(),
            status_toast: None,
            current_project_path: None,
            pending_events: Vec::new(),
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status_toast = Some((msg.into(), is_err));
    }
}

/// High-level commands emitted by UI widgets and executed cleanly in `Rf3dApp`.
#[derive(Clone, Debug)]
pub enum UiAction {
    NewScene,
    Undo,
    Redo,
    Focus,
    GroundSelected,
    ToggleSnap,
    ImportModels(Vec<PathBuf>),
    OpenProject(PathBuf),
    SaveProject(PathBuf),
    ExportScene(PathBuf, ExportOptions),
    LoadTexture { material_id: u32, slot_idx: u8, path: PathBuf },
    RunAutoUnwrap(NodeId),
    RestoreOriginalUvs(NodeId),
    RepackUvs(NodeId),
    BakeAtlas,
    DeleteNode(NodeId),
    DuplicateNode(NodeId),
    RenameNode(NodeId, String),
    ReparentNode(NodeId, Option<NodeId>),
    ToggleVisibility(NodeId),
    SnapPartToPart(NodeId, NodeId, rf3d_core::SnapAxis),
    CreateFaceGroupFromSelection(NodeId, String, u32),
    AssignFacesToGroup(NodeId, u32),
    SelectGroupFaces(NodeId, u32),
    GrowFaces(NodeId),
    ShrinkFaces(NodeId),
    SelectAllFaces(NodeId),
    InvertFaces(NodeId),
    ClearFaces(NodeId),
    TransformUvIslands { translate: [f32; 2], rotate_deg: f32, scale: f32 },
    RequestAllFilesAccess,
    LaunchSafOpen { tag: String, multi: bool },
    LaunchSafCreate { tag: String, name: String, mime: String },
}

/// Applies the dark, distraction-free, touch-friendly tablet theme for Galaxy Tab S10 Lite.
pub fn apply_dark_tablet_theme(ctx: &egui::Context) {
    let mut style: Style = (*ctx.style()).clone();
    let mut v = Visuals::dark();
    v.panel_fill = Color32::from_rgb(24, 27, 34);
    v.window_fill = Color32::from_rgb(28, 31, 40);
    v.extreme_bg_color = Color32::from_rgb(16, 18, 23);
    v.faint_bg_color = Color32::from_rgb(33, 37, 47);

    v.widgets.inactive.bg_fill = Color32::from_rgb(40, 45, 56);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(36, 40, 50);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 63, 78));
    v.widgets.inactive.corner_radius = CornerRadius::same(7);

    v.widgets.hovered.bg_fill = Color32::from_rgb(52, 60, 76);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(86, 132, 214));
    v.widgets.hovered.corner_radius = CornerRadius::same(7);

    v.widgets.active.bg_fill = Color32::from_rgb(59, 130, 246);
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(7);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(59, 130, 246, 200);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(147, 197, 253));

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 7.0);
    style.spacing.interact_size = egui::vec2(38.0, 34.0);
    style.spacing.slider_width = 140.0;
    ctx.set_style(style);
}
