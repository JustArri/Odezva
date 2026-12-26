// The coupling of the fine box (`ff`) and the coarse grid (`cf`) on the
// GPU, as `coupling.rs` steps it on the CPU. Each kernel takes one list.

@group(0) @binding(0) var<storage, read_write> ff: array<f32>;
@group(0) @binding(1) var<storage, read_write> cf: array<f32>;
@group(0) @binding(2) var<storage, read> list: array<u32>;
@group(0) @binding(3) var<storage, read> weight: array<f32>;
@group(0) @binding(4) var<storage, read_write> before: array<f32>;
@group(0) @binding(5) var<storage, read_write> pull: array<f32>;
// In the PML, the stretched groups' ψ: the surface's, then the hanging
// edges'.
@group(0) @binding(6) var<storage, read_write> psi: array<f32>;

{CONSTANTS}

// The coarse H the box covers, held at 0; then the coarse surface's E
// before the coarse update, which leaves the H alone.
@compute @workgroup_size(64)
fn after_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < CH {
        cf[list[CH_AT + id.x]] = 0.0;
    } else if id.x < CH + NS {
        let k = id.x - CH;
        before[k] = cf[list[S_INDEX_AT + k]];
    }
}

// Each fine edge of the surface: its fine faces' Cᵀ M_ν b.
@compute @workgroup_size(64)
fn sums(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < NH {
        var sum = 0.0;
        for (var j = list[H_FACE_START_AT + id.x]; j < list[H_FACE_START_AT + id.x + 1u]; j++) {
            sum += weight[H_FACE_W_AT + j] * ff[list[H_FACE_AT + j]];
        }
        for (var g = list[H_GROUP_START_AT + id.x]; g < list[H_GROUP_START_AT + id.x + 1u]; g++) {
            var part = 0.0;
            for (var j = list[H_GFACE_START_AT + g]; j < list[H_GFACE_START_AT + g + 1u]; j++) {
                part += weight[H_GFACE_W_AT + j] * ff[list[H_GFACE_AT + j]];
            }
            part *= weight[H_GI_AT + g];
            let p = weight[H_GB_AT + g] * psi[NGS + g] + weight[H_GC_AT + g] * part;
            psi[NGS + g] = p;
            sum += part + p;
        }
        pull[id.x] = sum;
    }
}

// The coarse surface's E, from its value before the update. The coarse E
// inside the box needs no hold: every H around it is held at 0.
@compute @workgroup_size(64)
fn surface(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < NS {
        var sum = 0.0;
        for (var j = list[S_FACE_START_AT + id.x]; j < list[S_FACE_START_AT + id.x + 1u]; j++) {
            sum += weight[S_FACE_W_AT + j] * cf[list[S_FACE_AT + j]];
        }
        for (var g = list[S_GROUP_START_AT + id.x]; g < list[S_GROUP_START_AT + id.x + 1u]; g++) {
            var part = 0.0;
            for (var j = list[S_GFACE_START_AT + g]; j < list[S_GFACE_START_AT + g + 1u]; j++) {
                part += weight[S_GFACE_W_AT + j] * cf[list[S_GFACE_AT + j]];
            }
            part *= weight[S_GI_AT + g];
            let p = weight[S_GB_AT + g] * psi[g] + weight[S_GC_AT + g] * part;
            psi[g] = p;
            sum += part + p;
        }
        for (var j = list[S_LINK_START_AT + id.x]; j < list[S_LINK_START_AT + id.x + 1u]; j++) {
            sum += weight[S_LINK_W_AT + j] * pull[list[S_LINK_AT + j]];
        }
        cf[list[S_INDEX_AT + id.x]] = weight[S_KEEP_AT + id.x] * before[id.x]
            + weight[S_FACTOR_AT + id.x] * sum;
    }
}

// The fine surface's E, interpolated from the coarse.
@compute @workgroup_size(64)
fn set_fine(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < NH {
        var value = 0.0;
        for (var j = list[H_LINK_START_AT + id.x]; j < list[H_LINK_START_AT + id.x + 1u]; j++) {
            value += weight[H_LINK_W_AT + j] * cf[list[S_INDEX_AT + list[H_LINK_AT + j]]];
        }
        ff[list[H_INDEX_AT + id.x]] = value;
    }
}
