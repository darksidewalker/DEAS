//! Owned, serial SAM → cropped inpaint orchestration; every pass remains a Workbench job.
use super::*;
use serde::Deserialize;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoRefineSettings {
    pub checkpoint: String,
    pub targets: Vec<String>,
    pub denoise: f64,
    pub margin: u32,
    #[serde(default)]
    pub mask_blur: u32,
    pub threshold: f64,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RefineMask {
    pub name: String,
    pub png: Vec<u8>,
}

impl AutoRefineSettings {
    fn validate(&self, masks: &[RefineMask]) -> Result<(), String> {
        if (!self.targets.is_empty() && !comfy_model_name(&self.checkpoint))
            || !self.denoise.is_finite()
            || self.denoise <= 0.0
            || self.denoise > 1.0
            || !self.threshold.is_finite()
            || !(0.0..=1.0).contains(&self.threshold)
            || self.margin > 8192
            || self.mask_blur > 31
            || self.targets.len() + masks.len() > 20
            || self.targets.is_empty() && masks.is_empty()
            || self.targets.iter().any(|s| !valid_label(s))
            || masks.iter().any(|m| !valid_label(&m.name))
        {
            return Err("Invalid Auto Refine settings or mask names".into());
        }
        Ok(())
    }
}

fn valid_label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}

struct Pixels {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

fn decode_png(bytes: &[u8]) -> Result<Pixels, String> {
    if bytes.len() > 64 << 20 {
        return Err("Auto Refine PNG exceeds 64 MiB".into());
    }
    validate_png_envelope(bytes)?;
    let mut options = png::DecodeOptions::default();
    options.set_ignore_crc(false);
    options.set_ignore_adler32(false);
    options.set_skip_ancillary_crc_failures(false);
    options.set_ignore_text_chunk(true);
    options.set_ignore_iccp_chunk(true);
    let mut decoder = png::Decoder::new_with_options(std::io::Cursor::new(bytes), options);
    decoder.set_limits(png::Limits { bytes: 256 << 20 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|_| "Invalid Auto Refine PNG header")?;
    let (width, height) = (reader.info().width, reader.info().height);
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || u64::from(width) * u64::from(height) > 16_777_216
        || reader.info().animation_control.is_some()
        || reader.output_buffer_size() > 256 << 20
    {
        return Err("Invalid Auto Refine PNG dimensions or animation".into());
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|_| "Invalid Auto Refine PNG frame")?;
    reader.finish().map_err(|_| "Invalid Auto Refine PNG end")?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err("Auto Refine requires decoded 8-bit PNG pixels".into());
    }
    let channels = info.color_type.samples();
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for p in buffer[..info.buffer_size()].chunks_exact(channels) {
        match info.color_type {
            png::ColorType::Rgb | png::ColorType::Rgba => rgb.extend_from_slice(&p[..3]),
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => {
                rgb.extend_from_slice(&[p[0]; 3])
            }
            _ => return Err("Unsupported Auto Refine PNG pixels".into()),
        }
    }
    Ok(Pixels { width, height, rgb })
}

fn encode_png(pixels: &Pixels) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, pixels.width, pixels.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|_| "Auto Refine PNG encoding failed")?;
        writer
            .write_image_data(&pixels.rgb)
            .map_err(|_| "Auto Refine PNG encoding failed")?;
        writer
            .finish()
            .map_err(|_| "Auto Refine PNG encoding failed")?;
    }
    Ok(bytes)
}

/// Red is the existing LoadImageMask channel; alpha is deliberately not mask authority.
fn mask_bounds(pixels: &Pixels, margin: u32) -> Option<(u32, u32, u32, u32)> {
    let (mut left, mut top, mut right, mut bottom) = (pixels.width, pixels.height, 0, 0);
    for (index, pixel) in pixels.rgb.as_chunks::<3>().0.iter().enumerate() {
        if pixel[0] > 0 {
            let x = index as u32 % pixels.width;
            let y = index as u32 / pixels.width;
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right == 0 {
        return None;
    }
    left = left.saturating_sub(margin);
    top = top.saturating_sub(margin);
    right = right.saturating_add(margin).min(pixels.width);
    bottom = bottom.saturating_add(margin).min(pixels.height);
    Some((left, top, right - left, bottom - top))
}

fn crop_target(width: u32, height: u32, area: u64, grid: u64) -> Result<(u64, u64), String> {
    // Same area-exact custom-aspect math and final grid snap as lib/resolution.ts canvasSize.
    // The floor is ONE CELL OF THE FAMILY GRID (`grid` is the family's `multiple`, never
    // below the 8-cell latent floor), not a hardcoded 64: 64 was SDXL's grid wearing a
    // generic number again, and it quietly moved a legal 16-grid or 8-grid target to a
    // size the family never asked for. The native canvas limits stay the ceiling, and
    // whatever this returns is re-measured by `jobs::compile` (canvas + family grid) when
    // the pass is queued, so a degenerate target cannot reach the backend.
    let ratio = f64::from(width) / f64::from(height);
    let snap = |n: f64| ((n / grid as f64).round() as u64 * grid).max(grid);
    let w = snap((area as f64 * ratio).sqrt());
    let h = snap((area as f64 / ratio).sqrt());
    if w > 8192 || h > 8192 || w * h > 16_777_216 {
        return Err("Auto Refine crop target exceeds the native canvas limits".into());
    }
    Ok((w, h))
}

fn refine_crop(
    mask: &Pixels,
    settings: &AutoRefineSettings,
    area: u64,
    grid: u64,
) -> Result<Option<Value>, String> {
    let Some((x, y, width, height)) = mask_bounds(mask, settings.margin + settings.mask_blur)
    else {
        return Ok(None);
    };
    let (tw, th) = crop_target(width, height, area, grid)?;
    Ok(Some(
        json!({"x":x,"y":y,"width":width,"height":height,"targetWidth":tw,"targetHeight":th}),
    ))
}

fn model_canvas(intent: &Value) -> (u64, u64) {
    let families: Vec<Value> =
        serde_json::from_str(include_str!("../../src/families/builtin.json"))
            .expect("bundled family plugin is valid");
    let id = intent["family"]
        .as_str()
        .or_else(|| intent["diffusion"]["family"].as_str());
    let family = families.iter().find(|f| {
        id.is_some_and(|id| f["id"] == id)
            || id.is_none()
                && intent["diffusion"]["clipType"].is_string()
                && f["clipType"] == intent["diffusion"]["clipType"]
    });
    family.map_or((1024 * 1024, 16), |f| {
        (
            f["defaults"]["width"].as_u64().unwrap_or(1024)
                * f["defaults"]["height"].as_u64().unwrap_or(1024),
            if intent["nativeImageReference"]["method"] == "qwen-image-2.1" {
                32
            } else {
                f["multiple"].as_u64().unwrap_or(16)
            },
        )
    })
}

/// The generation settings on the source's canvas, without the stages a pass leaves out.
fn preflight(intent: &Value, size: (u32, u32)) -> Result<Value, String> {
    let mut check = intent.clone();
    let object = check
        .as_object_mut()
        .ok_or("Auto Refine requires an image intent")?;
    for key in [
        "refine",
        "upscaleModel",
        "inputResize",
        "inputLayers",
        "inputMask",
        "inpaintCrop",
        "maskBlur",
        "autoRefine",
        "lyingSigma",
        "rtxPost",
        "faceRefine",
        "regions",
        "inputImage",
        "denoise",
    ] {
        object.remove(key);
    }
    // The passes render crops on the model's grid, so the picture itself may be any size.
    let grid = model_canvas(intent).1 as u32;
    object.insert("width".into(), json!(size.0.next_multiple_of(grid)));
    object.insert("height".into(), json!(size.1.next_multiple_of(grid)));
    Ok(check)
}

fn pass_intent(
    base: &Value,
    source: &str,
    mask: &str,
    size: (u32, u32),
    crop: Value,
    settings: &AutoRefineSettings,
    chained: bool,
) -> Result<Value, String> {
    let denoise = settings.denoise;
    let mut intent = base.clone();
    let object = intent
        .as_object_mut()
        .ok_or("Auto Refine requires an image intent")?;
    for key in [
        "inputResize",
        "inputLayers",
        "inputMask",
        "inpaintCrop",
        "maskBlur",
        "refine",
        "upscaleModel",
        "videoPost",
        "audioEnhance",
        "latentUpscale",
        "autoRefine",
        "lyingSigma",
        "rtxPost",
        "faceRefine",
        // Regions lay out the whole picture; a pass renders one object's crop.
        "regions",
    ] {
        object.remove(key);
    }
    object.insert("inputImage".into(), json!(source));
    object.insert("inputMask".into(), json!(mask));
    object.insert("width".into(), json!(size.0));
    object.insert("height".into(), json!(size.1));
    object.insert("denoise".into(), json!(denoise));
    object.insert("inpaintCrop".into(), crop);
    if settings.mask_blur > 0 {
        object.insert("maskBlur".into(), json!(settings.mask_blur));
    }
    // shortcut: chained passes are read back for the next pass, so only PNG survives that
    // transport; the final executed pass keeps the requested export format. If the last tasks
    // all skip, the final product stays PNG.
    if chained {
        object.insert("imageFormat".into(), json!("png"));
    }
    // Fixed schedules are already literal: use the same round(steps*denoise) tail as Workbench.
    // Ordinary samplers retain the exact generation steps; never substitute a reduced pass default.
    if let Some(sigmas) = object.get("sigmas").and_then(Value::as_array) {
        if sigmas.len() < 2 {
            return Err("Invalid Auto Refine fixed sigma schedule".into());
        }
        let count = (((sigmas.len() - 1) as f64 * denoise).round() as usize).max(1);
        let tail = sigmas[sigmas.len() - count - 1..].to_vec();
        object.insert("steps".into(), json!(count));
        object.insert("sigmas".into(), json!(tail));
    }
    // Standard masked inpaint always composites onto the untouched full-size input.
    let graph = compile(&intent)?;
    if graph["5"]["class_type"] == "SamplerCustomAdvanced"
        && intent.get("sigmas").is_none()
        && denoise < 1.0
        && graph["ZD"]["class_type"] != "SplitSigmas"
    {
        return Err("Auto Refine custom scheduler has no denoise support".into());
    }
    Ok(intent)
}

fn output_index(job: &Value) -> Result<usize, String> {
    let outputs = job["outputs"]
        .as_array()
        .ok_or("Auto Refine source has no outputs")?;
    outputs
        .iter()
        .rposition(|o| o["role"] == "processed")
        .or_else(|| outputs.len().checked_sub(1))
        .ok_or("Auto Refine source has no outputs".into())
}

fn log(operation: &str, id: Option<&str>, error: bool) {
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "{}: origin=auto-refine operation={operation} job={}",
            if error { "ERROR" } else { "INFO" },
            id.unwrap_or("none")
        ),
    );
}

const UNKNOWN_PATIENCE: Duration = Duration::from_secs(60);

struct Operation(Jobs);
impl Drop for Operation {
    fn drop(&mut self) {
        if let Ok(mut session) = self.0.lock() {
            session.auto_refine = false;
            session.auto_refine_passes.clear();
            session.auto_refine_source = None;
        }
    }
}

impl Jobs {
    fn refine_fence(&self, epoch: u64) -> Result<(), String> {
        let session = self.lock()?;
        if session.admission_epoch != epoch || session.stop.is_some() {
            return Err("Auto Refine cancelled by Workbench Stop; no further job submitted".into());
        }
        Ok(())
    }

    async fn refine_wait(
        &self,
        held: &Jobs,
        id: &str,
        epoch: u64,
        context: &str,
    ) -> Result<Value, String> {
        // One missed answer reads `unknown` while the job goes on (issue #84). It ends the chain
        // only when it lasts, or when the submission itself was never confirmed.
        let mut unknown_since: Option<std::time::Instant> = None;
        loop {
            self.refine_fence(epoch)?;
            let current = held.current()?;
            if current["state"] != "unknown" {
                unknown_since = None;
            }
            match current["state"].as_str() {
                Some("succeeded") => return Ok(current),
                Some("cancelled") => {
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("INFO: origin=auto-refine operation=cancelled {context} job={id}"),
                    );
                    return Err("Auto Refine cancelled; no further job submitted".into());
                }
                Some("unknown")
                    if !current["promptId"].is_null()
                        && unknown_since
                            .get_or_insert_with(std::time::Instant::now)
                            .elapsed()
                            < UNKNOWN_PATIENCE => {}
                Some("failed" | "unknown") | None => {
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!(
                            "ERROR: origin=auto-refine operation=await-terminal {context} job={id}"
                        ),
                    );
                    return Err(
                        "Auto Refine job failed, cancelled or is unknown; no retry submitted"
                            .into(),
                    );
                }
                Some("queued" | "running") => {}
                _ => return Err("Auto Refine encountered an unsupported job state".into()),
            }
            held.status_for(id.to_owned()).await?;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn refine_run(
        &self,
        engine: &crate::install::Engine,
        base: &str,
        intent: Value,
        epoch: u64,
        context: &str,
        pass_job: &mut Option<String>,
    ) -> Result<(Arc<Jobs>, Value), String> {
        self.refine_fence(epoch)?;
        let job = self
            .workbench_auto_refine_run(base.to_owned(), intent, epoch, engine)
            .await?;
        let id = job["id"]
            .as_str()
            .ok_or("Auto Refine job identity missing")?;
        *pass_job = Some(id.to_owned());
        self.refine_note(id)?;
        let held = self
            .workbench_job(id)?
            .ok_or("Auto Refine job no longer held")?;
        let terminal = self.refine_wait(&held, id, epoch, context).await?;
        Ok((held, terminal))
    }

    async fn refine_output(&self, held: &Jobs, job: &Value, epoch: u64) -> Result<Pixels, String> {
        self.refine_fence(epoch)?;
        let id = job["id"]
            .as_str()
            .ok_or("Auto Refine source job identity missing")?;
        // Reuse the native output authority, transport limits, PNG validation and output cache.
        let preview = held.output(id.to_owned(), output_index(job)?).await?;
        decode_png(&preview.bytes)
    }

    #[allow(clippy::too_many_arguments)]
    async fn refine_execute(
        &self,
        engine: crate::install::Engine,
        base_url: String,
        mut intent: Value,
        settings: AutoRefineSettings,
        source: Option<Arc<Jobs>>,
        masks: Vec<RefineMask>,
        epoch: u64,
    ) -> Result<Value, String> {
        let _operation = Operation(self.clone());
        settings.validate(&masks)?;
        let series = uuid::Uuid::new_v4();
        let started = std::time::Instant::now();
        let passes = masks.len() + settings.targets.len();
        crate::logs::push(crate::logs::Source::Deas, &format!("INFO: origin=auto-refine stage=series series={series} outcome=start elapsed_ms=0 passes={passes}"));
        let result: Result<Value, String> = async {
        let mut last = None;
        let manual = source.is_none();
        let mut current = if let Some(held) = source {
            let id = held.current()?["id"]
                .as_str()
                .ok_or("Auto Refine source identity missing")?
                .to_owned();
            // The source row stays in the queue for the whole chain; foreign terminal
            // history becomes evictable like a plain Run ([issue #77]).
            self.lock()?.auto_refine_source = Some(id.clone());
            let terminal = self.refine_wait(&held, &id, epoch, &format!("series={series} pass=0/{passes}")).await?;
            // Authoritative immutable generation settings, not subsequently edited UI settings.
            intent = terminal["intent"].clone();
            if intent["imageFormat"].as_str().is_some_and(|f| f != "png") {
                return Err(
                    "Auto Refine needs the source job to save PNG output; switch the output format and rerun"
                        .into(),
                );
            }
            let pixels = self.refine_output(&held, &terminal, epoch).await?;
            last = Some(terminal);
            pixels
        } else {
            self.refine_fence(epoch)?;
            let image = intent["inputImage"]
                .as_str()
                .filter(|s| native_png_input(s))
                .ok_or("Manual Auto Refine requires a native uploaded PNG inputImage")?;
            fetch_input_png(&base_url, image).await?
        };
        if crate::jobs_video::is_video(&intent) || crate::jobs_music::is_music(&intent) {
            return Err("Auto Refine requires an image generation intent".into());
        }
        let size = (current.width, current.height);
        if settings.mask_blur >= size.0.min(size.1) {
            return Err("Auto Refine mask blur must be smaller than the source edges".into());
        }
        if manual && source_size(&intent) != Some((u64::from(size.0), u64::from(size.1))) {
            return Err("Auto Refine input dimensions do not match the verified source".into());
        }
        // Validate preserved model/settings before the first SAM job can run.
        let check = preflight(&intent, size)?;
        // H3 is input-only, so its existing compiler validates it on the first cropped pass.
        if check["family"] != "minimax-h3" {
            compile(&check)?;
        }
        let (area, grid) = model_canvas(&intent);
        let mut skipped = 0;
        // Every explicit mask must fit the verified source before the first upload or job.
        for mask in &masks {
            let pixels = decode_png(&mask.png)?;
            if (pixels.width, pixels.height) != size {
                return Err("Auto Refine mask dimensions do not match the verified source".into());
            }
            refine_crop(&pixels, &settings, area, grid)?;
        }
        let tasks: Vec<Option<RefineMask>> = {
            let mut tasks: Vec<Option<RefineMask>> = masks.into_iter().map(Some).collect();
            tasks.extend(settings.targets.iter().map(|_| None));
            tasks
        };
        self.refine_slots_ok(tasks.len())?;
        let mut targets = settings.targets.iter();
        for (index, task) in tasks.iter().enumerate() {
            let pass_started = std::time::Instant::now();
            let pass_index = index + 1;
            let context = format!("series={series} pass={pass_index}/{passes}");
            let mut pass_job = None;
            let mask_source = if task.is_some() { "explicit" } else { "sam" };
            crate::logs::push(crate::logs::Source::Deas, &format!("INFO: origin=auto-refine stage=pass series={series} pass={pass_index}/{passes} mask_source={mask_source} outcome=start elapsed_ms=0 source_width={} source_height={}", size.0, size.1));
            let pass_result: Result<bool, String> = async {
            self.refine_fence(epoch)?;
            let source = native_mask_upload(base_url.clone(), encode_png(&current)?, None).await?;
            self.refine_fence(epoch)?;
            let mut mask = match task {
                Some(mask) => decode_png(&mask.png)?,
                None => {
                    let target = targets.next().ok_or("Auto Refine target missing")?;
                    let sam = json!({"recipeId":"sam3-mask","version":1,"checkpoint":settings.checkpoint,
                        "inputImage":source,"width":size.0,"height":size.1,
                        "outputPrefix":"raw/auto-refine-mask","prompt":target,"threshold":settings.threshold});
                    let (held, job) = self.refine_run(&engine, &base_url, sam, epoch, &context, &mut pass_job).await?;
                    self.refine_output(&held, &job, epoch).await?
                }
            };
            if (mask.width, mask.height) != size {
                return Err("Auto Refine mask dimensions do not match the verified source".into());
            }
            for pixel in mask.rgb.as_chunks_mut::<3>().0.iter_mut() {
                pixel[1] = pixel[0];
                pixel[2] = pixel[0];
            }
            let Some(crop) = refine_crop(&mask, &settings, area, grid)? else {
                skipped += 1;
                log(
                    "empty-mask-skip",
                    pass_job.as_deref(),
                    false,
                );
                return Ok(false);
            };
            let (x, y, width, height, tw, th) = (&crop["x"], &crop["y"], &crop["width"], &crop["height"], &crop["targetWidth"], &crop["targetHeight"]);
            crate::logs::push(crate::logs::Source::Deas, &format!("INFO: origin=auto-refine stage=crop series={series} pass={pass_index}/{passes} mask_source={mask_source} x={x} y={y} width={width} height={height} target_width={tw} target_height={th}"));
            self.refine_fence(epoch)?;
            let mask = native_mask_upload(base_url.clone(), encode_png(&mask)?, None).await?;
            let pass = pass_intent(
                &intent,
                &source,
                &mask,
                size,
                crop,
                &settings,
                index + 1 < tasks.len(),
            )?;
            let (held, job) = self.refine_run(&engine, &base_url, pass, epoch, &context, &mut pass_job).await?;
            let pixels = self.refine_output(&held, &job, epoch).await?;
            if (pixels.width, pixels.height) != size {
                return Err("Auto Refine changed the source canvas".into());
            }
            current = pixels;
            last = Some(job);
            Ok(true)
            }.await;
            let outcome = match &pass_result {
                Ok(true) => "succeeded",
                Ok(false) => "skip-empty-mask",
                Err(error) if self.refine_fence(epoch).is_err() || error.starts_with("Auto Refine cancelled") => "cancelled",
                Err(_) => "failed",
            };
            let id = pass_job.as_deref().unwrap_or("none");
            crate::logs::push(crate::logs::Source::Deas, &format!("INFO: origin=auto-refine stage=pass series={series} pass={pass_index}/{passes} mask_source={mask_source} job={id} outcome={outcome} elapsed_ms={}", pass_started.elapsed().as_millis()));
            pass_result?;
        }
        self.refine_fence(epoch)?;
        Ok(json!({"job":last,"skipped":skipped}))
        }.await;
        let outcome = match &result {
            Ok(_) => "succeeded",
            Err(error)
                if self.refine_fence(epoch).is_err()
                    || error.starts_with("Auto Refine cancelled") =>
            {
                "cancelled"
            }
            Err(_) => "failed",
        };
        crate::logs::push(crate::logs::Source::Deas, &format!("INFO: origin=auto-refine stage=series series={series} outcome={outcome} elapsed_ms={} passes={passes}", started.elapsed().as_millis()));
        result
    }
}

fn source_size(intent: &Value) -> Option<(u64, u64)> {
    Some((intent["width"].as_u64()?, intent["height"].as_u64()?))
}

fn native_png_input(name: &str) -> bool {
    mask_name(name)
        || name
            .strip_prefix("deas-inputs/")
            .and_then(|s| s.strip_suffix(".png"))
            .is_some_and(|s| s.len() == 36 && uuid::Uuid::parse_str(s).is_ok())
}

async fn fetch_input_png(base: &str, image: &str) -> Result<Pixels, String> {
    let mut url = crate::validate_base_url(base)?
        .join("api/view")
        .map_err(|_| "Invalid input endpoint")?;
    // A Studio scratch upload lives in the backend's temp folder (`jobs::native_mask_upload`).
    let (image, kind) = match image.strip_suffix(crate::jobs::TEMP_SUFFIX) {
        Some(name) => (name, "temp"),
        None => (image, "input"),
    };
    let (folder, filename) = image.rsplit_once('/').unwrap_or(("", image));
    url.query_pairs_mut()
        .append_pair("filename", filename)
        .append_pair("subfolder", folder)
        .append_pair("type", kind);
    let mut response = client()?
        .get(url)
        .send()
        .await
        .map_err(|_| "Auto Refine input request failed")?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > 64 << 20) {
        return Err("Auto Refine input response refused".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Auto Refine input response interrupted")?
    {
        if chunk.len() > (64 << 20) - bytes.len() {
            return Err("Auto Refine input exceeds PNG limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    decode_png(&bytes)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn native_auto_refine(
    state: tauri::State<'_, Jobs>,
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    intent: Value,
    settings: AutoRefineSettings,
    source_job_id: Option<String>,
    masks: Vec<RefineMask>,
    confirmed: bool,
    admission_epoch: u64,
) -> Result<Value, String> {
    if !confirmed {
        return Err("Explicit Auto Refine confirmation is required".into());
    }
    settings.validate(&masks)?;
    crate::validate_base_url(&base_url)?;
    // The in-app LLM cycle word's enforcement: the manual Auto Refine path renders
    // without a preceding runWorkbenchJob, so it must free the LLM itself when the
    // word is ON (the automatic chain is covered by its first runWorkbenchJob).
    crate::jobs::gate_llm_cycle_for_submit(confirmed, Some(&engine)).await;
    let source = source_job_id
        .as_deref()
        .map(|id| -> Result<Arc<Jobs>, String> {
            let held = state.workbench_job(id)?;
            // F1 stock fence (jobs_workbench::workbench_job): a root current-job match
            // returns a handle ALIASING the root session (same `Arc<Mutex<Session>>`).
            // Auto Refine takes only a HELD Workbench source; a root current job is
            // cross-scope, and stock answers a non-held id with the Unknown refusal. Keep
            // that law: reject the alias rather than adopt the root session as a source
            // (which would widen the run's scope onto the caller's own row).
            if held
                .as_ref()
                .is_some_and(|h| Arc::ptr_eq(&h.0, &state.inner().0))
            {
                return Err("Unknown held Auto Refine source job".into());
            }
            held.ok_or("Unknown held Auto Refine source job".into())
        })
        .transpose()?;
    if let Some(held) = &source {
        let held = held.lock()?;
        if held.job.as_ref().is_none_or(|job| {
            job.plan.base.as_str()
                != crate::validate_base_url(&base_url)
                    .ok()
                    .as_ref()
                    .map(|u| u.as_str())
                    .unwrap_or("")
        }) {
            return Err("Auto Refine source endpoint does not match".into());
        }
    }
    // Validate every explicit mask before any upload/submission, including the last in the list.
    for mask in &masks {
        decode_png(&mask.png)?;
    }
    {
        let mut session = state.lock()?;
        if session.auto_refine
            || session.stop.is_some()
            || session.admission_epoch != admission_epoch
            || admission_epoch > workbench::MAX_ADMISSION_EPOCH
            || session.preparing.is_some()
            || session.job.as_ref().is_some_and(|j| !j.terminal())
        {
            log("rejected-admission", None, true);
            return Err("Auto Refine admission is busy or stale".into());
        }
        session.auto_refine = true;
    }
    let jobs = state.inner().clone();
    let engine = engine.inner().clone();
    tokio::spawn(async move {
        let result = jobs
            .refine_execute(
                engine,
                base_url,
                intent,
                settings,
                source,
                masks,
                admission_epoch,
            )
            .await;
        if let Err(error) = &result {
            let cancelled = jobs.refine_fence(admission_epoch).is_err()
                || error.starts_with("Auto Refine cancelled");
            log(
                if cancelled {
                    "cancelled"
                } else {
                    "serial-refine-failed"
                },
                source_job_id.as_deref(),
                !cancelled,
            );
        }
        result
    })
    .await
    .map_err(|_| "Auto Refine owned task failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(mask_blur: u32) -> AutoRefineSettings {
        AutoRefineSettings {
            checkpoint: "sam.safetensors".into(),
            targets: vec!["hands".into()],
            denoise: 0.25,
            margin: 0,
            mask_blur,
            threshold: 0.5,
        }
    }

    #[tokio::test]
    async fn a_refine_wait_survives_one_unclear_answer() {
        let intent = super::super::tests::intent();
        let (base, server) = super::super::tests::server(|path, _| {
            if path.contains("/object_info ") {
                return (200, super::super::tests::nodes().to_string());
            }
            if path.contains("/prompt ") {
                let id = uuid::Uuid::new_v4().to_string();
                return (
                    200,
                    json!({"prompt_id": id, "number": 1, "node_errors": {}}).to_string(),
                );
            }
            (200, "{}".into()) // Neither in history nor in the queue: unknown at every read.
        })
        .await;
        let jobs = Jobs::default();
        let job = jobs
            .workbench_run(base, intent, true, 0, None)
            .await
            .unwrap();
        let id = job["id"].as_str().unwrap().to_owned();
        let held = jobs.workbench_job(&id).unwrap().unwrap();
        let (waiting, other) = (jobs.clone(), held.clone());
        let wait = tokio::spawn(async move { waiting.refine_wait(&other, &id, 0, "test").await });
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(held.current().unwrap()["state"], "unknown");
        assert!(!wait.is_finished());
        server.abort();
        held.lock().unwrap().job.as_mut().unwrap().state = "succeeded";
        assert_eq!(wait.await.unwrap().unwrap()["state"], "succeeded");
    }

    #[tokio::test]
    async fn auto_refine_wait_failure_keeps_series_pass_and_job() {
        let intent = super::super::tests::intent();
        let (base, server) = super::super::tests::server(|path, _| {
            if path.contains("/object_info ") {
                return (200, json!({"CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["sd/model.safetensors"]]}}},
                    "CLIPTextEncode":{},"EmptyLatentImage":{},"KSampler":{"input":{"required":{"sampler_name":[["euler"]],"scheduler":[["normal"]]}}},"VAEDecode":{},"SaveImage":{}}).to_string());
            }
            assert!(path.contains("/prompt "), "{path}");
            (0, String::new()) // Lost reply leaves a held unknown job, not a retry.
        }).await;
        let jobs = Jobs::default();
        let after = crate::logs::after(0).last().map_or(0, |entry| entry.seq);
        let mut pass_job = None;
        let result = jobs
            .refine_run(
                &crate::install::Engine::default(),
                &base,
                intent,
                0,
                "series=test-series pass=2/3",
                &mut pass_job,
            )
            .await;
        server.abort();
        assert!(result.is_err());
        let snapshot = jobs.workbench_current().unwrap();
        let id = snapshot["jobs"][0]["id"].as_str().unwrap();
        assert_eq!(snapshot["jobs"][0]["state"], "unknown");
        assert_eq!(pass_job.as_deref(), Some(id));
        let lines = crate::logs::after(after);
        let line = lines
            .iter()
            .find(|e| e.text.contains("operation=await-terminal") && e.text.contains(id))
            .unwrap();
        assert!(
            line.text.contains("series=test-series pass=2/3"),
            "{}",
            line.text
        );
        assert!(!line.text.contains("sd/model") && !line.text.contains(&base));
        let held = jobs.workbench_job(id).unwrap().unwrap();
        for (state, operation) in [("failed", "await-terminal"), ("cancelled", "cancelled")] {
            held.lock().unwrap().job.as_mut().unwrap().state = state;
            let context = format!("series=test-{state} pass=2/3");
            assert!(jobs.refine_wait(&held, id, 0, &context).await.is_err());
            assert!(crate::logs::after(after).iter().any(|entry| entry
                .text
                .contains(&format!("operation={operation} {context} job={id}"))));
        }
    }

    #[test]
    fn auto_refine_strips_face_refine_from_its_independent_passes_and_preflight() {
        let mut base = super::super::tests::h3_still_intent();
        base["faceRefine"] = crate::jobs_face_refine::tests::block();
        let mut options = settings(0);
        options.denoise = 1.0;
        let pass = pass_intent(
            &base,
            "source.png",
            "deas-masks/12345678-1234-1234-1234-123456789abc.png",
            (1024, 768),
            json!({"x":0,"y":0,"width":1024,"height":768,"targetWidth":1024,"targetHeight":768}),
            &options,
            false,
        )
        .unwrap();
        assert!(pass.get("faceRefine").is_none());
        assert!(compile(&pass).unwrap().get("FR").is_none());
        let source = include_str!("jobs_auto_refine.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        assert_eq!(source.matches(r#""faceRefine""#).count(), 2);
    }

    #[test]
    fn auto_refine_keeps_the_rtx_stage_on_the_initial_pass_only() {
        let mut base = super::super::tests::intent();
        base["rtxPost"] =
            json!({"denoise":"Ultra","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0}});
        assert!(compile(&base).is_ok(), "the first picture runs with it");
        let pass = pass_intent(
            &base,
            "source.png",
            "deas-masks/12345678-1234-1234-1234-123456789abc.png",
            (512, 512),
            json!({"x":0,"y":0,"width":512,"height":512,"targetWidth":512,"targetHeight":512}),
            &settings(0),
            false,
        )
        .unwrap();
        assert!(pass.get("rtxPost").is_none());
        compile(&pass).expect("a refine pass compiles");
        // The check before the first SAM job measures the finished, already enlarged picture.
        assert!(preflight(&base, (8192, 2048))
            .unwrap()
            .get("rtxPost")
            .is_none());
    }

    #[test]
    fn auto_refine_keeps_lying_sigma_on_the_initial_pass_only() {
        let mut base = super::super::tests::intent();
        base["lyingSigma"] = json!({"factor":-0.05,"startPercent":0.25,"endPercent":0.9});
        base["regions"] =
            json!([{"area":{"x":0,"y":0,"width":0.5,"height":1},"prompt":"left","weight":2}]);
        assert!(compile(&base).unwrap().get("LS").is_some());
        let pass = pass_intent(
            &base,
            "source.png",
            "deas-masks/12345678-1234-1234-1234-123456789abc.png",
            (512, 512),
            json!({"x":0,"y":0,"width":512,"height":512,"targetWidth":512,"targetHeight":512}),
            &settings(0),
            false,
        )
        .unwrap();
        assert!(pass.get("lyingSigma").is_none());
        assert!(pass.get("regions").is_none());
        let graph = compile(&pass).unwrap();
        assert!(graph.get("LS").is_none());
        assert_eq!(graph["5"]["class_type"], "KSampler");
        assert_eq!(graph["5"]["inputs"]["denoise"], 0.25);
        assert!(compile(&base).unwrap().get("LS").is_some());
    }

    #[test]
    fn auto_refine_pass_completion_retains_current_job_on_error_or_skip() {
        // Guard the async orchestration wiring, including failures after output fetch.
        let source = include_str!("jobs_auto_refine.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        assert!(source.contains("let mut pass_job = None;"));
        assert_eq!(source.matches("&mut pass_job").count(), 2);
        assert!(source.contains("let id = pass_job.as_deref().unwrap_or(\"none\");"));
    }

    #[tokio::test]
    async fn native_processing_logs_refine_pass_geometry_and_empty_mask() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for empty in [true, false] {
            let pixels = Pixels {
                width: 512,
                height: 512,
                rgb: vec![if empty { 0 } else { 255 }; 512 * 512 * 3],
            };
            let png = encode_png(&pixels).unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let source_png = png.clone();
            // Loopback fixture accepts the source upload, then rejects the mask upload before any graph submission.
            let server = tokio::spawn(async move {
                for request in 0..if empty { 2 } else { 3 } {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut bytes = Vec::new();
                    let (head_end, length) = loop {
                        let mut buffer = [0; 4096];
                        let n = socket.read(&mut buffer).await.unwrap();
                        assert!(n > 0 && bytes.len() < 2 << 20);
                        bytes.extend_from_slice(&buffer[..n]);
                        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&bytes[..end]);
                            let length = head
                                .lines()
                                .find_map(|line| {
                                    line.to_ascii_lowercase()
                                        .strip_prefix("content-length: ")
                                        .and_then(|v| v.parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            break (end + 4, length);
                        }
                    };
                    while bytes.len() < head_end + length {
                        let mut buffer = [0; 4096];
                        let n = socket.read(&mut buffer).await.unwrap();
                        assert!(n > 0 && bytes.len() < 2 << 20);
                        bytes.extend_from_slice(&buffer[..n]);
                    }
                    let (status, body) = match request {
                        0 => (200, source_png.clone()),
                        1 => {
                            let body = String::from_utf8_lossy(&bytes[head_end..]);
                            let filename = body
                                .split("filename=\"")
                                .nth(1)
                                .unwrap()
                                .split('"')
                                .next()
                                .unwrap();
                            (
                                200,
                                json!({"name":filename,"subfolder":"deas-masks"})
                                    .to_string()
                                    .into_bytes(),
                            )
                        }
                        _ => (500, b"private-backend-error".to_vec()),
                    };
                    socket.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                }
            });
            let mut intent = super::super::tests::intent();
            intent["inputImage"] = json!("deas-inputs/00000000-0000-0000-0000-000000000001.png");
            intent["width"] = json!(512);
            intent["height"] = json!(512);
            let jobs = Jobs::default();
            let after = crate::logs::after(0).last().map_or(0, |entry| entry.seq);
            let result = tokio::time::timeout(
                Duration::from_secs(10),
                jobs.refine_execute(
                    crate::install::Engine::default(),
                    base,
                    intent,
                    AutoRefineSettings {
                        checkpoint: String::new(),
                        targets: vec![],
                        denoise: 0.25,
                        margin: 0,
                        mask_blur: 0,
                        threshold: 0.5,
                    },
                    None,
                    vec![RefineMask {
                        name: "private-mask".into(),
                        png,
                    }],
                    0,
                ),
            )
            .await
            .unwrap();
            server.abort();
            assert_eq!(result.is_ok(), empty, "{result:?}");
            let lines: Vec<_> = crate::logs::after(after)
                .into_iter()
                .filter(|e| e.text.contains("origin=auto-refine"))
                .collect();
            assert!(lines.iter().any(|e| e.text.contains("stage=pass ")
                && e.text.contains("pass=1/1 mask_source=explicit")
                && e.text.contains("source_width=512 source_height=512")));
            if empty {
                assert!(lines
                    .iter()
                    .any(|e| e.text.contains("outcome=skip-empty-mask elapsed_ms=")));
                assert!(lines.iter().any(|e| e.text.contains("stage=series ")
                    && e.text.contains("outcome=succeeded elapsed_ms=")));
            } else {
                assert!(lines.iter().any(|e| e.text.contains("stage=crop ")
                    && e.text
                        .contains("x=0 y=0 width=512 height=512 target_width=")
                    && e.text.contains("target_height=")));
                assert!(lines.iter().any(|e| e.text.contains("stage=pass ")
                    && e.text.contains("outcome=failed elapsed_ms=")));
            }
            assert!(lines
                .iter()
                .all(|e| !e.text.contains("private-") && !e.text.contains("deas-inputs/")));
        }
    }

    #[tokio::test]
    async fn native_processing_logs_refine_series_failure_without_private_intent() {
        let jobs = Jobs::default();
        let result = jobs
            .refine_execute(
                crate::install::Engine::default(),
                "private-endpoint".into(),
                json!({"inputImage":"private-image", "positivePrompt":"private-prompt"}),
                AutoRefineSettings {
                    checkpoint: "private-model".into(),
                    targets: vec!["private-target".into()],
                    denoise: 0.25,
                    margin: 32,
                    mask_blur: 0,
                    threshold: 0.5,
                },
                None,
                vec![],
                0,
            )
            .await;
        assert!(result.is_err());
        let lines: Vec<_> = crate::logs::after(0)
            .into_iter()
            .filter(|e| e.text.contains("origin=auto-refine stage=series "))
            .collect();
        assert!(lines
            .iter()
            .any(|e| e.text.contains("outcome=start") && e.text.contains("passes=1")));
        assert!(lines
            .iter()
            .any(|e| e.text.contains("outcome=failed elapsed_ms=")));
        assert!(lines.iter().all(|e| !e.text.contains("private-")));
        assert!(!jobs.lock().unwrap().auto_refine);
    }

    /// Uses only an explicitly supplied isolated ComfyUI; never starts/stops services or downloads weights.
    /// DEAS_SAM_TEST_URL=http://127.0.0.1:56525 cargo test --lib auto_refine_live -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "requires explicit DEAS_SAM_TEST_URL, SAM3 + SDXL weights and astronaut.png input"]
    async fn auto_refine_live_serial_face_hands() {
        let base = std::env::var("DEAS_SAM_TEST_URL")
            .expect("Set DEAS_SAM_TEST_URL to an isolated test backend");
        let pixels = fetch_input_png(&base, "astronaut.png").await.unwrap();
        assert_eq!((pixels.width, pixels.height), (512, 512));
        let uploaded = native_mask_upload(base.clone(), encode_png(&pixels).unwrap(), None)
            .await
            .unwrap();
        let intent = json!({"recipeId":"checkpoint-text-to-image-diagnostic","version":1,
            "checkpoint":"Illustrious/DasiwaIllustriousAnime_epitaphecstasy.safetensors",
            "family":"sdxl","positivePrompt":"portrait photograph of an astronaut, detailed face",
            "negativePrompt":"","seed":123,"width":512,"height":512,"steps":20,"cfg":5,
            "sampler":"euler","scheduler":"normal","outputPrefix":"raw/auto-refine-live",
            "inputImage":uploaded,"denoise":0.25});
        let settings = AutoRefineSettings {
            checkpoint: "SAM3/sam3.1_multiplex_fp16.safetensors".into(),
            targets: vec!["face".into(), "hands".into()],
            denoise: 0.25,
            margin: 32,
            mask_blur: 0,
            threshold: 0.5,
        };
        let jobs = Jobs::default();
        jobs.lock().unwrap().auto_refine = true;
        let result = jobs
            .refine_execute(
                crate::install::Engine::default(),
                base,
                intent.clone(),
                settings,
                None,
                vec![],
                0,
            )
            .await
            .unwrap();
        assert!(
            result["job"].is_object(),
            "face must produce an inpaint output: {result}"
        );
        assert_eq!(result["job"]["state"], "succeeded");
        let snapshot = jobs.workbench_current().unwrap();
        let passes: Vec<_> = snapshot["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|j| j["intent"]["recipeId"] != "sam3-mask")
            .collect();
        assert!(!passes.is_empty());
        for pass in &passes {
            for key in [
                "checkpoint",
                "positivePrompt",
                "negativePrompt",
                "steps",
                "cfg",
                "sampler",
                "scheduler",
            ] {
                assert_eq!(pass["intent"][key], intent[key]);
            }
            assert_eq!(pass["intent"]["denoise"], 0.25);
            assert_eq!(pass["intent"]["width"], 512);
            assert_eq!(pass["intent"]["height"], 512);
            assert!(pass["intent"]["inputMask"].as_str().is_some_and(mask_name));
            assert!(pass["intent"]["inpaintCrop"].is_object());
        }
        if passes.len() == 2 {
            assert_ne!(
                passes[0]["intent"]["inputImage"],
                passes[1]["intent"]["inputImage"]
            );
        }
        println!(
            "auto-refine live: passes={} skipped={} final_job={}",
            passes.len(),
            result["skipped"],
            result["job"]["id"]
        );
        println!("{}", snapshot);
        assert!(!jobs.lock().unwrap().auto_refine);
        let source = jobs
            .workbench_job(result["job"]["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        jobs.lock().unwrap().auto_refine = true;
        let automatic = jobs
            .refine_execute(
                crate::install::Engine::default(),
                std::env::var("DEAS_SAM_TEST_URL").unwrap(),
                json!({"untrustedDraft":"must not replace source settings"}),
                AutoRefineSettings {
                    checkpoint: "SAM3/sam3.1_multiplex_fp16.safetensors".into(),
                    targets: vec!["face".into()],
                    denoise: 0.25,
                    margin: 32,
                    mask_blur: 0,
                    threshold: 0.5,
                },
                Some(source),
                vec![],
                0,
            )
            .await
            .unwrap();
        assert_eq!(automatic["job"]["state"], "succeeded");
        for key in [
            "checkpoint",
            "positivePrompt",
            "negativePrompt",
            "steps",
            "cfg",
            "sampler",
            "scheduler",
        ] {
            assert_eq!(automatic["job"]["intent"][key], intent[key]);
        }
        println!("auto-refine held-source branch: {}", automatic);
    }

    #[test]
    fn auto_refine_blur_reaches_sampling_and_composite_graph() {
        let mut base = super::super::tests::intent();
        base["maskBlur"] = json!(31);
        let mask = "deas-masks/00000000-0000-0000-0000-000000000001.png";
        let pass = pass_intent(
            &base,
            mask,
            mask,
            (512, 512),
            json!({"x":40,"y":40,"width":40,"height":40,"targetWidth":512,"targetHeight":512}),
            &settings(8),
            false,
        )
        .unwrap();
        let graph = compile(&pass).unwrap();
        assert_eq!(
            graph["MB"]["inputs"],
            json!({"image":["MI",0],"blur_radius":8,"sigma":1})
        );
        assert_eq!(graph["MC"]["inputs"]["mask"], json!(["BM", 0]));
        assert_eq!(graph["CI"]["inputs"]["mask"], json!(["MC", 0]));
        assert_eq!(graph["X"]["inputs"]["mask"], json!(["NM", 0]));
        assert_eq!(graph["Y"]["inputs"]["mask"], json!(["MC", 0]));
    }

    #[test]
    fn auto_refine_blur_padding_zero_and_legacy_settings() {
        let legacy = json!({"checkpoint":"sam.safetensors","targets":["hands"],"denoise":0.25,"margin":0,"threshold":0.5});
        let absent: AutoRefineSettings = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(absent.mask_blur, 0);
        let mut mask = Pixels {
            width: 128,
            height: 128,
            rgb: vec![0; 128 * 128 * 3],
        };
        mask.rgb[(40 * 128 + 50) * 3] = 255;
        let zero = refine_crop(&mask, &absent, 512 * 512, 8).unwrap().unwrap();
        assert_eq!(
            zero,
            refine_crop(&mask, &settings(0), 512 * 512, 8)
                .unwrap()
                .unwrap()
        );
        assert_eq!(zero["x"], 50);
        assert_eq!(zero["width"], 1);
        let padded = refine_crop(
            &mask,
            &AutoRefineSettings {
                margin: 3,
                ..settings(8)
            },
            512 * 512,
            8,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (
                padded["x"].clone(),
                padded["y"].clone(),
                padded["width"].clone(),
                padded["height"].clone()
            ),
            (json!(39), json!(29), json!(23), json!(23))
        );
        let input = "deas-masks/00000000-0000-0000-0000-000000000001.png";
        let mut base = super::super::tests::intent();
        base["maskBlur"] = json!(31); // The source's old blur must not leak into this pass.
        let a = pass_intent(
            &base,
            input,
            input,
            (128, 128),
            zero.clone(),
            &absent,
            false,
        )
        .unwrap();
        let b = pass_intent(&base, input, input, (128, 128), zero, &settings(0), false).unwrap();
        assert_eq!(compile(&a).unwrap(), compile(&b).unwrap());
        assert!(a.get("maskBlur").is_none());
        for invalid in [json!(-1), json!(1.5), json!(32), json!(null), json!("8")] {
            let mut value = legacy.clone();
            value["maskBlur"] = invalid;
            assert!(serde_json::from_value::<AutoRefineSettings>(value)
                .map_or(true, |s| s.validate(&[]).is_err()));
        }
        let mut value = legacy;
        value["maskBlur"] = json!(31);
        serde_json::from_value::<AutoRefineSettings>(value)
            .unwrap()
            .validate(&[])
            .unwrap();
    }

    #[tokio::test]
    async fn auto_refine_invalid_blur_and_geometry_reject_before_uploads() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for case in ["range", "source-edge", "crop-target", "mask-size"] {
            let (width, height) = if case == "crop-target" {
                (8192, 64)
            } else if case == "source-edge" {
                (8, 8)
            } else {
                (64, 64)
            };
            let source = Pixels {
                width,
                height,
                rgb: vec![0; width as usize * height as usize * 3],
            };
            let png = encode_png(&source).unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                if case != "range" {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut request = [0; 4096];
                    let n = socket.read(&mut request).await.unwrap();
                    assert!(String::from_utf8_lossy(&request[..n]).starts_with("GET /api/view?"));
                    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",png.len()).as_bytes()).await.unwrap();
                    socket.write_all(&png).await.unwrap();
                }
                assert!(
                    tokio::time::timeout(Duration::from_millis(100), listener.accept())
                        .await
                        .is_err(),
                    "{case}: unexpected upload or submission"
                );
            });
            let mut intent = super::super::tests::intent();
            intent["width"] = json!(width);
            intent["height"] = json!(height);
            intent["inputImage"] = json!("deas-inputs/00000000-0000-0000-0000-000000000001.png");
            let mut settings = settings(if case == "range" {
                32
            } else if case == "source-edge" {
                8
            } else {
                0
            });
            let masks = if case == "crop-target" || case == "mask-size" {
                settings.targets.clear();
                let mut mask = Pixels {
                    width,
                    height: if case == "mask-size" { 1 } else { height },
                    rgb: vec![0; width as usize * height as usize * 3],
                };
                mask.rgb[..width as usize * 3].fill(255);
                mask.rgb
                    .truncate(mask.width as usize * mask.height as usize * 3);
                vec![RefineMask {
                    name: "paint".into(),
                    png: encode_png(&mask).unwrap(),
                }]
            } else {
                vec![]
            };
            let result = Jobs::default()
                .refine_execute(
                    crate::install::Engine::default(),
                    base,
                    intent,
                    settings,
                    None,
                    masks,
                    0,
                )
                .await;
            let error = result.unwrap_err();
            assert!(
                error.contains(match case {
                    "range" => "settings",
                    "source-edge" => "source edges",
                    "crop-target" => "crop target",
                    _ => "mask dimensions",
                }),
                "{case}: {error}"
            );
            server.await.unwrap();
        }
    }

    #[test]
    fn auto_refine_bounds_are_tight_clamped_and_empty_never_falls_back() {
        let mut p = Pixels {
            width: 100,
            height: 80,
            rgb: vec![0; 100 * 80 * 3],
        };
        assert_eq!(mask_bounds(&p, 32), None);
        p.rgb[(2 * 100 + 4) * 3] = 255;
        p.rgb[(60 * 100 + 90) * 3] = 255;
        assert_eq!(mask_bounds(&p, 0), Some((4, 2, 87, 59)));
        assert_eq!(mask_bounds(&p, 32), Some((0, 0, 100, 80)));
    }

    #[test]
    fn auto_refine_crop_resolution_uses_native_area_and_family_grid() {
        assert_eq!(crop_target(3, 4, 1024 * 1024, 64).unwrap(), (896, 1152));
        assert_eq!(crop_target(1, 1, 512 * 512, 8).unwrap(), (512, 512));
        assert!(crop_target(8192, 1, 1024 * 1024, 16).is_err());
        assert_eq!(model_canvas(&json!({"family":"sd15"})), (512 * 512, 8));
        // The floor is one cell of the FAMILY grid, not a generic 64: this extreme mask
        // ratio wants a 32 short edge, and a 16-grid family renders 32 exactly. The old
        // 64 clamp moved it to a size the family never asked for (32 -> 64), which is the
        // same costume the canvas floor wore before PLAN D-15.
        assert_eq!(crop_target(256, 1, 512 * 512, 16).unwrap(), (8192, 32));
        // An SDXL (64-grid) target keeps its 64 floor by being on its own grid.
        assert_eq!(crop_target(128, 1, 512 * 512, 64).unwrap(), (5824, 64));
        // Every target this returns sits on the grid the queue wall will demand, so the
        // pass cannot be refused after the crop was already paid for.
        for (ratio_w, ratio_h, area, grid) in [
            (1_u32, 1_u32, 1024 * 1024_u64, 64_u64),
            (3, 4, 512 * 512, 16),
            (1000, 1, 512 * 512, 8),
            (9, 21, 2048 * 2048, 32),
        ] {
            if let Ok((w, h)) = crop_target(ratio_w, ratio_h, area, grid) {
                assert_eq!((w % grid, h % grid), (0, 0), "{ratio_w}:{ratio_h} /{grid}");
            }
        }
    }

    #[test]
    fn auto_refine_custom_schedule_keeps_steps_and_cropped_geometry() {
        let base = json!({"recipeId":"checkpoint-text-to-image-diagnostic","version":1,
            "positivePrompt":"portrait","negativePrompt":"","checkpoint":"flux.safetensors",
            "seed":0,"width":512,"height":512,"steps":20,"cfg":1,
            "sampler":"euler","scheduler":"normal","outputPrefix":"test",
            "diffusion":{"textEncoder":"qwen.safetensors","clipType":"flux2","vae":"ae.safetensors","family":"flux2"}});
        let mask = "deas-masks/00000000-0000-0000-0000-000000000001.png";
        let pass = pass_intent(
            &base,
            mask,
            mask,
            (512, 512),
            json!({"x":0,"y":0,"width":256,"height":256,"targetWidth":1024,"targetHeight":1024}),
            &settings(0),
            true,
        )
        .unwrap();
        assert_eq!(pass["steps"], 20);
        assert_eq!(pass["imageFormat"], "png");
        let graph = compile(&pass).unwrap();
        assert_eq!(
            graph["Z"]["inputs"],
            json!({"steps":80,"width":1024,"height":1024})
        );
        assert_eq!(
            graph["ZD"],
            json!({"class_type":"SplitSigmas","inputs":{"sigmas":["Z",0],"step":60}})
        );
        assert_eq!(graph["5"]["inputs"]["sigmas"], json!(["ZD", 1]));
        assert_eq!(model_canvas(&json!({"family":"qwen-image-2.1","nativeImageReference":{"method":"qwen-image-2.1"}})).1,32);
    }

    #[test]
    fn auto_refine_settings_reject_unknown_fields_and_bad_values() {
        assert!(Jobs::default().refine_slots_ok(20).is_ok());
        assert!(Jobs::default().refine_slots_ok(21).is_err());
        let good = json!({"checkpoint":"sam.safetensors","targets":["eyes","feet","hands"],"denoise":0.25,"margin":32,"threshold":0.5});
        let settings: AutoRefineSettings = serde_json::from_value(good.clone()).unwrap();
        settings.validate(&[]).unwrap();
        assert_eq!(settings.targets, ["eyes", "feet", "hands"]);
        let mut bad = good.clone();
        bad["steps"] = json!(4);
        assert!(serde_json::from_value::<AutoRefineSettings>(bad).is_err());
        let mut bad = settings.clone();
        bad.denoise = f64::NAN;
        assert!(bad.validate(&[]).is_err());
        assert!(
            serde_json::from_value::<RefineMask>(json!({"name":"a","png":[],"bounds":{}})).is_err()
        );
    }

    #[test]
    fn auto_refine_source_selects_latest_processed_output_not_original() {
        assert_eq!(
            output_index(
                &json!({"outputs":[{"role":"original"},{"role":"processed"},{"role":"original"}]})
            )
            .unwrap(),
            1
        );
        assert!(output_index(&json!({"outputs":[]})).is_err());
    }

    #[test]
    fn auto_refine_png_roundtrip_and_bad_boundary() {
        let p = Pixels {
            width: 2,
            height: 1,
            rgb: vec![0, 0, 0, 255, 255, 255],
        };
        let bytes = encode_png(&p).unwrap();
        assert_eq!(decode_png(&bytes).unwrap().rgb, p.rgb);
        assert!(decode_png(&bytes[..bytes.len() - 4]).is_err());
        assert!(decode_png(b"not png").is_err());
    }

    #[test]
    fn auto_refine_passes_chain_distinct_masks_and_preserve_generation_settings() {
        let mut base = json!({"recipeId":"checkpoint-text-to-image-diagnostic","version":1,
            "positivePrompt":"same prompt","negativePrompt":"","checkpoint":"model.safetensors",
            "seed":123,"width":512,"height":768,"steps":20,"cfg":7,
            "sampler":"euler","scheduler":"normal","outputPrefix":"DEAS_test",
            "loras":[{"name":"detail.safetensors","strength":0.7}],
            "inputLayers":[],"refine":{},"upscaleModel":"old.safetensors"});
        let mask1 = "deas-masks/00000000-0000-0000-0000-000000000001.png";
        let mask2 = "deas-masks/00000000-0000-0000-0000-000000000002.png";
        let crop1 =
            json!({"x":4,"y":8,"width":100,"height":80,"targetWidth":512,"targetHeight":512});
        let crop2 =
            json!({"x":200,"y":500,"width":80,"height":100,"targetWidth":512,"targetHeight":512});
        base["imageFormat"] = json!("webp");
        let first = pass_intent(
            &base,
            mask1,
            mask1,
            (512, 768),
            crop1.clone(),
            &settings(0),
            true,
        )
        .unwrap();
        assert_eq!(first["imageFormat"], "png");
        let second = pass_intent(
            &base,
            mask2,
            mask2,
            (512, 768),
            crop2.clone(),
            &settings(0),
            false,
        )
        .unwrap();
        assert_eq!(second["imageFormat"], "webp");
        assert_eq!(first["inpaintCrop"], crop1);
        assert_eq!(second["inpaintCrop"], crop2);
        assert_ne!(first["inputImage"], second["inputImage"]);
        for key in [
            "positivePrompt",
            "negativePrompt",
            "checkpoint",
            "seed",
            "steps",
            "cfg",
            "sampler",
            "scheduler",
            "loras",
        ] {
            assert_eq!(first[key], base[key]);
            assert_eq!(second[key], base[key]);
        }
        assert!(first.get("refine").is_none());
        assert!(first.get("inputLayers").is_none());
        base["sigmas"] = json!([10.0, 8.0, 5.0, 2.0, 0.0]);
        base["steps"] = json!(4);
        let fixed = pass_intent(
            &base,
            mask1,
            mask1,
            (512, 768),
            crop1,
            &AutoRefineSettings {
                denoise: 0.5,
                ..settings(0)
            },
            false,
        )
        .unwrap();
        assert_eq!(fixed["sigmas"], json!([5.0, 2.0, 0.0]));
        assert_eq!(fixed["steps"], 2);
        let graph = compile(&first).unwrap();
        assert_eq!(graph["Y"]["class_type"], "ImageCompositeMasked");
        assert_eq!(graph["5"]["inputs"]["steps"], 20);
        assert_eq!(graph["5"]["inputs"]["denoise"], 0.25);
    }

    #[test]
    fn auto_refine_native_input_ids_and_masks_only_settings() {
        assert!(native_png_input(
            "deas-inputs/00000000-0000-0000-0000-000000000001.png"
        ));
        // PR12 decision 1: the content-addressed mask form rides the same predicate.
        assert!(native_png_input(
            "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png"
        ));
        assert!(!native_png_input("deas-inputs/../secret.png"));
        assert!(!native_png_input("/etc/passwd"));
        let settings = AutoRefineSettings {
            checkpoint: String::new(),
            targets: vec![],
            denoise: 0.25,
            margin: 32,
            mask_blur: 0,
            threshold: 0.5,
        };
        settings
            .validate(&[RefineMask {
                name: "paint".into(),
                png: vec![],
            }])
            .unwrap();
    }

    #[test]
    fn auto_refine_stop_fence_survives_stop_settling_between_jobs() {
        let jobs = Jobs::default();
        jobs.refine_fence(0).unwrap();
        jobs.lock().unwrap().admission_epoch = 1;
        assert!(jobs.refine_fence(0).is_err());
        jobs.refine_fence(1).unwrap();
        let (_tx, rx) = tokio::sync::watch::channel(None);
        jobs.lock().unwrap().stop = Some(rx);
        assert!(jobs.refine_fence(1).is_err());
    }

    fn refine_plan() -> Plan {
        Plan {
            id: "plan-1".into(),
            base: reqwest::Url::parse("http://127.0.0.1:1").expect("loopback base"),
            intent: json!({}),
            graph: json!({}),
            consumed: true,
            media_root: None,
            local_models: LocalModels::default(),
        }
    }

    fn refine_row(id: &str, state: &'static str) -> Job {
        Job {
            id: id.into(),
            plan: refine_plan(),
            client_id: "agent-plane".into(),
            prompt_id: None,
            state,
            outputs: Vec::new(),
            history_outputs: Vec::new(),
            error: None,
            submitting: false,
            polling: false,
            metadata: None,
            transition: None,
            llm_root: None,
            live: Arc::new(Mutex::new(Live::default())),
        }
    }

    #[test]
    fn a_root_session_source_is_the_alias_the_guard_rejects_but_a_held_child_is_kept() {
        // D3-W3 (F1 alias guard in native_auto_refine's source lookup): the guard runs
        // exactly the predicate below. A root current-job id resolves to a handle that
        // ALIASES the caller's own session -> it is cross-scope, so stock answers the
        // "Unknown held Auto Refine source job" refusal and the guard rejects it. A real
        // held Workbench child is a DISTINCT session, so the guard keeps it as the source.
        // This pins that whole decision without a live tauri `State`.
        let root = Jobs::default();
        root.lock().unwrap().job = Some(refine_row("root-src", "succeeded"));
        let held_root = root.workbench_job("root-src").unwrap();
        assert!(
            held_root
                .as_ref()
                .is_some_and(|h| Arc::ptr_eq(&h.0, &root.0)),
            "the root id resolves to a handle aliasing the caller's own session"
        );
        let child = Arc::new(Jobs::default());
        child.lock().unwrap().job = Some(refine_row("wb-src", "succeeded"));
        root.lock().unwrap().workbench.push(child.clone());
        let held_child = root.workbench_job("wb-src").unwrap();
        assert!(
            held_child
                .as_ref()
                .is_some_and(|h| Arc::ptr_eq(&h.0, &child.0))
                && !held_child
                    .as_ref()
                    .is_some_and(|h| Arc::ptr_eq(&h.0, &root.0)),
            "a held child is a distinct session, so the guard keeps it as a source"
        );
    }

    fn queue_row(id: &str, state: &'static str, recipe: &str) -> Arc<Jobs> {
        let held = Arc::new(Jobs::default());
        held.lock().unwrap().job = Some(Job {
            id: id.into(),
            plan: Plan {
                id: id.into(),
                base: reqwest::Url::parse("http://127.0.0.1:8188").unwrap(),
                intent: json!({"recipeId": recipe}),
                graph: json!({}),
                consumed: false,
                media_root: None,
                local_models: Default::default(),
            },
            client_id: String::new(),
            prompt_id: None,
            state,
            outputs: Vec::new(),
            history_outputs: Vec::new(),
            error: None,
            submitting: false,
            polling: false,
            metadata: None,
            transition: None,
            llm_root: None,
            live: Arc::new(Mutex::new(Live::default())),
        });
        held
    }

    #[test]
    fn full_queue_eviction_keeps_auto_refine_chain_and_source_issue_77() {
        let mut session = Session::default();
        session
            .workbench
            .push(queue_row("mask", "failed", "sam3-mask"));
        session.auto_refine_passes = vec!["pass".into()];
        session.auto_refine_source = Some("source".into());
        session
            .workbench
            .push(queue_row("pass", "succeeded", "image"));
        session
            .workbench
            .push(queue_row("source", "succeeded", "image"));
        session
            .workbench
            .push(queue_row("running", "running", "image"));
        // Terminal SAM intermediates stay first in line for the chain.
        assert_eq!(crate::jobs::workbench::evict_index(&session, true), Some(0));
        // Then foreign terminal history, exactly like a plain Run; the source row and the
        // chain's submitted passes remain protected, and non-terminal rows never move.
        session.workbench.remove(0);
        session
            .workbench
            .push(queue_row("old", "succeeded", "image"));
        assert_eq!(crate::jobs::workbench::evict_index(&session, true), Some(3));
        session.workbench.remove(3);
        assert_eq!(
            crate::jobs::workbench::evict_index(&session, true),
            None,
            "only protected and active rows remain"
        );
        // A plain Run still takes the oldest terminal row regardless of recipe.
        session
            .workbench
            .insert(0, queue_row("any", "succeeded", "image"));
        assert_eq!(
            crate::jobs::workbench::evict_index(&session, false),
            Some(0)
        );
    }

    #[test]
    fn auto_refine_preflight_survives_a_full_history_queue_issue_77() {
        let jobs = Jobs::default();
        for index in 0..19 {
            jobs.lock().unwrap().workbench.push(queue_row(
                &format!("old-{index}"),
                "succeeded",
                "image",
            ));
        }
        jobs.lock()
            .unwrap()
            .workbench
            .push(queue_row("source", "succeeded", "image"));
        jobs.lock().unwrap().auto_refine_source = Some("source".into());
        // A previous 20-entry history no longer locks Auto Refine out: only the protected
        // source occupies a slot, so 19 passes fit and 20 do not.
        jobs.refine_slots_ok(19).unwrap();
        assert!(jobs.refine_slots_ok(20).is_err());
    }

    #[test]
    fn auto_refine_preflight_counts_only_protected_rows() {
        let jobs = Jobs::default();
        jobs.lock().unwrap().auto_refine_passes = vec!["pass".into()];
        jobs.lock()
            .unwrap()
            .workbench
            .push(queue_row("pass", "succeeded", "image"));
        jobs.lock()
            .unwrap()
            .workbench
            .push(queue_row("mask", "succeeded", "sam3-mask"));
        jobs.lock()
            .unwrap()
            .workbench
            .push(queue_row("running", "running", "image"));
        // occupied = chain pass + running row; the terminal SAM intermediate is evictable.
        jobs.refine_slots_ok(18).unwrap();
        assert!(jobs.refine_slots_ok(19).is_err());
    }
}
