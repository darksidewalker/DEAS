//! Host memory admission tests. The regression anchor is the measured 2026-11-19 incident case
//! (docs/VERIFICATION.md#p-02-residency-verdict): 42.54 GiB of model files, +43.6 GiB measured
//! growth with streaming ON, and the pixel buffers the non-streaming path adds on top.

use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};

const GIB_F: f64 = 1024.0 * 1024.0 * 1024.0;

fn gib(bytes: u64) -> f64 {
    bytes as f64 / GIB_F
}

/// Sparse files: the apparent size is what the estimator reads, and nothing hits the disk.
/// Sparse files: the apparent size is what the estimator reads, and nothing hits the disk.
fn sparse(dir: &Path, name: &str, len: u64) -> u64 {
    if let Some(parent) = Path::new(name).parent() {
        std::fs::create_dir_all(dir.join(parent)).unwrap();
    }
    let path = dir.join(name);
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(len).unwrap();
    len
}

fn headroom(available_gib: f64) -> Option<Headroom> {
    Some(Headroom {
        available_bytes: (available_gib * GIB_F) as u64,
        total_bytes: (61.7 * GIB_F) as u64,
        swap_free_bytes: (90.0 * GIB_F) as u64,
        swap_total_bytes: (94.8 * GIB_F) as u64,
    })
}

/// The six files the reported H3 Hi-Res 2K job loads, at their exact on-disk byte counts from
/// the reference library (42.54 GiB total, measured 2026-11-19). Graph names are written the way
/// ComfyUI lists them - category-relative - so the resolver must find them under the category
/// folders, which is what the reference layout does.
const INCIDENT_MODELS: [(&str, &str, u64); 6] = [
    (
        "MiniMaxH3/dasiwa_minimax_h3_ref2va_v5xs_pruned_graviton_turbo_int8_row-wise_convrot_runtime_mixed.safetensors",
        "diffusion_models/MiniMaxH3/dasiwa_minimax_h3_ref2va_v5xs_pruned_graviton_turbo_int8_row-wise_convrot_runtime_mixed.safetensors",
        20_967_669_120,
    ),
    (
        "qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
        "text_encoders/qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
        15_687_142_551,
    ),
    (
        "MiniMaxH3/minimax_h3_video_vae_fp16.safetensors",
        "vae/MiniMaxH3/minimax_h3_video_vae_fp16.safetensors",
        5_207_808_496,
    ),
    (
        "MiniMaxH3/open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors",
        "loras/MiniMaxH3/open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors",
        2_521_307_384,
    ),
    (
        "minimax_h3_latent_upscale_3d_conv_v1_bf16.safetensors",
        "latent_upscale_models/minimax_h3_latent_upscale_3d_conv_v1_bf16.safetensors",
        690_592_992,
    ),
    (
        "MiniMaxH3/minimax_h3_audio_vae_fp32.safetensors",
        "vae/MiniMaxH3/minimax_h3_audio_vae_fp32.safetensors",
        605_254_808,
    ),
];
const INCIDENT_TOTAL: u64 = 45_679_775_351;

fn incident_graph() -> serde_json::Value {
    json!({
        "1": {"class_type":"CheckpointLoaderSimple","widgets_values":[INCIDENT_MODELS[0].0]},
        "2": {"class_type":"CLIPLoader","inputs":{"clip_name":INCIDENT_MODELS[1].0}},
        "3": {"class_type":"VAELoader","inputs":{"vae_name":INCIDENT_MODELS[2].0}},
        "4": {"class_type":"LoraLoader","inputs":{"lora_name":INCIDENT_MODELS[3].0}},
        "5": {"class_type":"DAESIWAH3LatentUpscale","inputs":{"model":INCIDENT_MODELS[4].0}},
        "6": {"class_type":"VAELoader","inputs":{"vae_name":INCIDENT_MODELS[5].0}},
        // The same text encoder loaded by a second node must not count twice.
        "7": {"class_type":"ConditioningAdvanced","inputs":{"clip":INCIDENT_MODELS[1].0}},
        "8": {"class_type":"SaveVideo","inputs":{"filename_prefix":"acceptance/session"}},
        "9": {"class_type":"LoadImage","inputs":{"image":"reference/acceptance-a.png"}}
    })
}

/// The reported job: 362 frames at 736x928, 3D latent upscale to the 1440x1824 2K target.
fn incident_intent(stream: bool) -> serde_json::Value {
    let mut intent = json!({
        "recipeId": "video-generation", "family": "minimax-h3", "version": 1.0,
        "frames": 362, "frameRate": 24, "width": 736, "height": 928,
        "latentUpscale": {"model": INCIDENT_MODELS[4].0, "scale": 1.9565217391304348,
                          "steps": 4, "denoise": 0.4,
                          "advanced": {"spatialTiling": true}},
        "h3": {"continuity": {"outputMode": "full"}},
        "output": {"container": "MP4"}
    });
    if stream {
        intent["streamDecode"] = json!(true);
    }
    intent
}

#[test]
fn incident_model_footprint_counts_each_file_once() {
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let estimate = footprint(
        &incident_graph(),
        &incident_intent(true),
        &[root.path().into()],
    );
    assert_eq!(
        estimate.model_files, 6,
        "the shared text encoder must count once"
    );
    assert_eq!(
        estimate.model_bytes, INCIDENT_TOTAL,
        "must equal the measured 42.54 GiB graph total"
    );
    assert!((gib(estimate.model_bytes) - 42.54).abs() < 0.01);
    assert_eq!(estimate.unresolved_models, 0);
}

#[test]
fn non_streaming_path_estimates_both_pixel_batches() {
    // 362 frames at 736x928 = 2.763 GiB and at 1440x1824 = 10.626 GiB (float32 RGB), the exact
    // numbers recorded for the reported job.
    let expected = 362u64 * 12 * (736 * 928 + 1440 * 1824);
    let estimate = pixel_batches(&incident_intent(false), true);
    assert_eq!(estimate, expected);
    assert!(
        (gib(estimate) - 13.39).abs() < 0.02,
        "got {} GiB",
        gib(estimate)
    );
}

#[test]
fn relay_vsr_adds_its_scaled_output_batch_after_any_latent_upscale() {
    // H3 768x1344, 241 frames, RelayVSR x2: the decode output is 1536x2688 float32 RGB (~11.1 GiB).
    let plain = json!({"recipeId":"video-generation","frames":241,"width":768,"height":1344,
        "videoPost":{"relayVsr":{"scale":2,"model":"m.safetensors","vae":"v.safetensors"}}});
    assert_eq!(
        pixel_batches(&plain, true),
        241 * 12 * (768 * 1344 + 1536 * 2688)
    );
    // After the incident's latent upscale the x4 output scales the upscaled batch.
    let mut upscaled = incident_intent(false);
    upscaled["videoPost"] =
        json!({"relayVsr":{"scale":4,"model":"m.safetensors","vae":"v.safetensors"}});
    assert_eq!(
        pixel_batches(&upscaled, true),
        362 * 12 * (736 * 928 + 1440 * 1824 + 1440 * 4 * 1824 * 4)
    );
}

#[test]
fn streaming_decode_removes_the_pixel_buffers_from_the_estimate() {
    let stream = incident_intent(true);
    assert!(crate::jobs_video::stream_decode(&stream));
    let root = tempfile::tempdir().unwrap();
    let estimate = footprint(&incident_graph(), &stream, &[root.path().into()]);
    assert_eq!(
        estimate.pixel_bytes, 0,
        "the bounded path does not hold full RGB batches"
    );
    assert!(estimate.bounded_decode);
    let plan = incident_intent(false);
    assert!(!crate::jobs_video::stream_decode(&plan));
    assert!(footprint(&incident_graph(), &plan, &[root.path().into()]).pixel_bytes > 0);
}

#[test]
fn the_measured_case_fits_with_streaming_and_does_not_without() {
    // The session that produced the verdict started with 52.9 GiB available.
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let roots: Vec<PathBuf> = vec![root.path().into()];
    let fit = admission_with(
        Mode::Block,
        headroom(52.9),
        &incident_graph(),
        &incident_intent(true),
        &roots,
    );
    assert_eq!(
        fit,
        Decision::Proceed,
        "42.5 GiB + 2 GiB fits under 52.9 GiB"
    );
    let over = admission_with(
        Mode::Block,
        headroom(52.9),
        &incident_graph(),
        &incident_intent(false),
        &roots,
    );
    assert!(
        matches!(over, Decision::Refused(_)),
        "42.5 + 13.4 GiB must not start in 52.9 GiB: {over:?}"
    );
    // The same streaming job on the busy desktop measured in this session (1.4-2.8 GiB free).
    let tight = admission_with(
        Mode::Block,
        headroom(2.8),
        &incident_graph(),
        &incident_intent(true),
        &roots,
    );
    assert!(
        matches!(tight, Decision::Refused(_)),
        "no headroom left at all: {tight:?}"
    );
}

#[test]
fn refusal_says_what_to_change_and_warn_names_the_override() {
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let roots: Vec<PathBuf> = vec![root.path().into()];
    let refused = admission_with(
        Mode::Block,
        headroom(52.9),
        &incident_graph(),
        &incident_intent(false),
        &roots,
    );
    let Decision::Refused(message) = refused else {
        panic!("expected a refusal");
    };
    assert!(message.starts_with("HOST_MEMORY: "));
    assert!(message.contains("full-frame decode buffers"));
    assert!(
        message.contains("Streaming decode"),
        "advice for this job: {message}"
    );
    assert!(message.contains("DEAS_HOST_MEMORY_ADMISSION=warn"));
    assert!(message.contains("page file"));

    let warned = admission_with(
        Mode::Warn,
        headroom(52.9),
        &incident_graph(),
        &incident_intent(false),
        &roots,
    );
    match warned {
        Decision::Tight(text) => assert!(text.contains("Started anyway")),
        other => panic!("warn mode must start with a note: {other:?}"),
    }
    // A job that cannot use the streaming path must not be told to turn it on.
    let image = json!({"recipeId": "image", "family": "illustrious"});
    let Decision::Refused(text) = admission_with(
        Mode::Block,
        headroom(10.0),
        &incident_graph(),
        &image,
        &roots,
    ) else {
        panic!("42.5 GiB of models must not start in 10 GiB");
    };
    assert!(!text.contains("Turn on Streaming decode"), "{text}");
}

#[test]
fn small_jobs_still_start_on_a_pressured_desktop() {
    // Admission must not become a blanket refusal when the desktop, not the job, holds the RAM:
    // a 40 MiB model on a machine with 3.2 GiB free starts. (The first margin implementation used
    // a flat 4 GiB floor and blocked these.)
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    sparse(
        root.path(),
        "diffusion_models/tiny.safetensors",
        40 * 1024 * 1024,
    );
    let graph = json!({"1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "tiny.safetensors"}}});
    let decision = admission_with(
        Mode::Block,
        headroom(3.2),
        &graph,
        &json!({"recipeId": "image", "family": "illustrious"}),
        &[root.path().into()],
    );
    assert_eq!(decision, Decision::Proceed, "{decision:?}");
    // While the same host cannot hold a 44 GiB model set.
    let big = admission_with(
        Mode::Block,
        headroom(3.2),
        &incident_graph(),
        &incident_intent(true),
        &[root.path().into()],
    );
    assert!(matches!(big, Decision::Refused(_)), "{big:?}");
}

#[test]
fn admission_is_off_unless_explicitly_enabled() {
    for value in ["", "off", "OFF", "yes", "on", "1"] {
        assert!(
            mode_from(value) == Mode::Off,
            "{value:?} must leave the check off"
        );
    }
    assert!(mode_from("warn") == Mode::Warn);
    assert!(mode_from(" Block ") == Mode::Block);
}

#[test]
fn off_mode_and_unknown_inputs_never_block() {
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let roots: Vec<PathBuf> = vec![root.path().into()];
    assert_eq!(
        admission_with(
            Mode::Off,
            headroom(0.1),
            &incident_graph(),
            &incident_intent(false),
            &roots
        ),
        Decision::Proceed
    );
    assert_eq!(
        admission_with(
            Mode::Block,
            None,
            &incident_graph(),
            &incident_intent(false),
            &roots
        ),
        Decision::Proceed,
        "no RAM reading (unsupported platform) must not invent a refusal"
    );
    // Unresolvable model names (external backend, moved library) must not invent a model number,
    // but the intent's own pixel buffers are still known - 13.4 GiB does not fit in 0.1 GiB.
    let empty_root = tempfile::tempdir().unwrap();
    let unknown = admission_with(
        Mode::Block,
        headroom(0.1),
        &incident_graph(),
        &incident_intent(false),
        &[empty_root.path().into()],
    );
    match unknown {
        Decision::Refused(message) => {
            assert!(message.contains("0 model files"), "{message}");
            assert!(message.contains("not counted"), "{message}");
        }
        other => panic!("13.4 GiB of known staging in 0.1 GiB free: {other:?}"),
    }
    // Nothing estimable at all (no model files, no full-frame staging): never refuse.
    assert_eq!(
        admission_with(
            Mode::Block,
            headroom(0.1),
            &incident_graph(),
            &json!({"recipeId": "image", "family": "illustrious"}),
            &[empty_root.path().into()]
        ),
        Decision::Proceed
    );
}

#[test]
fn model_names_resolve_with_and_without_their_subfolder() {
    let root = tempfile::tempdir().unwrap();
    sparse(
        root.path(),
        "MiniMaxH3/nested.safetensors",
        (3.0 * GIB_F) as u64,
    );
    sparse(
        root.path(),
        "deep/deeper/bare.safetensors",
        (2.0 * GIB_F) as u64,
    );
    let graph = json!({
        "1": {"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"MiniMaxH3/nested.safetensors"}},
        "2": {"class_type":"VAELoader","inputs":{"vae_name":"bare.safetensors"}},
        "3": {"class_type":"Note","inputs":{"value":"see notes.md for the recipe"}},
        "4": {"class_type":"Missing","inputs":{"model":"MiniMaxH3/absent.safetensors"}}
    });
    let estimate = footprint(&graph, &json!({"recipeId": "image"}), &[root.path().into()]);
    assert_eq!(estimate.model_files, 2);
    assert!((gib(estimate.model_bytes) - 5.0).abs() < 0.01);
    assert_eq!(
        estimate.unresolved_models, 1,
        "a missing reference must be reported, not guessed"
    );
    assert_eq!(
        estimate.pixel_bytes, 0,
        "image recipes hold no full-frame RGB batch"
    );
    let Decision::Tight(line) = admission_with(
        Mode::Warn,
        headroom(1.0),
        &graph,
        &json!({}),
        &[root.path().into()],
    ) else {
        panic!("1 GiB free with 5 GiB of models must warn");
    };
    assert!(
        line.contains("not found in the model folders and not counted"),
        "{line}"
    );
}

/// P-02a automatic activation (owner decision 2026-12-15): the reported incident case is the
/// boundary — the full-path demand (~55.9 GiB: 42.5 GiB of model files + 13.4 GiB of full-frame
/// decode buffers) against 48 GiB available activates the bounded path; the measured 60 GiB
/// reference host keeps the full path. The trigger is the literal pressure point, not the
/// admission margin: need == available keeps, need > available activates.
#[test]
fn auto_bounded_activates_only_under_literal_memory_pressure() {
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let roots = [root.path().to_path_buf()];
    let graph = incident_graph();
    let intent = incident_intent(false);
    let message = auto_bounded(&graph, &intent, &roots, headroom(48.0))
        .expect("the reported case must not fit: the bounded path activates");
    assert!(message.starts_with("HOST_MEMORY:"), "{message}");
    assert!(
        message.contains("bounded streaming decode activates"),
        "{message}"
    );
    assert!(
        message.contains("Stream H3 decode/export control stays"),
        "{message}"
    );
    // The measured reference host (60 GiB available) keeps the full path.
    assert!(auto_bounded(&graph, &intent, &roots, headroom(60.0)).is_none());
    // The boundary itself: need exactly at available keeps, one byte over activates.
    let need = footprint(&graph, &intent, &roots).total_bytes();
    assert!(
        need > (48.0 * GIB_F) as u64,
        "the fixture must be the pressure case"
    );
    let at = Headroom {
        available_bytes: need,
        total_bytes: (64.0 * GIB_F) as u64,
        swap_free_bytes: 0,
        swap_total_bytes: 0,
    };
    assert!(auto_bounded(&graph, &intent, &roots, Some(at)).is_none());
    let over = Headroom {
        available_bytes: need - 1,
        ..at
    };
    assert!(auto_bounded(&graph, &intent, &roots, Some(over)).is_some());
}

/// The explicit control owns the path, the candidate rules bound the automatic path, and an
/// unreadable headroom never invents a switch.
#[test]
fn auto_bounded_respects_the_explicit_control_and_the_candidate_rules() {
    let root = tempfile::tempdir().unwrap();
    for &(_, path, size) in &INCIDENT_MODELS {
        sparse(root.path(), path, size);
    }
    let roots = [root.path().to_path_buf()];
    let graph = incident_graph();
    let available = headroom(1.0); // extreme pressure: every legal case below would fire
                                   // The explicit switch owns the path: automatic activation never second-guesses it.
    assert!(auto_bounded(&graph, &incident_intent(true), &roots, available).is_none());
    // Outside the bounded path's rules (segment export): the full path stays and admission
    // keeps wording its advice as before.
    let mut segment = incident_intent(false);
    segment["h3"]["continuity"]["outputMode"] = json!("segment");
    assert!(auto_bounded(&graph, &segment, &roots, available).is_none());
    // No headroom readable (unreadable memory): never invent a switch.
    assert!(auto_bounded(&graph, &incident_intent(false), &roots, None).is_none());
}

/// P-02b2: LTX rides the same policy - every full-timeline row is a candidate (no latent
/// upscale required), segment export is not, and the Logs line names the family's control.
#[test]
fn auto_bounded_covers_ltx_full_timeline_rows() {
    let root = tempfile::tempdir().unwrap(); // no model files: the pixel batch alone must fire
    let roots = [root.path().to_path_buf()];
    let ltx_intent = json!({
        "recipeId": "video-generation", "family": "ltx-2", "version": 1.0,
        "frames": 362, "frameRate": 24, "width": 736, "height": 928,
        "output": {"container": "MP4"},
        "ltx": {"textProjection": "ltx-2.3_text_projection_bf16.safetensors"}
    });
    let message = auto_bounded(&json!({}), &ltx_intent, &roots, headroom(0.5))
        .expect("the pixel batch alone exceeds the available RAM: the bounded path activates");
    assert!(
        message.contains("Stream LTX decode/export control stays"),
        "{message}"
    );
    // Segment export stays on the full path: the pack's crop/audio wiring owns those rows.
    let mut segment = ltx_intent.clone();
    segment["ltx"] = json!({"continuity": {"outputMode": "segment"}});
    assert!(auto_bounded(&json!({}), &segment, &roots, headroom(0.5)).is_none());
}

/// P-02c2: Wan rides the same policy - every full-timeline row is a candidate (wan has no latent
/// upscale and no continuity), and the Logs line names the family's control.
#[test]
fn auto_bounded_covers_wan_full_timeline_rows() {
    let root = tempfile::tempdir().unwrap(); // no model files: the pixel batch alone must fire
    let roots = [root.path().to_path_buf()];
    let wan_intent = json!({
        "recipeId": "video-generation", "family": "wan", "version": 1.0,
        "frames": 362, "frameRate": 24, "width": 736, "height": 928,
        "output": {"container": "MP4"}
    });
    let message = auto_bounded(&json!({}), &wan_intent, &roots, headroom(0.5))
        .expect("the pixel batch alone exceeds the available RAM: the bounded path activates");
    assert!(
        message.contains("Stream Wan decode/export control stays"),
        "{message}"
    );
    // A whole-clip chain (RTX) keeps wan on the full path; a streamable one (P-02d) rides the
    // policy with the streamed post-processing output.
    let mut posted = wan_intent.clone();
    posted["videoPost"] = json!({"rtx":{"denoise":"High"}});
    assert!(auto_bounded(&json!({}), &posted, &roots, headroom(0.5)).is_none());
    posted["videoPost"] = json!({"upscaleModel":"2x.safetensors"});
    let message = auto_bounded(&json!({}), &posted, &roots, headroom(0.5)).unwrap();
    assert!(
        message.contains("streamed post-processing output (P-02d)"),
        "{message}"
    );
}

/// P-02d: the incident of 2026-12-16 (H3 + RelayVSR x2 at 1216x704x192): the whole-clip estimate
/// counts RelayVSR's float output batch; the streamed chain keeps only the house decode.
#[test]
fn streamed_post_chain_drops_only_the_processed_batch_from_the_estimate() {
    let root = tempfile::tempdir().unwrap();
    let roots = [root.path().to_path_buf()];
    let mut intent = json!({
        "recipeId": "video-generation", "family": "minimax-h3", "version": 1.0,
        "frames": 192, "frameRate": 24, "width": 1216, "height": 704,
        "output": {"container": "MP4"},
        "videoPost": {"relayVsr": {"scale": 2, "model": "r.safetensors", "vae": "f.safetensors"}}
    });
    let decode: u64 = 192 * 1216 * 704 * 12;
    let processed: u64 = 192 * 2432 * 1408 * 12;
    assert_eq!(
        footprint(&json!({}), &intent, &roots).pixel_bytes,
        decode + processed
    );
    let message = auto_bounded(&json!({}), &intent, &roots, headroom(2.0))
        .expect("7.9 GiB of RelayVSR output does not fit in 2 GiB");
    assert!(
        message.contains("streamed post-processing output (P-02d)"),
        "{message}"
    );
    intent["streamDecode"] = json!(true);
    let streamed = footprint(&json!({}), &intent, &roots);
    assert_eq!(
        streamed.pixel_bytes, decode,
        "the decode stays, the processed batch is streamed"
    );
    assert!(streamed.bounded_decode);
    // The explicit control owns the path: no second activation.
    assert!(auto_bounded(&json!({}), &intent, &roots, headroom(0.1)).is_none());
}

/// Never invent a switch when nothing resolved; a pixel batch alone is still a real demand the
/// bounded path removes.
#[test]
fn auto_bounded_never_fires_when_nothing_resolved() {
    let root = tempfile::tempdir().unwrap(); // no model files under it
    let roots = [root.path().to_path_buf()];
    let mut intent = incident_intent(false);
    intent["frames"] = json!(0); // no pixel batch either
    assert!(auto_bounded(&json!({}), &intent, &roots, headroom(0.5)).is_none());
    // Models unresolved but the intent's pixel batch exceeds what is available: the bounded
    // path is exactly what removes those buffers, so it activates.
    assert!(auto_bounded(&json!({}), &incident_intent(false), &roots, headroom(0.5)).is_some());
}

/// Owner decision 2026-12-25: LTX 2.5 streams its decode when the clip does not fit on the card.
#[test]
fn ltx_25_streams_by_itself_when_the_clip_does_not_fit_on_the_card() {
    let clip = |frames: u64| {
        json!({"recipeId":"video-generation","family":"ltx-2","version":1,"frames":frames,"frameRate":24,
            "width":1280,"height":704,"output":{"container":"MP4"},"ltx":{"audioVae":"a.safetensors"}})
    };
    let card = |gb: u64| Some(gb * GIB);
    // Measured: 97 frames decode whole on a 32 GB card, 241 do not; 97 fail with 7 GB free.
    assert!(ltx25_vram_bounded(&clip(97), card(32)).is_none());
    assert!(ltx25_vram_bounded(&clip(241), card(32)).is_some());
    let line = ltx25_vram_bounded(&clip(97), card(8)).unwrap();
    assert!(line.contains("97 LTX 2.5 frames at 1280x704"), "{line}");
    assert!(ltx25_vram_bounded(&clip(97), card(16)).is_some());
    assert!(
        ltx25_vram_bounded(&clip(97), None).is_none(),
        "unknown card"
    );
    let with = |key: &str, value: Value| {
        let mut intent = clip(241);
        intent[key] = value;
        intent
    };
    for (intent, why) in [
        (with("streamDecode", json!(true)), "already on"),
        (
            with("videoPost", json!({"upscaleModel":"2x.safetensors"})),
            "decodes whole either way",
        ),
        (
            with("ltx", json!({"textProjection":"p.safetensors"})),
            "LTX 2.3 decodes in windows anyway",
        ),
        (
            with("ltx", json!({"continuity":{"outputMode":"segment"}})),
            "segment export",
        ),
    ] {
        assert!(ltx25_vram_bounded(&intent, card(8)).is_none(), "{why}");
    }
}
