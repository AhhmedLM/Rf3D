#include "xatlas.h"
#include <stdint.h>
#include <stddef.h>

extern "C" {

typedef struct XatlasVertexC {
    int32_t atlas_index;
    int32_t chart_index;
    float uv[2];
    uint32_t xref;
} XatlasVertexC;

typedef struct XatlasChartInfoC {
    uint32_t atlas_index;
    uint32_t face_count;
    uint32_t material;
} XatlasChartInfoC;

typedef struct XatlasMeshDeclC {
    const void *vertex_position_data;
    const void *vertex_normal_data;
    const void *vertex_uv_data;
    const uint32_t *index_data;
    const bool *face_ignore_data;
    const uint32_t *face_material_data;
    uint32_t vertex_count;
    uint32_t vertex_position_stride;
    uint32_t vertex_normal_stride;
    uint32_t vertex_uv_stride;
    uint32_t index_count;
} XatlasMeshDeclC;

typedef struct XatlasUvMeshDeclC {
    const void *vertex_uv_data;
    const uint32_t *index_data;
    const uint32_t *face_material_data;
    uint32_t vertex_count;
    uint32_t vertex_stride;
    uint32_t index_count;
} XatlasUvMeshDeclC;

typedef struct XatlasChartOptionsC {
    float max_chart_area;
    float max_boundary_length;
    float normal_deviation_weight;
    float roundness_weight;
    float straightness_weight;
    float normal_seam_weight;
    float texture_seam_weight;
    float max_cost;
    uint32_t max_iterations;
    bool use_input_mesh_uvs;
    bool fix_winding;
} XatlasChartOptionsC;

typedef struct XatlasPackOptionsC {
    uint32_t max_chart_size;
    uint32_t padding;
    float texels_per_unit;
    uint32_t resolution;
    bool bilinear;
    bool block_align;
    bool brute_force;
    bool rotate_charts_to_axis;
    bool rotate_charts;
} XatlasPackOptionsC;

typedef bool (*XatlasProgressFn)(int32_t category, int32_t progress, void *user_data);

struct ProgressBridge {
    XatlasProgressFn fn;
    void *user_data;
};

static bool bridge_progress(xatlas::ProgressCategory cat, int progress, void *user_data) {
    auto *b = static_cast<ProgressBridge *>(user_data);
    if (!b || !b->fn) return true;
    return b->fn(static_cast<int32_t>(cat), static_cast<int32_t>(progress), b->user_data);
}

void *xa_create() {
    return static_cast<void *>(xatlas::Create());
}

void xa_destroy(void *atlas_ptr) {
    if (atlas_ptr) {
        xatlas::Destroy(static_cast<xatlas::Atlas *>(atlas_ptr));
    }
}

int32_t xa_add_mesh(void *atlas_ptr, const XatlasMeshDeclC *decl, uint32_t mesh_count_hint) {
    if (!atlas_ptr || !decl) return 1;
    xatlas::MeshDecl d;
    d.vertexPositionData = decl->vertex_position_data;
    d.vertexNormalData = decl->vertex_normal_data;
    d.vertexUvData = decl->vertex_uv_data;
    d.indexData = decl->index_data;
    d.faceIgnoreData = decl->face_ignore_data;
    d.faceMaterialData = decl->face_material_data;
    d.vertexCount = decl->vertex_count;
    d.vertexPositionStride = decl->vertex_position_stride;
    d.vertexNormalStride = decl->vertex_normal_stride;
    d.vertexUvStride = decl->vertex_uv_stride;
    d.indexCount = decl->index_count;
    d.indexFormat = xatlas::IndexFormat::UInt32;
    auto err = xatlas::AddMesh(static_cast<xatlas::Atlas *>(atlas_ptr), d, mesh_count_hint);
    return static_cast<int32_t>(err);
}

int32_t xa_add_uv_mesh(void *atlas_ptr, const XatlasUvMeshDeclC *decl) {
    if (!atlas_ptr || !decl) return 1;
    xatlas::UvMeshDecl d;
    d.vertexUvData = decl->vertex_uv_data;
    d.indexData = decl->index_data;
    d.faceMaterialData = decl->face_material_data;
    d.vertexCount = decl->vertex_count;
    d.vertexStride = decl->vertex_stride;
    d.indexCount = decl->index_count;
    d.indexFormat = xatlas::IndexFormat::UInt32;
    auto err = xatlas::AddUvMesh(static_cast<xatlas::Atlas *>(atlas_ptr), d);
    return static_cast<int32_t>(err);
}

void xa_generate(
    void *atlas_ptr,
    const XatlasChartOptionsC *chart_opts,
    const XatlasPackOptionsC *pack_opts,
    XatlasProgressFn progress_fn,
    void *user_data
) {
    if (!atlas_ptr) return;
    auto *atlas = static_cast<xatlas::Atlas *>(atlas_ptr);

    xatlas::ChartOptions co;
    if (chart_opts) {
        co.maxChartArea = chart_opts->max_chart_area;
        co.maxBoundaryLength = chart_opts->max_boundary_length;
        co.normalDeviationWeight = chart_opts->normal_deviation_weight;
        co.roundnessWeight = chart_opts->roundness_weight;
        co.straightnessWeight = chart_opts->straightness_weight;
        co.normalSeamWeight = chart_opts->normal_seam_weight;
        co.textureSeamWeight = chart_opts->texture_seam_weight;
        co.maxCost = chart_opts->max_cost;
        co.maxIterations = chart_opts->max_iterations;
        co.useInputMeshUvs = chart_opts->use_input_mesh_uvs;
        co.fixWinding = chart_opts->fix_winding;
    }

    xatlas::PackOptions po;
    if (pack_opts) {
        po.maxChartSize = pack_opts->max_chart_size;
        po.padding = pack_opts->padding;
        po.texelsPerUnit = pack_opts->texels_per_unit;
        po.resolution = pack_opts->resolution;
        po.bilinear = pack_opts->bilinear;
        po.blockAlign = pack_opts->block_align;
        po.bruteForce = pack_opts->brute_force;
        po.rotateChartsToAxis = pack_opts->rotate_charts_to_axis;
        po.rotateCharts = pack_opts->rotate_charts;
    }

    ProgressBridge bridge{progress_fn, user_data};
    if (progress_fn) {
        xatlas::SetProgressCallback(atlas, bridge_progress, &bridge);
    } else {
        xatlas::SetProgressCallback(atlas, nullptr, nullptr);
    }

    xatlas::Generate(atlas, co, po);
    xatlas::SetProgressCallback(atlas, nullptr, nullptr);
}

void xa_pack_only(
    void *atlas_ptr,
    const XatlasPackOptionsC *pack_opts,
    XatlasProgressFn progress_fn,
    void *user_data
) {
    if (!atlas_ptr) return;
    auto *atlas = static_cast<xatlas::Atlas *>(atlas_ptr);

    xatlas::PackOptions po;
    if (pack_opts) {
        po.maxChartSize = pack_opts->max_chart_size;
        po.padding = pack_opts->padding;
        po.texelsPerUnit = pack_opts->texels_per_unit;
        po.resolution = pack_opts->resolution;
        po.bilinear = pack_opts->bilinear;
        po.blockAlign = pack_opts->block_align;
        po.bruteForce = pack_opts->brute_force;
        po.rotateChartsToAxis = pack_opts->rotate_charts_to_axis;
        po.rotateCharts = pack_opts->rotate_charts;
    }

    ProgressBridge bridge{progress_fn, user_data};
    if (progress_fn) {
        xatlas::SetProgressCallback(atlas, bridge_progress, &bridge);
    } else {
        xatlas::SetProgressCallback(atlas, nullptr, nullptr);
    }

    xatlas::PackCharts(atlas, po);
    xatlas::SetProgressCallback(atlas, nullptr, nullptr);
}

uint32_t xa_atlas_width(const void *atlas_ptr) {
    if (!atlas_ptr) return 0;
    return static_cast<const xatlas::Atlas *>(atlas_ptr)->width;
}

uint32_t xa_atlas_height(const void *atlas_ptr) {
    if (!atlas_ptr) return 0;
    return static_cast<const xatlas::Atlas *>(atlas_ptr)->height;
}

uint32_t xa_atlas_count(const void *atlas_ptr) {
    if (!atlas_ptr) return 0;
    return static_cast<const xatlas::Atlas *>(atlas_ptr)->atlasCount;
}

uint32_t xa_chart_count(const void *atlas_ptr) {
    if (!atlas_ptr) return 0;
    return static_cast<const xatlas::Atlas *>(atlas_ptr)->chartCount;
}

uint32_t xa_mesh_count(const void *atlas_ptr) {
    if (!atlas_ptr) return 0;
    return static_cast<const xatlas::Atlas *>(atlas_ptr)->meshCount;
}

uint32_t xa_mesh_vertex_count(const void *atlas_ptr, uint32_t mesh_idx) {
    if (!atlas_ptr) return 0;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return 0;
    return a->meshes[mesh_idx].vertexCount;
}

void xa_mesh_copy_vertices(const void *atlas_ptr, uint32_t mesh_idx, XatlasVertexC *out_buf) {
    if (!atlas_ptr || !out_buf) return;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return;
    const auto &m = a->meshes[mesh_idx];
    for (uint32_t i = 0; i < m.vertexCount; ++i) {
        out_buf[i].atlas_index = m.vertexArray[i].atlasIndex;
        out_buf[i].chart_index = m.vertexArray[i].chartIndex;
        out_buf[i].uv[0] = m.vertexArray[i].uv[0];
        out_buf[i].uv[1] = m.vertexArray[i].uv[1];
        out_buf[i].xref = m.vertexArray[i].xref;
    }
}

uint32_t xa_mesh_index_count(const void *atlas_ptr, uint32_t mesh_idx) {
    if (!atlas_ptr) return 0;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return 0;
    return a->meshes[mesh_idx].indexCount;
}

const uint32_t *xa_mesh_indices(const void *atlas_ptr, uint32_t mesh_idx) {
    if (!atlas_ptr) return nullptr;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return nullptr;
    return a->meshes[mesh_idx].indexArray;
}

uint32_t xa_mesh_chart_count(const void *atlas_ptr, uint32_t mesh_idx) {
    if (!atlas_ptr) return 0;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return 0;
    return a->meshes[mesh_idx].chartCount;
}

void xa_mesh_copy_charts(const void *atlas_ptr, uint32_t mesh_idx, XatlasChartInfoC *out_buf) {
    if (!atlas_ptr || !out_buf) return;
    const auto *a = static_cast<const xatlas::Atlas *>(atlas_ptr);
    if (mesh_idx >= a->meshCount) return;
    const auto &m = a->meshes[mesh_idx];
    for (uint32_t i = 0; i < m.chartCount; ++i) {
        out_buf[i].atlas_index = m.chartArray[i].atlasIndex;
        out_buf[i].face_count = m.chartArray[i].faceCount;
        out_buf[i].material = m.chartArray[i].material;
    }
}

} // extern "C"
