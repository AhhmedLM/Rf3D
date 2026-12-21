use std::collections::HashSet;
use std::fs;

use glam::{Vec2, Vec3};
use rf3d_core::*;

#[test]
fn messy_ai_mesh_sanitizer_repairs_normals_tangents_and_degenerate_faces() {
    let verts = vec![
        Vertex { pos: [0.0, 0.0, 0.0], normal: [0.0; 3], tangent: [0.0; 4], uv: [0.0, 0.0] },
        Vertex { pos: [1.0, 0.0, 0.0], normal: [0.0; 3], tangent: [0.0; 4], uv: [0.0, 0.0] },
        Vertex { pos: [0.0, 1.0, 0.0], normal: [0.0; 3], tangent: [0.0; 4], uv: [0.0, 0.0] },
        Vertex { pos: [f32::NAN, 0.0, 0.0], normal: [0.0; 3], tangent: [0.0; 4], uv: [f32::INFINITY, 0.0] },
    ];
    // Includes 1 valid triangle, 1 degenerate (repeated index), 1 out-of-range.
    let indices = vec![0, 1, 2, 0, 0, 1, 0, 1, 99];
    let mesh = MeshGeometry::new(1, "MessyAI".into(), verts, indices, 0);

    assert_eq!(mesh.triangle_count(), 1, "degenerate & OOB tris should be dropped");
    assert!(!mesh.has_valid_uvs, "all-zero UVs should be detected as missing");
    assert!(Vec3::from(mesh.vertices[0].normal).length() > 0.9, "missing normals repaired");
    assert!(Vec3::new(mesh.vertices[0].tangent[0], mesh.vertices[0].tangent[1], mesh.vertices[0].tangent[2]).length() > 0.9, "missing tangents repaired");
    assert!(mesh.vertices[3].pos[0].is_finite(), "NaN position repaired");
    assert!(mesh.bvh.is_some(), "BVH built");
}

#[test]
fn xatlas_unwrap_pack_and_backup_restore() {
    let mut mesh = MeshGeometry::create_box(1, "Cube", Vec3::splat(0.5), 0);
    // Wipe UVs to simulate raw TRELLIS/Hunyuan3D output.
    for v in &mut mesh.vertices {
        v.uv = [0.0, 0.0];
    }
    sanitize_mesh(&mut mesh);
    assert!(!mesh.has_valid_uvs);

    let orig_vert_count = mesh.vertex_count();
    let cfg = AutoUnwrapConfig {
        padding: 4,
        resolution: 256,
        respect_face_groups: true,
        ..Default::default()
    };
    let mut unwrapped = unwrap_and_pack(&mesh, &cfg).expect("unwrap_and_pack failed");
    assert!(unwrapped.has_valid_uvs);
    assert!(unwrapped.uv_backup.is_some());
    assert_eq!(unwrapped.triangle_count(), mesh.triangle_count());
    for v in &unwrapped.vertices {
        assert!((0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1]));
    }

    assert!(restore_original_uvs(&mut unwrapped));
    assert_eq!(unwrapped.vertex_count(), orig_vert_count);
    assert!(unwrapped.uv_backup.is_none());
}

#[test]
fn uv_island_detection_and_2d_transform() {
    let mut mesh = MeshGeometry::create_box(1, "Cube", Vec3::splat(0.5), 0);
    let islands = detect_uv_islands(&mesh);
    assert_eq!(islands.len(), 6, "box atlas should have 6 UV islands");

    let c0 = islands[0].center();
    let picked = pick_uv_island(&mesh, &islands, c0);
    assert_eq!(picked, Some(0));

    let mut sel = HashSet::new();
    sel.insert(0);
    transform_uv_islands(&mut mesh, &islands, &sel, Vec2::new(0.05, 0.02), 0.1, Vec2::splat(0.9), c0);
    let after_c = {
        let new_islands = detect_uv_islands(&mesh);
        // Find island closest to shifted center.
        new_islands
            .iter()
            .map(|i| i.center().distance(c0 + Vec2::new(0.05, 0.02)))
            .fold(f32::INFINITY, f32::min)
    };
    assert!(after_c < 0.02, "UV island should move accurately");
}

#[test]
fn face_selection_and_group_assignment() {
    let mut mesh = MeshGeometry::create_box(1, "Cube", Vec3::splat(0.5), 0);
    let linked = select_linked_faces(&mesh, 0, 20.0);
    assert_eq!(linked.len(), 2, "coplanar face on cube has 2 triangles");

    let gid = mesh.next_group_id();
    mesh.groups.push(FaceGroup {
        id: gid,
        name: "Front".into(),
        color: [1.0, 0.4, 0.2],
        material_id: 2,
    });
    assign_faces_to_group(&mut mesh, &linked, gid);
    assert_eq!(select_faces_by_group(&mesh, gid).len(), 2);

    let mut sel = linked.clone();
    grow_face_selection(&mesh, &mut sel);
    assert!(sel.len() > 2, "grow should expand to neighboring triangles");
    shrink_face_selection(&mesh, &mut sel);
    assert!(sel.len() <= 2 || sel.len() < mesh.triangle_count());
}

#[test]
fn multi_material_atlas_bake_and_seam_dilation() {
    let mut scene = Scene::with_starter_assembly();
    let nodes: Vec<NodeId> = scene.nodes.keys().map(|&k| NodeId(k)).collect();
    let res = bake_material_atlas(&mut scene, &nodes, 256, 4).expect("bake_material_atlas failed");
    assert_eq!(res.atlas_size, 256);
    assert_eq!(res.albedo.width, 256);
    assert_eq!(res.roughness.width, 256);
    assert_eq!(res.metallic.width, 256);
    assert_eq!(res.normal.width, 256);
    assert_eq!(res.updated_meshes.len(), nodes.len());
    for (_, m) in &res.updated_meshes {
        assert!(m.has_valid_uvs);
        assert!(!m.has_overlapping_uvs);
    }
}

#[test]
fn spen_paint_3d_2d_eraser_mask_and_undo_redo() {
    let mut scene = Scene::with_starter_assembly();
    let node_id = scene.selected_node.unwrap();
    let mat_id = scene.nodes[&node_id.0].material_id;
    let layer_id = scene.materials.get_mut(&mat_id).unwrap().add_paint_layer(
        "Layer 1".into(),
        PaintChannel::Albedo,
        false,
    );

    let mut brush = BrushSettings {
        tool: BrushTool::Brush,
        channel: PaintChannel::Albedo,
        color: [1.0, 0.0, 0.0],
        radius_px: 20.0,
        opacity: 1.0,
        hardness: 0.8,
        seam_bleed_px: 4,
        ..Default::default()
    };

    let mut paint = PaintEngine::new();
    let mut history = HistoryManager::new(10, 8 * 1024 * 1024);

    assert!(paint.begin_stroke(&mut scene, mat_id, Some(layer_id), &brush, Vec2::ZERO, false));
    paint.stroke_2d_uv(&mut scene, Some(node_id), Vec2::new(0.25, 0.25), 0.8, &brush);
    let delta = paint.end_stroke(&scene, brush.seam_bleed_px).expect("stroke delta expected");
    assert!(delta.before_rgba.len() < 1024 * 1024, "delta should be compact rectangle, not full image");
    let painted_px = scene.materials[&mat_id].paint_layers[0].texture.get_pixel(256, 256);
    assert!(painted_px[0] > 200 && painted_px[3] > 200, "red stroke applied");

    history.push(UndoCommand::PaintDelta(delta));
    assert!(history.undo(&mut scene).is_some());
    let undone_px = scene.materials[&mat_id].paint_layers[0].texture.get_pixel(256, 256);
    assert_eq!(undone_px[3], 0, "undo restores clean transparent layer");
    assert!(history.redo(&mut scene).is_some());
    let redone_px = scene.materials[&mat_id].paint_layers[0].texture.get_pixel(256, 256);
    assert!(redone_px[0] > 200, "redo reapplies stroke");

    // Test eraser.
    brush.tool = BrushTool::Eraser;
    assert!(paint.begin_stroke(&mut scene, mat_id, Some(layer_id), &brush, Vec2::ZERO, false));
    paint.stroke_2d_uv(&mut scene, Some(node_id), Vec2::new(0.25, 0.25), 1.0, &brush);
    let _ = paint.end_stroke(&scene, 0);
    let erased_px = scene.materials[&mat_id].paint_layers[0].texture.get_pixel(256, 256);
    assert!(erased_px[3] < 20, "eraser removes painted alpha");

    // Test eyedropper fallback.
    let picked = PaintEngine::pick_at_uv(&scene, mat_id, PaintChannel::Albedo, Vec2::new(0.1, 0.1));
    assert!(picked.is_some());
}

#[test]
fn scene_hierarchy_ground_to_zero_and_snap() {
    let mut scene = Scene::with_starter_assembly();
    let root = scene.root_nodes[0];
    if let Some(n) = scene.nodes.get_mut(&root.0) {
        n.local_transform.position.y = 3.2;
    }
    assert!(scene.ground_to_zero(root).is_some());
    let b = scene.world_aabb(root);
    assert!(b.min.y.abs() < 1e-3, "grounded min.y should be 0.0, got {}", b.min.y);

    // Prevent circular reparenting.
    let child = scene.nodes[&root.0].children[0];
    assert!(!scene.reparent(root, Some(child), true));
}

#[test]
fn rf3d_project_roundtrip_and_multi_format_exports() {
    let tmp = std::env::temp_dir().join("rf3d_unit_test_io");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let mut scene = Scene::with_starter_assembly();
    let node_id = scene.selected_node.unwrap();
    let mat_id = scene.nodes[&node_id.0].material_id;
    let lid = scene.materials.get_mut(&mat_id).unwrap().add_paint_layer("Decal".into(), PaintChannel::Albedo, false);
    let mut paint = PaintEngine::new();
    let brush = BrushSettings::default();
    paint.begin_stroke(&mut scene, mat_id, Some(lid), &brush, Vec2::ZERO, false);
    paint.stroke_2d_uv(&mut scene, Some(node_id), Vec2::new(0.2, 0.2), 1.0, &brush);
    paint.end_stroke(&scene, 2);

    // .rf3d round-trip
    let proj_path = tmp.join("assembly.rf3d");
    let saved_bytes = save_project(&scene, &proj_path).expect("save_project failed");
    assert!(saved_bytes > 100);
    let loaded = load_project(&proj_path).expect("load_project failed");
    assert_eq!(loaded.nodes.len(), scene.nodes.len());
    assert_eq!(loaded.materials.len(), scene.materials.len());

    // .glb export + re-import verification
    let glb_path = tmp.join("unity_out.glb");
    export_scene(&loaded, &glb_path, &ExportOptions::unity_preset(ExportFormat::Glb)).expect("glb export failed");
    let imp_glb = import_model_file(&glb_path).expect("glb re-import failed");
    assert_eq!(imp_glb.nodes.len(), 2);

    // .gltf separate export
    let gltf_path = tmp.join("sep_out.gltf");
    export_scene(&loaded, &gltf_path, &ExportOptions {
        format: ExportFormat::GltfSeparate,
        embed_textures: false,
        merge_parts: true,
        ..Default::default()
    }).expect("gltf export failed");
    assert!(tmp.join("sep_out.bin").exists());

    // .obj + .mtl export + re-import
    let obj_path = tmp.join("obj_out.obj");
    export_scene(&loaded, &obj_path, &ExportOptions {
        format: ExportFormat::ObjMtl,
        scale: 2.0,
        axis: AxisPreset::UnityYUp,
        unity_ready: true,
        ..Default::default()
    }).expect("obj export failed");
    assert!(tmp.join("obj_out.mtl").exists());
    let imp_obj = import_model_file(&obj_path).expect("obj re-import failed");
    assert!(!imp_obj.nodes.is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn input_router_strict_stylus_vs_two_finger_and_palm_rejection() {
    // 1. Default mode: 1 finger orbits camera (never edits), 2 fingers pan + pinch zoom.
    let mut router = InputRouter::new();
    let _ = router.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 100.0,
        y: 100.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 100,
    }, false);
    let f1_orbit = router.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Move,
        x: 130.0,
        y: 110.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 115,
    }, false);
    assert!(f1_orbit.iter().any(|a| matches!(a, CanvasAction::Orbit { .. })));

    let _ = router.process(RawPointerEvent {
        pointer_id: 2,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 230.0,
        y: 110.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 120,
    }, false);
    let f2 = router.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Move,
        x: 100.0,
        y: 125.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 135,
    }, false);
    assert!(f2.iter().any(|a| matches!(a, CanvasAction::Pan { .. })));
    assert!(f2.iter().any(|a| matches!(a, CanvasAction::Zoom { .. })));

    // 2. Strict 2F-only mode: 1 finger is ignored, 2 fingers orbit/zoom.
    let mut strict = InputRouter::new();
    strict.allow_single_finger_orbit = false;
    let _ = strict.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 100.0,
        y: 100.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 100,
    }, false);
    let ignored = strict.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Move,
        x: 120.0,
        y: 100.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 110,
    }, false);
    assert_eq!(ignored, vec![CanvasAction::Ignored]);

    let _ = strict.process(RawPointerEvent {
        pointer_id: 2,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 200.0,
        y: 100.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 120,
    }, false);
    let orbit2 = strict.process(RawPointerEvent {
        pointer_id: 1,
        tool_type: ToolType::Finger,
        action: PointerAction::Move,
        x: 140.0,
        y: 115.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 135,
    }, false);
    assert!(orbit2.iter().any(|a| matches!(a, CanvasAction::Orbit { .. })));

    // 3. Stylus takes over immediately and rejects palm touches during cooldown & large contact.
    let sd = router.process(RawPointerEvent {
        pointer_id: 10,
        tool_type: ToolType::Stylus,
        action: PointerAction::Down,
        x: 300.0,
        y: 300.0,
        pressure: 0.65,
        touch_major: 1.0,
        stylus_primary_btn: false,
        timestamp_ms: 200,
    }, false);
    assert!(matches!(sd[0], CanvasAction::StylusDown { pressure, eraser: false, .. } if (pressure - 0.65).abs() < 0.01));

    let palm = router.process(RawPointerEvent {
        pointer_id: 3,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 50.0,
        y: 50.0,
        pressure: 1.0,
        touch_major: 68.0,
        stylus_primary_btn: false,
        timestamp_ms: 210,
    }, false);
    assert_eq!(palm, vec![CanvasAction::Ignored]);

    let _ = router.process(RawPointerEvent {
        pointer_id: 10,
        tool_type: ToolType::Stylus,
        action: PointerAction::Up,
        x: 310.0,
        y: 305.0,
        pressure: 0.0,
        touch_major: 1.0,
        stylus_primary_btn: false,
        timestamp_ms: 250,
    }, false);
    let post_palm = router.process(RawPointerEvent {
        pointer_id: 4,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 400.0,
        y: 400.0,
        pressure: 1.0,
        touch_major: 15.0,
        stylus_primary_btn: false,
        timestamp_ms: 400,
    }, false);
    assert_eq!(post_palm, vec![CanvasAction::Ignored]);

    // Large palm touch after cooldown MUST still be rejected.
    let big_palm = router.process(RawPointerEvent {
        pointer_id: 5,
        tool_type: ToolType::Finger,
        action: PointerAction::Down,
        x: 400.0,
        y: 400.0,
        pressure: 1.0,
        touch_major: 70.0,
        stylus_primary_btn: false,
        timestamp_ms: 900,
    }, false);
    assert_eq!(big_palm, vec![CanvasAction::Ignored]);

    // Stylus Eraser end reports eraser=true.
    let er = router.process(RawPointerEvent {
        pointer_id: 11,
        tool_type: ToolType::Eraser,
        action: PointerAction::Down,
        x: 320.0,
        y: 320.0,
        pressure: 0.8,
        touch_major: 1.0,
        stylus_primary_btn: false,
        timestamp_ms: 950,
    }, false);
    assert!(matches!(er[0], CanvasAction::StylusDown { eraser: true, .. }));
}
