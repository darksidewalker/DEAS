//! Exact output size (docs/PLAN.md P-10): a model renders on its own grid, so 1080 lines cannot be
//! rendered. The canvas is the next larger size on that grid and the savers write its middle.
//!
//! The intent carries `exactSize` beside the rendered `width`/`height`. Compilation ignores it, so every
//! stage works on whole pictures; `apply` hands the size to the savers after the graph is final. An edit of a
//! picture that already has the exact size pads it to the canvas first, so the saved result lies on its source.
use serde_json::{json, Value};

pub(crate) const NODE: &str = "DEAS_ExactSize";
/// Pads the picture to edit from the exact size to the canvas; one of the canvas size passes unchanged.
pub(crate) const SOURCE_NODE: &str = "DEAS_ExactSource";
/// Savers that take finished pictures get `NODE` in front of them; the others have an `exact_size` input.
const PICTURE_SAVERS: [&str; 4] = [
    "SaveImage",
    "PreviewImage",
    "DaSiWa_MetadataImageSaver",
    "DaSiWa_EnhancedVideoCombine",
];
const STREAM_SAVERS: [&str; 7] = [
    "DEAS_H3StreamVideoSave",
    "DEAS_LTXStreamVideoSave",
    "DEAS_LTX25StreamVideoSave",
    "DEAS_WanStreamVideoSave",
    "DEAS_H3FaceRefineSave",
    "DEAS_H3FaceRefineStreamSave",
    crate::jobs_video_post::POST_STREAM_SAVER,
];
/// The coarsest model grid; a cut never reaches a whole cell.
const GRID_MAX: u64 = 64;

type Size = (u64, u64);

fn size(v: &Value) -> Option<Size> {
    Some((v["width"].as_u64()?, v["height"].as_u64()?))
}

/// The wanted size and the canvas it is cut from, when the job has an exact size.
fn sizes(intent: &Value) -> Option<(Size, Size)> {
    Some((size(intent.get("exactSize")?)?, size(intent)?))
}

pub(crate) fn validate(intent: &Value) -> Result<(), String> {
    let Some(exact) = intent.get("exactSize") else {
        return Ok(());
    };
    if ![
        "checkpoint-text-to-image-diagnostic",
        "video-generation",
        "h3-clip-refine",
    ]
    .iter()
    .any(|id| intent["recipeId"] == *id)
    {
        return Err("exactSize is for pictures and generated videos".into());
    }
    if exact.as_object().is_none_or(|o| o.len() != 2) {
        return Err("Invalid exactSize: width and height required".into());
    }
    let Some((saved, canvas)) = sizes(intent) else {
        return Err("Invalid exactSize: width and height required".into());
    };
    cut_fits(saved, canvas)
}

/// An image edit that encodes its picture as it is: nothing resizes it, and no mask puts it back afterwards.
fn keeps_source(intent: &Value) -> bool {
    intent["recipeId"] == "checkpoint-text-to-image-diagnostic"
        && intent.get("inputImage").is_some()
        && ["inputResize", "inputMask", "inpaintCrop", "h3Edit"]
            .iter()
            .all(|key| intent.get(*key).is_none())
}

/// The picture to edit must be the exact size (padded) or the canvas (used as it is).
pub(crate) fn source_fits(intent: &Value, actual: Size) -> Result<(), String> {
    match sizes(intent) {
        Some((saved, canvas))
            if keeps_source(intent) && actual != saved && actual != canvas =>
        {
            Err(format!(
                "Invalid exactSize {}x{}: the input picture is {}x{}; without inputResize it must have that size or the rendered {}x{}",
                saved.0, saved.1, actual.0, actual.1, canvas.0, canvas.1
            ))
        }
        _ => Ok(()),
    }
}

/// The saved size is even and less than one grid cell smaller than the canvas it is cut from.
pub(crate) fn cut_fits((w, h): Size, (cw, ch): Size) -> Result<(), String> {
    let fits = |edge: u64, canvas: u64| {
        edge >= 16 && edge.is_multiple_of(2) && edge <= canvas && canvas - edge < GRID_MAX
    };
    if !fits(w, cw) || !fits(h, ch) {
        return Err(format!(
            "Invalid exactSize {w}x{h}: even numbers, at most {} below the rendered {cw}x{ch}",
            GRID_MAX - 1
        ));
    }
    Ok(())
}

/// The saved size of a picture rendered at `actual`: an evenly enlarged canvas enlarges the saved size
/// with it, a stage with a size of its own (H3 Regenerate) keeps the largest cut of the same shape.
/// Mirrors `exact_size` in h3_stream_video.py and `savedSize` in resolution.ts.
pub(crate) fn saved(intent: &Value, actual: Size) -> Size {
    let Some(((ew, eh), (cw, ch))) = sizes(intent) else {
        return actual;
    };
    let (w, h) = actual;
    if ew == 0 || eh == 0 || cw == 0 || ch == 0 {
        return actual;
    }
    let (sw, sh) = if w * ch == h * cw {
        (ew * w / cw, eh * w / cw)
    } else if w * eh <= h * ew {
        (w, w * eh / ew)
    } else {
        (h * ew / eh, h)
    };
    ((sw & !1).max(2), (sh & !1).max(2))
}

/// Tells every saver of the finished graph the exact size. Call it after the last step that replaces a saver.
pub(crate) fn apply(graph: &mut Value, intent: &Value) {
    let Some(((ew, eh), (cw, ch))) = sizes(intent) else {
        return;
    };
    if (ew, eh) == (cw, ch) {
        return;
    }
    let text = json!(format!("{ew}x{eh}@{cw}x{ch}"));
    let Some(nodes) = graph.as_object_mut() else {
        return;
    };
    let mut cuts = Vec::new();
    for (id, node) in nodes.iter_mut() {
        let class = node["class_type"].as_str().unwrap_or_default();
        if PICTURE_SAVERS.contains(&class) {
            let cut = format!("XS{id}");
            let images = std::mem::replace(&mut node["inputs"]["images"], json!([cut, 0]));
            cuts.push((
                cut,
                json!({"class_type":NODE,"inputs":{"image":images,"exact_size":text}}),
            ));
        } else if STREAM_SAVERS.contains(&class) {
            node["inputs"]["exact_size"] = text.clone();
        }
    }
    nodes.extend(cuts);
    if keeps_source(intent) {
        if let Some(encoder) = nodes.get_mut("9") {
            let pixels = std::mem::replace(&mut encoder["inputs"]["pixels"], json!(["XS9", 0]));
            nodes.insert(
                "XS9".into(),
                json!({"class_type":SOURCE_NODE,"inputs":{"image":pixels,"exact_size":text}}),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(exact: Size, canvas: Size) -> Value {
        json!({"recipeId":"video-generation","width":canvas.0,"height":canvas.1,
               "exactSize":{"width":exact.0,"height":exact.1}})
    }

    // The same cases are in test_h3_stream_video.py and tests/resolution.test.ts.
    #[test]
    fn later_stages_keep_an_exact_size() {
        for (exact, canvas, actual, wanted) in [
            ((1920, 1080), (1920, 1088), (1920, 1088), (1920, 1080)),
            ((1920, 1080), (1920, 1088), (3840, 2176), (3840, 2160)),
            ((1920, 1080), (1920, 1088), (2880, 1632), (2880, 1620)),
            ((1280, 720), (1280, 736), (1920, 1088), (1920, 1080)),
            ((1280, 720), (1280, 736), (3840, 2176), (3840, 2160)),
            ((1080, 1920), (1088, 1920), (1088, 1920), (1080, 1920)),
            ((1890, 1080), (1904, 1088), (1904, 1088), (1890, 1080)),
            ((1000, 600), (1024, 608), (1536, 912), (1500, 900)),
        ] {
            assert_eq!(saved(&intent(exact, canvas), actual), wanted, "{exact:?}");
        }
        assert_eq!(
            saved(&json!({"width":64,"height":64}), (128, 128)),
            (128, 128)
        );
    }

    #[test]
    fn only_a_small_even_cut_is_accepted() {
        assert!(validate(&json!({"recipeId":"video-generation"})).is_ok());
        assert!(validate(&intent((1920, 1080), (1920, 1088))).is_ok());
        for exact in [(1920, 1090), (1920, 1079), (1920, 1024), (0, 1080)] {
            assert!(validate(&intent(exact, (1920, 1088))).is_err(), "{exact:?}");
        }
        let mut music = intent((1920, 1080), (1920, 1088));
        music["recipeId"] = json!("music-generation");
        assert!(validate(&music).is_err());
        let mut extra = intent((1920, 1080), (1920, 1088));
        extra["exactSize"]["x"] = json!(0);
        assert!(validate(&extra).is_err());
    }

    #[test]
    fn an_edit_pads_a_source_of_the_exact_size_in_front_of_the_encoder() {
        let mut edit = intent((1080, 1350), (1088, 1360));
        edit["recipeId"] = json!("checkpoint-text-to-image-diagnostic");
        edit["inputImage"] = json!("deas-inputs/a.png");
        for (size, fits) in [
            ((1080, 1350), true),
            ((1088, 1360), true),
            ((1080, 1352), false),
        ] {
            assert_eq!(source_fits(&edit, size).is_ok(), fits, "{size:?}");
        }
        let before = json!({
            "8":{"class_type":"LoadImage","inputs":{"image":"deas-inputs/a.png"}},
            "B0":{"class_type":"ImageCompositeMasked","inputs":{"destination":["8",0]}},
            "9":{"class_type":"VAEEncodeTiled","inputs":{"pixels":["B0",0],"tile_size":512}},
            "7":{"class_type":"SaveImage","inputs":{"images":["6",0]}},
        });
        let mut graph = before.clone();
        apply(&mut graph, &edit);
        assert_eq!(graph["9"]["inputs"]["pixels"], json!(["XS9", 0]));
        assert_eq!(graph["9"]["inputs"]["tile_size"], 512);
        assert_eq!(
            graph["XS9"],
            json!({"class_type":SOURCE_NODE,"inputs":{"image":["B0",0],"exact_size":"1080x1350@1088x1360"}})
        );
        // A resized, masked or H3 edit brings its own geometry.
        for key in ["inputResize", "inputMask", "h3Edit"] {
            let mut other = edit.clone();
            other[key] = json!({});
            let mut graph = before.clone();
            apply(&mut graph, &other);
            assert_eq!(graph["9"], before["9"], "{key}");
            assert!(source_fits(&other, (5, 5)).is_ok());
        }
    }

    #[test]
    fn every_saver_gets_the_size_and_nothing_else_changes() {
        let before = json!({
            "6":{"class_type":"VAEDecode","inputs":{}},
            "B7":{"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{"images":["6",0]}},
            "PG":{"class_type":"DEAS_VideoPostprocessGate","inputs":{"baseline":["B7",1],"image":["6",0]}},
            "7":{"class_type":"DEAS_VideoPostStreamSave","inputs":{"images":["PG",0]}},
        });
        let mut graph = before.clone();
        apply(&mut graph, &intent((1920, 1080), (1920, 1088)));
        assert_eq!(graph["B7"]["inputs"]["images"], json!(["XSB7", 0]));
        assert_eq!(
            graph["XSB7"],
            json!({"class_type":NODE,"inputs":{"image":["6",0],"exact_size":"1920x1080@1920x1088"}})
        );
        assert_eq!(graph["7"]["inputs"]["images"], json!(["PG", 0]));
        assert_eq!(graph["7"]["inputs"]["exact_size"], "1920x1080@1920x1088");
        assert_eq!(graph["PG"], before["PG"]);
        let mut same = before.clone();
        apply(&mut same, &intent((1920, 1088), (1920, 1088)));
        assert_eq!(same, before);
        apply(&mut same, &json!({"width":1920,"height":1088}));
        assert_eq!(same, before);
    }
}
