use super::*;

fn intent() -> Value {
    json!({
        "recipeId":"music-generation","version":1,"family":"ace-music-flash","mode":"t2m",
        "style":"Warm jazz piano","lyrics":"[Verse]\nHello",
        "seed":42,"maxDuration":60.0,"abc":true,
        "checkpoint":"ACE-Music-V1-Flash/ace_music_v1_flash_int8_convrot.safetensors","outputPrefix":"music/flash"
    })
}

#[test]
fn flash_compiles_to_the_official_core_graph() {
    let g = compile(&intent()).unwrap();
    // With the score wired (the official template's default): ABC + plan feed Generate Music.
    assert_eq!(g["1"]["class_type"], "CheckpointLoaderSimple");
    assert_eq!(
        g["1"]["inputs"]["ckpt_name"],
        "ACE-Music-V1-Flash/ace_music_v1_flash_int8_convrot.safetensors"
    );
    assert_eq!(g["M"]["class_type"], "TextEncodeAceMusicFlash");
    assert_eq!(g["M"]["inputs"]["clip"], json!(["1", 1]));
    assert_eq!(g["M"]["inputs"]["duration"], json!(60.0));
    assert_eq!(g["M"]["inputs"]["seed"], json!(42));
    assert_eq!(g["M"]["inputs"]["abc"], json!(["A", 0]));
    assert_eq!(g["M"]["inputs"]["plan"], json!(["A", 1]));
    assert_eq!(g["M"]["inputs"]["plan_mode"], "use supplied plan");
    assert_eq!(g["A"]["class_type"], "AceMusicFlashGenerateABC");
    assert_eq!(g["A"]["inputs"]["clip"], json!(["1", 1]));
    // The core's API validation requires every non-optional input even with a default.
    assert_eq!(g["A"]["inputs"]["max_abc_tokens"], json!(8192));
    // The encoder's real seconds size the latent; the zero-out feeds the negative.
    assert_eq!(g["L"]["class_type"], "EmptyAceMusicFlashLatentAudio");
    assert_eq!(g["L"]["inputs"]["seconds"], json!(["M", 1]));
    assert_eq!(g["Z"]["inputs"]["conditioning"], json!(["M", 0]));
    // Official sampling defaults: ab3, 15 steps, CFG 1, simple, denoise 1.
    assert_eq!(g["S"]["class_type"], "KSampler");
    assert_eq!(g["S"]["inputs"]["latent_image"], json!(["L", 0]));
    assert_eq!(g["S"]["inputs"]["steps"], json!(15));
    assert_eq!(g["S"]["inputs"]["cfg"], json!(1.0));
    assert_eq!(g["S"]["inputs"]["sampler_name"], "ab3");
    assert_eq!(g["S"]["inputs"]["scheduler"], "simple");
    assert_eq!(g["S"]["inputs"]["denoise"], json!(1.0));
    assert_eq!(g["D"]["class_type"], "VAEDecodeAudio");
    assert_eq!(g["7"]["class_type"], "SaveAudioAdvanced");
    assert_eq!(g["7"]["inputs"]["audio"], json!(["D", 0]));
    assert_eq!(g["7"]["inputs"]["format"], "flac");
    assert_eq!(g, compile(&intent()).unwrap());
}

#[test]
fn flash_without_the_score_is_the_fast_route() {
    let mut i = intent();
    i["abc"] = json!(false);
    let g = compile(&i).unwrap();
    assert!(g.get("A").is_none());
    assert_eq!(g["M"]["inputs"]["use_abc"], json!(false));
    assert!(g["M"]["inputs"].get("abc").is_none());
    assert!(g["M"]["inputs"].get("plan").is_none());
    assert!(g["M"]["inputs"].get("plan_mode").is_none());
}

#[test]
fn flash_rejects_cross_family_and_malformed_intents() {
    let mut i = intent();
    i["family"] = json!("ace-step-1-5");
    assert!(compile(&i).is_err());
    i = intent();
    i["mode"] = json!("cover");
    assert!(compile(&i).is_err());
    i = intent();
    i["style"] = json!("   ");
    assert!(compile(&i).is_err());
    // Empty lyrics is instrumental, not an error.
    i = intent();
    i["lyrics"] = json!("");
    assert!(compile(&i).is_ok());
}

#[test]
fn flash_enforces_the_duration_widget_bounds_and_grid() {
    for bad in [0.07, 0.05, 600.01, 601.0, -1.0, 30.05, 0.06] {
        let mut i = intent();
        i["maxDuration"] = json!(bad);
        assert!(compile(&i).is_err(), "{bad} must be rejected");
    }
    for good in [0.08, 0.12, 30.0, 59.96, 600.0] {
        let mut i = intent();
        i["maxDuration"] = json!(good);
        assert!(compile(&i).is_ok(), "{good} must compile");
    }
}

#[test]
fn flash_refuses_prompts_the_core_would_truncate() {
    // The core builds "# Caption\n<style>\n\n# Lyric\n<normalized>\n" (21 overhead characters
    // for single-line texts) and truncates at 4096; DEAS refuses instead.
    let mut i = intent();
    i["style"] = json!("x".repeat(4000));
    i["lyrics"] = json!("y".repeat(75)); // 10+4000+10+75+1 = 4096 exactly
    assert!(compile(&i).is_ok());
    i["lyrics"] = json!("y".repeat(76)); // 4097
    assert!(compile(&i).is_err());
    // Tag-only lyrics normalize to "[Instrumental]" (13 characters) in the formatted prompt.
    let mut i = intent();
    i["style"] = json!("z".repeat(4000));
    i["lyrics"] = json!("[Verse]\n[Chorus]");
    assert!(compile(&i).is_ok()); // 10+4000+10+13+1 = 4034
    i["style"] = json!("z".repeat(4063));
    assert!(compile(&i).is_err()); // 10+4063+10+13+1 = 4097
}

#[test]
fn flash_rejects_unsafe_names_and_legacy_wrapper_records() {
    let mut i = intent();
    i["seed"] = json!(9007199254740992.0f64);
    assert!(compile(&i).is_err());
    i = intent();
    i["checkpoint"] = json!("../escape.safetensors");
    assert!(compile(&i).is_err());
    i = intent();
    i.as_object_mut().unwrap().remove("checkpoint");
    assert!(compile(&i).is_err());
    i = intent();
    i["outputPrefix"] = json!("../escape");
    assert!(compile(&i).is_err());
    // The dropped node-pack wrapper's records carry fields this recipe does not know.
    for legacy in ["modelsDir", "streaming", "ckptName"] {
        let mut i = intent();
        i[legacy] = json!("leftover");
        assert!(compile(&i).is_err(), "{legacy} must be rejected");
    }
}

/// Node-schema gate helper: `DEAS_FLASH_GRAPH_DUMP=<dir> cargo test --lib flash_dump_graphs -- --ignored --nocapture`
/// writes the production-compiled graph variants (score wired / fast route) for
/// in-process `validate_prompt` against the real core nodes — the check that caught
/// the omitted required `max_abc_tokens` widget the owner hit in testing.
#[test]
#[ignore]
fn flash_dump_graphs() {
    let dir = std::env::var("DEAS_FLASH_GRAPH_DUMP").expect("DEAS_FLASH_GRAPH_DUMP");
    let mut with = intent();
    with["abc"] = json!(true);
    let mut without = intent();
    without["abc"] = json!(false);
    std::fs::write(
        format!("{dir}/flash_abc_on.json"),
        compile(&with).unwrap().to_string(),
    )
    .unwrap();
    std::fs::write(
        format!("{dir}/flash_abc_off.json"),
        compile(&without).unwrap().to_string(),
    )
    .unwrap();
}
