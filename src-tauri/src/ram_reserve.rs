//! Pre-stage RAM reserve (owner decision 2026-12-16, after the H3 + RelayVSR oomd incident).
//!
//! ComfyUI checks RAM headroom only between nodes, so a stage that allocates a whole video inside one
//! node (RelayVSR `VSRDecode`, a model upscale, the H3 full decode) can drive the host into swap
//! before anything is freed. When the backend lists the DEAS adapter node, prepare routes the input of
//! each such stage through `DEAS_RamReserve` (`ram_reserve.py`), which sizes the coming allocation
//! and releases idle model pins / old cache first while sparing the stage's own model. The video
//! savers get their own `free_memory_if_needed` reclaim. Graph semantics are unchanged: the node is a
//! pass-through and is inserted only at prepare, so compiled graphs and their tests stay exact.

use serde_json::{json, Value};

pub(crate) const NODE: &str = "DEAS_RamReserve";
/// The reserve on a decoder's `vae` edge; its own node, so an older adapter is never sent its inputs.
pub(crate) const DECODE_NODE: &str = "DEAS_RamReserveDecode";
const SAVER: &str = "DaSiWa_EnhancedVideoCombine";
/// Float32 RGB, the intermediate dtype unless `--fp16-intermediates` (then the reserve over-asks 2x).
const RGB_F32: u64 = 3 * 4;

/// Frames a video intent decodes: `frames`, else duration x fps.
fn frames(intent: &Value) -> Option<u64> {
    intent["frames"].as_u64().or_else(|| {
        let seconds = intent["durationSeconds"]
            .as_f64()
            .or_else(|| intent["h3"]["durationSeconds"].as_f64())?;
        let fps = intent["frameRate"].as_f64()?;
        (seconds > 0.0 && fps > 0.0).then(|| (seconds * fps).ceil() as u64 + 1)
    })
}

/// Upscale factor of a RelayVSR decoder from its file name (`…_x4_…`), x2 otherwise.
fn relay_scale(graph: &Value, vae: &Value) -> u64 {
    let name = vae
        .as_array()
        .and_then(|link| link.first())
        .and_then(Value::as_str)
        .and_then(|id| graph[id]["inputs"]["vae_name"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("x4") {
        4
    } else {
        2
    }
}

/// Insert the reserve before the large stages of a compiled video graph and arm the savers' own
/// RAM reclaim. Idempotent; a no-op for graphs without those stages.
/// `decode_reserve`: the backend lists [`DECODE_NODE`].
pub(crate) fn apply(graph: &mut Value, intent: &Value, decode_reserve: bool) {
    let Some(nodes) = graph.as_object() else {
        return;
    };
    if nodes
        .values()
        .any(|n| n["class_type"] == NODE || n["class_type"] == DECODE_NODE)
    {
        return;
    }
    let mut inserts = Vec::new();
    for (id, node) in nodes {
        let inputs = &node["inputs"];
        let plan = match node["class_type"].as_str() {
            Some("VSRDecode") => Some((
                "samples",
                json!({"value":inputs["samples"],"extra_bytes":0,"images":inputs["images"],
                    "scale":relay_scale(graph, &inputs["vae"]),"keep":inputs["vae"]}),
            )),
            Some("ImageUpscaleWithModel") => Some((
                "image",
                // The model's factor is unknown here; 4 covers the common 2x/4x upscalers.
                json!({"value":inputs["image"],"extra_bytes":0,"images":inputs["image"],"scale":4,
                    "keep":inputs["upscale_model"]}),
            )),
            Some("DaSiWaH3ContinuitySegmentDecode") => {
                // D6 (2026-12-17): the pack's segment validator (h3_continuity/
                // validation.py::render_latent) walks the SegmentDecode's `latent`
                // edge and accepts ONLY SegmentPrepare-direct or a
                // TiledUpscale/Hi-Res-Regenerate hop through it. A DEAS_RamReserve
                // pass-through there is none of those, so a legal segment graph fails
                // the pack's OWN validation at the Director Guide ("Wire Segment
                // Prepare.render_latent and segment_context ... to one Segment
                // Decode.") - segment mode died at the Guide while full mode (which
                // never runs that check) rendered and auto-joined fine. On a
                // segment-output row the latent edge therefore stays
                // SegmentPrepare-direct; the full-timeline row keeps its reserve
                // byte-for-byte (its validator leg never sees the edge).
                // The segment row reserves on its `vae` edge instead, which no validator
                // reads; the latent only sizes the decode and makes the reserve wait for
                // it. Segment Decode crops with a clone, so two copies are resident.
                let (w, h) = (intent["width"].as_u64(), intent["height"].as_u64());
                if intent["h3"]["continuity"]["outputMode"].as_str() == Some("segment") {
                    let requested = match (w, h, frames(intent)) {
                        (Some(w), Some(h), Some(f)) => w * h * f * RGB_F32,
                        _ => 0,
                    };
                    decode_reserve.then(|| {
                        (
                            "vae",
                            json!({"vae":inputs["vae"],"latent":inputs["latent"],
                                "extra_bytes":requested,"copies":2}),
                        )
                    })
                } else {
                    match (w, h, frames(intent)) {
                        (Some(w), Some(h), Some(f)) if f > 1 => Some((
                            "latent",
                            json!({"value":inputs["latent"],"extra_bytes":w * h * f * RGB_F32,
                                "keep":inputs["vae"]}),
                        )),
                        _ => None,
                    }
                }
            }
            _ => None,
        };
        if let Some((input, reserve)) = plan {
            if inputs[input].is_array() {
                inserts.push((id.clone(), input, reserve));
            }
        }
    }
    let nodes = graph.as_object_mut().expect("checked above");
    for (id, input, inputs) in inserts {
        let reserve_id = format!("RR{id}");
        nodes.insert(
            reserve_id.clone(),
            json!({"class_type":if input == "vae" { DECODE_NODE } else { NODE },"inputs":inputs}),
        );
        nodes.get_mut(&id).expect("listed above")["inputs"][input] = json!([reserve_id, 0]);
    }
    for node in nodes.values_mut() {
        if node["class_type"] == SAVER {
            node["inputs"]["free_memory_if_needed"] = json!(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay_graph() -> Value {
        json!({
            "SD":{"class_type":"DaSiWaH3ContinuitySegmentDecode","inputs":{"latent":["SP",0],"vae":["V",0],"audio_vae":["AV",0],"context":["SP",1]}},
            "RVV":{"class_type":"VAELoader","inputs":{"vae_name":"relayvsr_flash_vae_x2_fp32.safetensors"}},
            "RVD":{"class_type":"VSRDecode","inputs":{"vae":["RVV",0],"samples":["RVK",0],"images":["SD",0],"detail":0.9}},
            "7":{"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{"images":["PG",0]}},
            "B7":{"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{"images":["SD",0]}}
        })
    }

    #[test]
    fn large_stages_get_a_pass_through_reserve_that_spares_their_model() {
        let mut g = relay_graph();
        let intent = json!({"width":1216,"height":704,"frames":192});
        apply(&mut g, &intent, true);
        assert_eq!(g["RVD"]["inputs"]["samples"], json!(["RRRVD", 0]));
        assert_eq!(
            g["RRRVD"],
            json!({"class_type":NODE,"inputs":{"value":["RVK",0],"extra_bytes":0,"images":["SD",0],"scale":2,"keep":["RVV",0]}})
        );
        assert_eq!(g["SD"]["inputs"]["latent"], json!(["RRSD", 0]));
        assert_eq!(g["RRSD"]["inputs"]["value"], json!(["SP", 0]));
        assert_eq!(g["RRSD"]["inputs"]["keep"], json!(["V", 0]));
        assert_eq!(
            g["RRSD"]["inputs"]["extra_bytes"],
            json!(1216u64 * 704 * 192 * 12)
        );
        assert_eq!(g["7"]["inputs"]["free_memory_if_needed"], true);
        assert_eq!(g["B7"]["inputs"]["free_memory_if_needed"], true);
        // Everything else is untouched, and a second pass changes nothing.
        assert_eq!(g["RVD"]["inputs"]["images"], json!(["SD", 0]));
        let once = g.clone();
        apply(&mut g, &intent, true);
        assert_eq!(g, once);
    }

    #[test]
    fn x4_decoder_and_duration_based_frames() {
        let mut g = relay_graph();
        g["RVV"]["inputs"]["vae_name"] = json!("relayvsr_flash_vae_X4.safetensors");
        apply(
            &mut g,
            &json!({"width":64,"height":32,"durationSeconds":2.0,"frameRate":24.0}),
            true,
        );
        assert_eq!(g["RRRVD"]["inputs"]["scale"], 4);
        assert_eq!(
            g["RRSD"]["inputs"]["extra_bytes"],
            json!(64u64 * 32 * 49 * 12)
        );
    }

    #[test]
    fn graphs_without_large_stages_and_unsized_decodes_stay_as_compiled() {
        let mut still = json!({"8":{"class_type":"LoadImage","inputs":{"image":"a.png"}}});
        let before = still.clone();
        apply(&mut still, &json!({}), true);
        assert_eq!(still, before);
        let mut g = relay_graph();
        apply(&mut g, &json!({}), true);
        assert_eq!(
            g["SD"]["inputs"]["latent"],
            json!(["SP", 0]),
            "no size: no reserve"
        );
        assert_eq!(g["RVD"]["inputs"]["samples"], json!(["RRRVD", 0]));
    }

    #[test]
    fn a_segment_output_row_keeps_the_segment_decode_latent_direct() {
        // D6 (2026-12-17): the pack's segment validator (render_latent) accepts only
        // SegmentPrepare-direct or a TiledUpscale/Hi-Res-Regenerate hop on the
        // SegmentDecode's latent edge, so a segment-output row must NOT get a
        // DEAS_RamReserve pass-through there (it made the segment graph fail the
        // pack's own validation at the Guide). The full-timeline row keeps its
        // reserve byte-for-byte.
        let mut seg = relay_graph();
        let seg_intent = json!({"width":1216,"height":704,"frames":192,
                                "h3":{"continuity":{"outputMode":"segment"}}});
        apply(&mut seg, &seg_intent, true);
        assert_eq!(
            seg["SD"]["inputs"]["latent"],
            json!(["SP", 0]),
            "the segment row's latent edge stays SegmentPrepare-direct"
        );
        assert!(
            seg["SD"]["inputs"]["context"] == json!(["SP", 1]),
            "the validator's other edge is untouched"
        );
        assert_eq!(seg["SD"]["inputs"]["vae"], json!(["RRSD", 0]));
        assert_eq!(
            seg["RRSD"],
            json!({"class_type":DECODE_NODE,"inputs":{"vae":["V",0],"latent":["SP",0],"extra_bytes":1216u64 * 704 * 192 * 12,"copies":2}})
        );
        // A backend with the older adapter keeps the compiled graph.
        let mut old = relay_graph();
        apply(&mut old, &seg_intent, false);
        assert_eq!(old["SD"], relay_graph()["SD"]);

        let mut full = relay_graph();
        let full_intent = json!({"width":1216,"height":704,"frames":192,
                                 "h3":{"continuity":{"outputMode":"full"}}});
        apply(&mut full, &full_intent, true);
        assert_eq!(
            full["SD"]["inputs"]["latent"],
            json!(["RRSD", 0]),
            "the full-timeline row keeps its reserve"
        );
        assert_eq!(full["RRSD"]["inputs"]["value"], json!(["SP", 0]));
    }
}
