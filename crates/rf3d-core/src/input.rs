use std::collections::HashMap;

/// Matches Android `MotionEvent.TOOL_TYPE_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolType {
    Stylus,
    Eraser,
    Finger,
    Mouse,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Down,
    Move,
    Up,
    Cancel,
    Hover,
}

#[derive(Clone, Copy, Debug)]
pub struct RawPointerEvent {
    pub pointer_id: i32,
    pub tool_type: ToolType,
    pub action: PointerAction,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    /// Touch contact size in **logical dp** (caller converts raw pixels / density).
    pub touch_major: f32,
    pub stylus_primary_btn: bool,
    pub timestamp_ms: u64,
}

/// Strict output actions produced by `InputRouter` for the 3D viewport / 2D UV canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasAction {
    StylusDown { x: f32, y: f32, pressure: f32, eraser: bool, primary_btn: bool },
    StylusMove { x: f32, y: f32, pressure: f32, eraser: bool, primary_btn: bool },
    StylusUp { x: f32, y: f32, eraser: bool },
    Orbit { dx: f32, dy: f32 },
    Pan { dx: f32, dy: f32 },
    Zoom { delta: f32 },
    /// Swallowed by Palm Rejection or strict 2F-only lock (never edits the scene).
    Ignored,
}

/// Separates S Pen (`TOOL_TYPE_STYLUS`) for editing/painting from finger gestures for camera
/// Orbit/Pan/Zoom, with Palm Rejection. Fingers NEVER select, paint, or modify geometry.
pub struct InputRouter {
    /// Active non-rejected fingers currently touching the viewport.
    fingers: HashMap<i32, [f32; 2]>,
    active_stylus_id: Option<i32>,
    last_stylus_ms: u64,
    prev_single_finger: Option<[f32; 2]>,
    prev_centroid: Option<[f32; 2]>,
    prev_pinch_dist: Option<f32>,
    /// Default `true`: 1 finger orbits camera, 2 fingers pan + pinch-zoom.
    /// When `false` (`2F Only`): 1 finger is ignored, 2 fingers orbit/pan + pinch-zoom.
    pub allow_single_finger_orbit: bool,
    /// When `allow_single_finger_orbit` is `false`, toggles 2-finger drag between Orbit and Pan.
    pub two_finger_pan_mode: bool,
    pub palm_reject_cooldown_ms: u64,
    /// Maximum finger contact diameter in logical dp before rejecting as a palm.
    pub palm_max_touch_major_px: f32,
}

impl Default for InputRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputRouter {
    pub fn new() -> Self {
        Self {
            fingers: HashMap::new(),
            active_stylus_id: None,
            last_stylus_ms: 0,
            prev_single_finger: None,
            prev_centroid: None,
            prev_pinch_dist: None,
            allow_single_finger_orbit: true,
            two_finger_pan_mode: false,
            palm_reject_cooldown_ms: 350,
            palm_max_touch_major_px: 55.0,
        }
    }

    pub fn is_stylus_active(&self) -> bool {
        self.active_stylus_id.is_some()
    }

    pub fn active_finger_count(&self) -> usize {
        self.fingers.len()
    }

    pub fn reset_touches(&mut self) {
        self.fingers.clear();
        self.prev_single_finger = None;
        self.prev_centroid = None;
        self.prev_pinch_dist = None;
    }

    /// Processes a single pointer event on the canvas (caller should pass logical dp coords
    /// and accurate UI hit-testing excluding transparent viewport background).
    pub fn process(&mut self, ev: RawPointerEvent, over_ui: bool) -> Vec<CanvasAction> {
        let mut actions = Vec::new();
        match ev.tool_type {
            ToolType::Stylus | ToolType::Eraser => {
                self.last_stylus_ms = ev.timestamp_ms;
                let eraser = ev.tool_type == ToolType::Eraser;
                match ev.action {
                    PointerAction::Hover => {
                        // Hovering S Pen engages palm rejection cleanly.
                        self.reset_touches();
                    }
                    PointerAction::Down => {
                        if over_ui {
                            return vec![CanvasAction::Ignored];
                        }
                        self.active_stylus_id = Some(ev.pointer_id);
                        self.reset_touches();
                        actions.push(CanvasAction::StylusDown {
                            x: ev.x,
                            y: ev.y,
                            pressure: ev.pressure.clamp(0.05, 1.0),
                            eraser,
                            primary_btn: ev.stylus_primary_btn,
                        });
                    }
                    PointerAction::Move => {
                        // Keep tracking an already-started stylus stroke even near panel edges.
                        if self.active_stylus_id == Some(ev.pointer_id) {
                            actions.push(CanvasAction::StylusMove {
                                x: ev.x,
                                y: ev.y,
                                pressure: ev.pressure.clamp(0.05, 1.0),
                                eraser,
                                primary_btn: ev.stylus_primary_btn,
                            });
                        }
                    }
                    PointerAction::Up | PointerAction::Cancel => {
                        if self.active_stylus_id == Some(ev.pointer_id) {
                            self.active_stylus_id = None;
                            actions.push(CanvasAction::StylusUp {
                                x: ev.x,
                                y: ev.y,
                                eraser,
                            });
                        }
                    }
                }
            }
            ToolType::Finger | ToolType::Unknown => {
                // Always clear lifted fingers so gesture state never gets stuck.
                if matches!(ev.action, PointerAction::Up | PointerAction::Cancel) {
                    self.fingers.remove(&ev.pointer_id);
                    if self.fingers.len() < 2 {
                        self.prev_centroid = None;
                        self.prev_pinch_dist = None;
                    }
                    if self.fingers.len() == 1 {
                        self.prev_single_finger = self.fingers.values().next().copied();
                    } else {
                        self.prev_single_finger = None;
                    }
                    return vec![CanvasAction::Ignored];
                }

                // Abort immediately on active stylus or palm-sized contact.
                let is_palm = ev.touch_major > self.palm_max_touch_major_px;
                let stylus_recent = self.last_stylus_ms > 0
                    && ev.timestamp_ms.saturating_sub(self.last_stylus_ms) < self.palm_reject_cooldown_ms;
                let already_tracked = self.fingers.contains_key(&ev.pointer_id);

                if self.active_stylus_id.is_some() || is_palm {
                    self.fingers.remove(&ev.pointer_id);
                    self.prev_single_finger = None;
                    self.prev_centroid = None;
                    self.prev_pinch_dist = None;
                    return vec![CanvasAction::Ignored];
                }

                // Gate new finger touches by UI hit-testing and post-stylus cooldown,
                // but allow active tracked gestures to continue smoothly across panel edges.
                if !already_tracked && (over_ui || stylus_recent) {
                    return vec![CanvasAction::Ignored];
                }

                match ev.action {
                    PointerAction::Down | PointerAction::Move => {
                        self.fingers.insert(ev.pointer_id, [ev.x, ev.y]);
                    }
                    _ => return vec![CanvasAction::Ignored],
                }

                if self.fingers.len() == 1 {
                    self.prev_centroid = None;
                    self.prev_pinch_dist = None;
                    let cur = [ev.x, ev.y];
                    if self.allow_single_finger_orbit {
                        if let Some(prev) = self.prev_single_finger {
                            let dx = cur[0] - prev[0];
                            let dy = cur[1] - prev[1];
                            if dx.abs() > 0.1 || dy.abs() > 0.1 {
                                actions.push(CanvasAction::Orbit { dx, dy });
                            }
                        }
                        self.prev_single_finger = Some(cur);
                    } else {
                        self.prev_single_finger = None;
                        return vec![CanvasAction::Ignored];
                    }
                } else {
                    // Multi-finger camera navigation (2+ fingers)
                    self.prev_single_finger = None;
                    let pts: Vec<[f32; 2]> = self.fingers.values().copied().collect();
                    let n = pts.len() as f32;
                    let cx = pts.iter().map(|p| p[0]).sum::<f32>() / n;
                    let cy = pts.iter().map(|p| p[1]).sum::<f32>() / n;
                    let cur_centroid = [cx, cy];

                    let dx_p = pts[0][0] - pts[1][0];
                    let dy_p = pts[0][1] - pts[1][1];
                    let cur_dist = (dx_p * dx_p + dy_p * dy_p).sqrt().max(1.0);

                    if let Some(prev_c) = self.prev_centroid {
                        let dx = cur_centroid[0] - prev_c[0];
                        let dy = cur_centroid[1] - prev_c[1];
                        if dx.abs() > 0.1 || dy.abs() > 0.1 {
                            if self.allow_single_finger_orbit || self.fingers.len() >= 3 || self.two_finger_pan_mode {
                                actions.push(CanvasAction::Pan { dx, dy });
                            } else {
                                actions.push(CanvasAction::Orbit { dx, dy });
                            }
                        }
                    }
                    if let Some(prev_d) = self.prev_pinch_dist {
                        if prev_d > 8.0 {
                            let ratio = cur_dist / prev_d;
                            let z_delta = ratio.ln();
                            if z_delta.abs() > 0.002 {
                                actions.push(CanvasAction::Zoom { delta: z_delta });
                            }
                        }
                    }
                    self.prev_centroid = Some(cur_centroid);
                    self.prev_pinch_dist = Some(cur_dist);
                }
            }
            ToolType::Mouse => {
                // Desktop fallback handled separately by winit mouse events.
                actions.push(CanvasAction::Ignored);
            }
        }
        if actions.is_empty() {
            actions.push(CanvasAction::Ignored);
        }
        actions
    }
}
