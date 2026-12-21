pub mod files_ui;
pub mod inspector;
pub mod outliner;
pub mod uv_view;

use std::collections::HashSet;
use std::path::PathBuf;

use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Stroke, Style, TextStyle, Ui, Visuals,
    pos2, vec2,
};
use rf3d_core::{AutoUnwrapConfig, BrushSettings, ExportOptions, NodeId};

use crate::renderer::overlay::GizmoMode;

// --- Dark Studio Palette ---
pub const BG_BAR: Color32 = Color32::from_rgb(20, 23, 31);          // #14171F
pub const BG_PANEL: Color32 = Color32::from_rgb(24, 28, 37);        // #181C25
pub const BG_CARD: Color32 = Color32::from_rgb(32, 37, 51);         // #202533
pub const BG_WIDGET: Color32 = Color32::from_rgb(40, 47, 64);       // #282F40
pub const BG_WIDGET_HOVER: Color32 = Color32::from_rgb(52, 62, 84); // #343E54
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 49, 66);   // #2A3142
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);   // #3B82F6
pub const ACCENT_BLUE_SOFT: Color32 = Color32::from_rgba_premultiplied(24, 52, 98, 220);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);  // #F59E0B
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(52, 211, 153);  // #34D399
pub const ACCENT_RED: Color32 = Color32::from_rgb(248, 113, 113);   // #F87171
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(230, 234, 242); // #E6EAF2
pub const TEXT_MUTED: Color32 = Color32::from_rgb(141, 150, 168);   // #8D96A8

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
pub struct DirEntryItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub ext: String,
}

#[derive(Clone, Debug)]
pub struct UiState {
    pub tool: ActiveTool,
    pub tab: InspectorTab,
    pub uv_split_open: bool,
    pub uv_split_ratio: f32,
    pub show_outliner: bool,
    pub show_inspector: bool,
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
    pub has_all_files: bool,
    pub cached_dir_path: Option<PathBuf>,
    pub cached_dir_entries: Vec<DirEntryItem>,
    pub export_opts: ExportOptions,
    pub status_toast: Option<(String, bool)>,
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
            show_outliner: true,
            show_inspector: true,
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
            has_all_files: false,
            cached_dir_path: None,
            cached_dir_entries: Vec::new(),
            export_opts: ExportOptions::default(),
            status_toast: None,
            current_project_path: None,
            pending_events: Vec::new(),
        }
    }

    pub fn invalidate_dir_cache(&mut self) {
        self.cached_dir_path = None;
        self.cached_dir_entries.clear();
    }

    pub fn toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status_toast = Some((msg.into(), is_err));
    }
}

#[derive(Clone, Debug)]
pub enum UiAction {
    NewScene,
    Undo,
    Redo,
    Focus,
    SetCameraPreset(u8), // 0=Persp, 1=Front, 2=Side, 3=Top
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

pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
}

pub fn section_header(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(title.to_uppercase())
            .size(11.5)
            .strong()
            .color(TEXT_MUTED),
    );
    ui.add_space(2.0);
}

pub fn apply_dark_tablet_theme(ctx: &egui::Context) {
    let mut style: Style = (*ctx.style()).clone();

    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(17.0)),
        (TextStyle::Body, FontId::proportional(14.5)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Small, FontId::proportional(12.0)),
    ]
    .into();

    let mut v = Visuals::dark();
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = Color32::from_rgb(15, 18, 24);
    v.faint_bg_color = BG_CARD;
    v.override_text_color = Some(TEXT_PRIMARY);

    v.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);

    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    v.widgets.inactive.bg_fill = BG_WIDGET;
    v.widgets.inactive.weak_bg_fill = BG_CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);

    v.widgets.hovered.bg_fill = BG_WIDGET_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_WIDGET;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(86, 132, 214));
    v.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);

    v.widgets.active.bg_fill = ACCENT_BLUE;
    v.widgets.active.weak_bg_fill = ACCENT_BLUE;
    v.widgets.active.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(147, 197, 253));
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(8);

    v.selection.bg_fill = ACCENT_BLUE;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(191, 219, 254));

    style.visuals = v;
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 8.0);
    style.spacing.interact_size = vec2(40.0, 36.0);
    style.spacing.slider_width = 148.0;
    style.spacing.window_margin = Margin::same(14);
    ctx.set_style(style);
}

// --- Custom Crisp Vector Icons (No ASCII clutter!) ---

pub fn draw_tool_icon(painter: &egui::Painter, rect: Rect, tool: ActiveTool, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.30;
    let st = Stroke::new(1.9_f32, color);
    match tool {
        ActiveTool::Select => {
            // Crisp cursor arrow
            let pts = vec![
                pos2(c.x - r * 0.55, c.y - r * 0.90),
                pos2(c.x - r * 0.55, c.y + r * 0.72),
                pos2(c.x - r * 0.12, c.y + r * 0.36),
                pos2(c.x + r * 0.28, c.y + r * 0.92),
                pos2(c.x + r * 0.52, c.y + r * 0.78),
                pos2(c.x + r * 0.12, c.y + r * 0.22),
                pos2(c.x + r * 0.65, c.y + r * 0.18),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        ActiveTool::Move => {
            // 4-way crosshair arrows
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], st);
            painter.line_segment([pos2(c.x, c.y - r), pos2(c.x, c.y + r)], st);
            let a = r * 0.32;
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x - r + a, c.y - a)], st);
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x - r + a, c.y + a)], st);
            painter.line_segment([pos2(c.x + r, c.y), pos2(c.x + r - a, c.y - a)], st);
            painter.line_segment([pos2(c.x + r, c.y), pos2(c.x + r - a, c.y + a)], st);
            painter.line_segment([pos2(c.x, c.y - r), pos2(c.x - a, c.y - r + a)], st);
            painter.line_segment([pos2(c.x, c.y - r), pos2(c.x + a, c.y - r + a)], st);
            painter.line_segment([pos2(c.x, c.y + r), pos2(c.x - a, c.y + r - a)], st);
            painter.line_segment([pos2(c.x, c.y + r), pos2(c.x + a, c.y + r - a)], st);
        }
        ActiveTool::Rotate => {
            // Circular arc + arrow tip
            let segs = 16;
            let pts: Vec<Pos2> = (0..=segs)
                .map(|i| {
                    let a = -0.3 + (i as f32 / segs as f32) * std::f32::consts::TAU * 0.78;
                    pos2(c.x + a.cos() * r * 0.85, c.y + a.sin() * r * 0.85)
                })
                .collect();
            painter.add(egui::Shape::line(pts.clone(), st));
            if let Some(&tip) = pts.last() {
                painter.line_segment([tip, pos2(tip.x - r * 0.35, tip.y - r * 0.12)], st);
                painter.line_segment([tip, pos2(tip.x + r * 0.12, tip.y - r * 0.38)], st);
            }
        }
        ActiveTool::Scale => {
            // Outer dashed/solid box + corner expand arrow
            let inner = Rect::from_center_size(c, vec2(r * 1.15, r * 1.15));
            painter.rect_stroke(inner, CornerRadius::same(2), st, egui::StrokeKind::Middle);
            let p0 = pos2(c.x - r * 0.1, c.y + r * 0.1);
            let p1 = pos2(c.x + r * 0.92, c.y - r * 0.92);
            painter.line_segment([p0, p1], st);
            painter.line_segment([p1, pos2(p1.x - r * 0.42, p1.y)], st);
            painter.line_segment([p1, pos2(p1.x, p1.y + r * 0.42)], st);
        }
        ActiveTool::FaceSelect => {
            // Isometric triangle mesh icon
            let top = pos2(c.x, c.y - r * 0.88);
            let bl = pos2(c.x - r * 0.86, c.y + r * 0.65);
            let br = pos2(c.x + r * 0.86, c.y + r * 0.65);
            let mid = pos2(c.x, c.y + r * 0.08);
            painter.add(egui::Shape::convex_polygon(
                vec![top, mid, bl],
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 80),
                Stroke::NONE,
            ));
            painter.line_segment([top, bl], st);
            painter.line_segment([bl, br], st);
            painter.line_segment([br, top], st);
            painter.line_segment([top, mid], st);
            painter.line_segment([bl, mid], st);
            painter.line_segment([br, mid], st);
        }
        ActiveTool::Paint => {
            // Stylus / Brush diagonal icon
            let tip = pos2(c.x - r * 0.65, c.y + r * 0.72);
            let butt = pos2(c.x + r * 0.72, c.y - r * 0.75);
            let mid = tip.lerp(butt, 0.34);
            painter.line_segment([mid, butt], Stroke::new(3.6_f32, color));
            painter.add(egui::Shape::convex_polygon(
                vec![tip, pos2(mid.x - r * 0.14, mid.y - r * 0.18), pos2(mid.x + r * 0.18, mid.y + r * 0.14)],
                color,
                Stroke::NONE,
            ));
        }
    }
}

pub fn draw_eye_icon(painter: &egui::Painter, rect: Rect, visible: bool) {
    let c = rect.center();
    let w = rect.width() * 0.42;
    let h = rect.height() * 0.28;
    let col = if visible { ACCENT_GREEN } else { TEXT_MUTED };
    let st = Stroke::new(1.5_f32, col);
    let top_pts: Vec<Pos2> = (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            let x = c.x - w + t * w * 2.0;
            let y = c.y - (t * std::f32::consts::PI).sin() * h;
            pos2(x, y)
        })
        .collect();
    let bot_pts: Vec<Pos2> = (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            let x = c.x - w + t * w * 2.0;
            let y = c.y + (t * std::f32::consts::PI).sin() * h;
            pos2(x, y)
        })
        .collect();
    painter.add(egui::Shape::line(top_pts, st));
    painter.add(egui::Shape::line(bot_pts, st));
    if visible {
        painter.circle_filled(c, h * 0.45, col);
    } else {
        painter.line_segment([pos2(c.x - w * 0.85, c.y + h * 1.1), pos2(c.x + w * 0.85, c.y - h * 1.1)], st);
    }
}

pub fn draw_folder_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let l = rect.left() + 2.0;
    let r = rect.right() - 2.0;
    let t = rect.top() + 4.0;
    let b = rect.bottom() - 3.0;
    let tab_r = l + (r - l) * 0.45;
    let body = Rect::from_min_max(pos2(l, t + 3.0), pos2(r, b));
    let tab = Rect::from_min_max(pos2(l, t), pos2(tab_r, t + 5.0));
    painter.rect_filled(tab, CornerRadius::same(2), color);
    painter.rect_filled(body, CornerRadius::same(2), color);
}

pub fn draw_file_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let inner = rect.shrink2(vec2(4.0, 2.0));
    painter.rect_stroke(inner, CornerRadius::same(2), Stroke::new(1.4_f32, color), egui::StrokeKind::Inside);
    painter.line_segment(
        [pos2(inner.left() + 3.0, inner.center().y), pos2(inner.right() - 3.0, inner.center().y)],
        Stroke::new(1.2_f32, color),
    );
    painter.line_segment(
        [pos2(inner.left() + 3.0, inner.center().y + 3.5), pos2(inner.right() - 5.0, inner.center().y + 3.5)],
        Stroke::new(1.2_f32, color),
    );
}
