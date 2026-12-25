//! Read-only video reference frames; no WebView video decoder or persistent worker.
use crate::video_post::{identity, open_source, run_probe, run_tool};
use sha2::{Digest, Sha256};
use std::{
    io::{BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

static EXTRACTING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
/// Decoded mono 8 kHz audio of one waveform at most: a little over four and a half hours.
const PCM_LIMIT: u64 = 256 * 1024 * 1024;
static PEAKS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn thumbnail(path: &Path, seconds: f64, cache: &Path) -> Result<PathBuf, String> {
    if !seconds.is_finite() || !(0.0..=3600.0).contains(&seconds) {
        return Err(
            "Reference thumbnail time must be finite and between 0 and 3600 seconds".into(),
        );
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let demuxer = match ext.as_str() {
        "mp4" | "mov" | "m4v" => "mov",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "mpg" | "mpeg" => "mpeg",
        _ => return Err("Reference thumbnails require a video file".into()),
    };
    let file = open_source(path)?;
    let before = identity(&file)?;
    let source = dunce::canonicalize(path).map_err(|_| "Cannot resolve reference video")?;
    // A source can fade in from black; a t=0 ask (tile and strip previews)
    // takes a small positive offset so previews show content, not the opening.
    let seek = if seconds <= 0.0 {
        probe_duration(&source)
            .filter(|d| d.is_finite() && *d > 0.0)
            .map_or(seconds, |d| (d * 0.05).clamp(0.1, 0.5))
    } else {
        seconds
    };
    let key = Sha256::digest(format!(
        "reference-v1\0{}\0{before:?}\0{}",
        source.display(),
        seconds.to_bits()
    ));
    let target = cache.join(format!("{key:x}.png"));
    if target.is_file() {
        return Ok(target);
    }
    // The shared runner caps stdout at 1 MiB, stderr at 16 KiB and owns process-tree cleanup.
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command.args([
        "-v",
        "error",
        "-nostdin",
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "file",
        "-f",
        demuxer,
        "-probesize",
        "4194304",
        "-analyzeduration",
        "1000000",
        "-threads",
        "1",
    ]);
    if demuxer == "mov" {
        command.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
    }
    command
        .args(["-ss", &seek.to_string(), "-i"])
        .arg(&source)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-vf",
            "scale=320:320:force_original_aspect_ratio=decrease,setsar=1",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-pix_fmt",
            "rgb24",
            "-c:v",
            "png",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
    let bytes = run_probe(command, Duration::from_secs(10)).map_err(|error| {
        let kind = error.split(':').next().unwrap_or("VIDEO_PROBE");
        let message = format!("Reference thumbnail FFmpeg extraction failed ({kind}); check FFmpeg is on PATH and the video is decodable");
        crate::logs::native_logs_reference_media_detail(&message);
        message
    })?;
    // Seeking past EOF can succeed without producing a frame; never cache that as a PNG.
    let reader = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|error| {
            let message = "FFmpeg produced no reference thumbnail".to_string();
            crate::logs::native_logs_reference_media_detail(&message);
            let _ = error;
            message
        })?;
    let info = reader.info();
    if info.width == 0 || info.height == 0 || info.width.max(info.height) > 320 {
        return Err("FFmpeg reference thumbnail exceeded 320 pixels".into());
    }
    if identity(&file)? != before || identity(&open_source(path)?)? != before {
        return Err("Reference video changed during thumbnail extraction".into());
    }
    std::fs::create_dir_all(cache).map_err(|_| "Cannot create reference thumbnail cache")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(cache).map_err(|_| "Cannot stage reference thumbnail")?;
    temporary
        .write_all(&bytes)
        .map_err(|_| "Cannot write reference thumbnail")?;
    match temporary.persist_noclobber(&target) {
        Ok(_) => {}
        Err(error)
            if error.error.kind() == std::io::ErrorKind::AlreadyExists && target.is_file() => {}
        Err(_) => return Err("Cannot publish reference thumbnail".into()),
    }
    Ok(target)
}

/// Cached filmstrip sprite for scrubbing video tiles (PLAN L-07 F7): one PNG
/// holding `FILMSTRIP_FRAMES` evenly spaced frames side by side.
pub(crate) const FILMSTRIP_FRAMES: u32 = 10;
const FILMSTRIP_W: u32 = 192;
const FILMSTRIP_H: u32 = 108;

fn filmstrip(path: &Path, cache: &Path) -> Result<PathBuf, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let demuxer = match ext.as_str() {
        "mp4" | "mov" | "m4v" => "mov",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "mpg" | "mpeg" => "mpeg",
        _ => return Err("Reference filmstrips require a video file".into()),
    };
    let file = open_source(path)?;
    let before = identity(&file)?;
    let source = dunce::canonicalize(path).map_err(|_| "Cannot resolve reference video")?;
    let duration = probe_duration(&source)
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or("Filmstrip needs a video with a known duration")?;
    let key = Sha256::digest(format!("filmstrip-v1\0{}\0{before:?}", source.display()));
    let target = cache.join(format!("{key:x}.png"));
    if target.is_file() {
        return Ok(target);
    }
    let vf = format!("fps={FILMSTRIP_FRAMES}/{duration},scale={FILMSTRIP_W}:{FILMSTRIP_H}:force_original_aspect_ratio=decrease,pad={FILMSTRIP_W}:{FILMSTRIP_H}:(ow-iw)/2:(oh-ih)/2,setsar=1,tile={FILMSTRIP_FRAMES}x1");
    // The shared runner caps stdout at 1 MiB, stderr at 16 KiB and owns process-tree cleanup.
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command.args([
        "-v",
        "error",
        "-nostdin",
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "file",
        "-f",
        demuxer,
        "-probesize",
        "4194304",
        "-analyzeduration",
        "1000000",
        "-threads",
        "1",
    ]);
    if demuxer == "mov" {
        command.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
    }
    command.args(["-i"]).arg(&source).args([
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-vf",
        &vf,
        "-frames:v",
        "1",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-pix_fmt",
        "rgb24",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "pipe:1",
    ]);
    let bytes = run_probe(command, Duration::from_secs(30)).map_err(|error| {
        let kind = error.split(':').next().unwrap_or("VIDEO_PROBE");
        let message = format!("Reference filmstrip FFmpeg extraction failed ({kind}); check FFmpeg is on PATH and the video is decodable");
        crate::logs::native_logs_reference_media_detail(&message);
        message
    })?;
    let reader = png::Decoder::new(bytes.as_slice())
        .read_info()
        .map_err(|error| {
            let message = "FFmpeg produced no reference filmstrip".to_string();
            crate::logs::native_logs_reference_media_detail(&message);
            let _ = error;
            message
        })?;
    let info = reader.info();
    if info.width != FILMSTRIP_W * FILMSTRIP_FRAMES || info.height != FILMSTRIP_H {
        return Err("FFmpeg filmstrip has an unexpected size".into());
    }
    if identity(&file)? != before || identity(&open_source(path)?)? != before {
        return Err("Reference video changed during filmstrip extraction".into());
    }
    std::fs::create_dir_all(cache).map_err(|_| "Cannot create reference filmstrip cache")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(cache).map_err(|_| "Cannot stage reference filmstrip")?;
    temporary
        .write_all(&bytes)
        .map_err(|_| "Cannot write reference filmstrip")?;
    match temporary.persist_noclobber(&target) {
        Ok(_) => {}
        Err(error)
            if error.error.kind() == std::io::ErrorKind::AlreadyExists && target.is_file() => {}
        Err(_) => return Err("Cannot publish reference filmstrip".into()),
    }
    Ok(target)
}

fn probe_duration(source: &Path) -> Option<f64> {
    let mut command = Command::new(crate::managed_tools::program("ffprobe"));
    command.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "csv=p=0",
    ]);
    command.arg(source);
    String::from_utf8_lossy(&run_probe(command, Duration::from_secs(10)).ok()?)
        .trim()
        .parse()
        .ok()
}

fn finish<T>(result: Result<T, String>) -> Result<T, String> {
    if result.is_err() {
        crate::logs::native_logs_reference_media_error();
    }
    result
}

/// Audio peaks for the trim waveform (V-06): the first audio stream decoded to
/// mono 8 kHz s16le, per-bucket max of |sample|, normalized to 0..1. A source
/// without an audio stream answers an empty list (the UI hides the waveform).
/// The samples go through a temporary file, so a whole song or film fits.
fn peaks(path: &Path, buckets: usize) -> Result<Vec<f64>, String> {
    let buckets = buckets.clamp(16, 512);
    let _file = open_source(path)?;
    let source = dunce::canonicalize(path).map_err(|_| "Cannot resolve reference audio")?;
    let mut probe = Command::new(crate::managed_tools::program("ffprobe"));
    probe.args([
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=codec_type",
        "-of",
        "csv=p=0",
    ]);
    probe.arg(&source);
    let probed = run_probe(probe, Duration::from_secs(10)).map_err(|error| {
        let kind = error.split(':').next().unwrap_or("AUDIO_PROBE");
        let message = format!("Reference waveform FFprobe failed ({kind}); check FFmpeg is on PATH and the audio is decodable");
        crate::logs::native_logs_reference_media_detail(&message);
        message
    })?;
    if !String::from_utf8_lossy(&probed).contains("audio") {
        return Ok(vec![]);
    }
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command.args([
        "-v",
        "error",
        "-nostdin",
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "file",
        "-threads",
        "1",
        "-i",
    ]);
    command.arg(&source);
    command.args([
        "-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar", "8000", "-fs",
    ]);
    command.args([&PCM_LIMIT.to_string(), "-f", "s16le", "pipe:1"]);
    let mut decoded =
        tempfile::tempfile().map_err(|_| "Cannot stage the reference waveform audio")?;
    let sink = decoded
        .try_clone()
        .map_err(|_| "Cannot stage the reference waveform audio")?;
    let cancel = AtomicBool::new(false);
    run_tool(command, Duration::from_secs(60), &cancel, Some(sink)).map_err(|error| {
        let kind = error.split(':').next().unwrap_or("AUDIO_PROBE");
        let message = format!("Reference waveform FFmpeg extraction failed ({kind}); check FFmpeg is on PATH and the audio is decodable");
        crate::logs::native_logs_reference_media_detail(&message);
        message
    })?;
    let unreadable = |_| "Cannot read the reference waveform audio".to_string();
    let length = decoded.seek(SeekFrom::End(0)).map_err(unreadable)?;
    if length >= PCM_LIMIT {
        return Err("The audio is too long for a waveform".into());
    }
    let samples = (length / 2) as usize;
    if samples == 0 {
        return Ok(vec![]);
    }
    decoded.rewind().map_err(unreadable)?;
    let mut reader = BufReader::new(decoded);
    let per = (samples / buckets).max(1);
    let mut buckets_max = vec![0i32; buckets];
    let mut sample = [0u8; 2];
    for i in 0..samples.min(per * buckets) {
        reader.read_exact(&mut sample).map_err(unreadable)?;
        let level = i32::from(i16::from_le_bytes(sample)).abs();
        let slot = &mut buckets_max[i / per];
        *slot = level.max(*slot);
    }
    let global = buckets_max.iter().copied().max().unwrap_or(0);
    if global == 0 {
        return Ok(vec![0.0; buckets]);
    }
    Ok(buckets_max
        .iter()
        .map(|m| *m as f64 / global as f64)
        .collect())
}

/// Disk cache for `peaks`, keyed by canonical path, source identity and bucket
/// count, so each audio file is decoded once per identity. Stale or corrupt
/// cache entries are ignored and rewritten; cache write failures never fail the
/// call.
fn cached_peaks(path: &Path, buckets: usize, cache: &Path) -> Result<Vec<f64>, String> {
    let buckets = buckets.clamp(16, 512);
    let file = open_source(path)?;
    let before = identity(&file)?;
    let source = dunce::canonicalize(path).map_err(|_| "Cannot resolve reference audio")?;
    let key = Sha256::digest(format!(
        "peaks-v1\0{}\0{before:?}\0{buckets}",
        source.display()
    ));
    let target = cache.join(format!("{key:x}.json"));
    if target.is_file() {
        if let Ok(bytes) = std::fs::read(&target) {
            if let Ok(cached) = serde_json::from_slice::<Vec<f64>>(&bytes) {
                if (cached.is_empty() || cached.len() == buckets)
                    && cached
                        .iter()
                        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                {
                    return Ok(cached);
                }
            }
        }
    }
    let fresh = peaks(path, buckets)?;
    if let Ok(payload) = serde_json::to_vec(&fresh) {
        let _ = std::fs::create_dir_all(cache);
        let temporary = cache.join(format!("{key:x}.json.tmp-{}", std::process::id()));
        if std::fs::write(&temporary, payload).is_ok() {
            let _ = std::fs::rename(&temporary, &target);
        }
    }
    Ok(fresh)
}

/// Returns per-bucket audio peaks (0..1) for the trim waveform; empty when the
/// source carries no audio stream.
#[tauri::command]
pub async fn native_media_audio_peaks(
    app: tauri::AppHandle,
    path: String,
    buckets: usize,
) -> Result<Vec<f64>, String> {
    use tauri::Manager;
    let result = async {
        let cache = app
            .path()
            .app_cache_dir()
            .map_err(|e| e.to_string())?
            .join("audio-peaks");
        let permit = tokio::time::timeout(Duration::from_secs(30), PEAKS.acquire())
            .await
            .map_err(|_| "Reference waveform extraction is busy; try again")?
            .map_err(|_| "Reference waveform extraction is unavailable")?;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            finish(cached_peaks(Path::new(&path), buckets, &cache))
        })
        .await
        .map_err(|_| "Reference waveform worker failed".to_string())?
    }
    .await;
    finish(result)
}

/// Returns a cached PNG path for convertFileSrc, on every native platform.
#[tauri::command]
pub async fn native_media_reference_thumbnail(
    app: tauri::AppHandle,
    path: String,
    seconds: f64,
) -> Result<String, String> {
    use tauri::Manager;
    let result = async {
        let cache = app
            .path()
            .app_cache_dir()
            .map_err(|e| e.to_string())?
            .join("reference-thumbnails");
        let permit = tokio::time::timeout(Duration::from_secs(30), EXTRACTING.acquire())
            .await
            .map_err(|_| "Reference thumbnail extraction is busy; try again")?
            .map_err(|_| "Reference thumbnail extraction is unavailable")?;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            finish(thumbnail(Path::new(&path), seconds, &cache).and_then(|p| {
                p.into_os_string()
                    .into_string()
                    .map_err(|_| "Thumbnail path is not UTF-8".into())
            }))
        })
        .await
        .map_err(|_| "Reference thumbnail worker failed".to_string())?
    }
    .await;
    finish(result)
}

/// Returns a cached PNG path for a `FILMSTRIP_FRAMES`-frame filmstrip sprite,
/// for scrubbing video tiles; one decode per source identity.
#[tauri::command]
pub async fn native_media_filmstrip(app: tauri::AppHandle, path: String) -> Result<String, String> {
    use tauri::Manager;
    let result = async {
        let cache = app
            .path()
            .app_cache_dir()
            .map_err(|e| e.to_string())?
            .join("filmstrips");
        let permit = tokio::time::timeout(Duration::from_secs(30), EXTRACTING.acquire())
            .await
            .map_err(|_| "Reference filmstrip extraction is busy; try again")?
            .map_err(|_| "Reference filmstrip extraction is unavailable")?;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            finish(filmstrip(Path::new(&path), &cache).and_then(|p| {
                p.into_os_string()
                    .into_string()
                    .map_err(|_| "Filmstrip path is not UTF-8".into())
            }))
        })
        .await
        .map_err(|_| "Reference filmstrip worker failed".to_string())?
    }
    .await;
    finish(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_time_and_paths_without_cache_writes() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        for seconds in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 3600.01] {
            assert!(thumbnail(&root.path().join("video.mp4"), seconds, &cache)
                .unwrap_err()
                .contains("time"));
        }
        for path in [
            PathBuf::from("relative.mp4"),
            root.path().join("missing.mp4"),
            root.path().join("image.png"),
        ] {
            assert!(thumbnail(&path, 0.0, &cache).is_err());
        }
        std::fs::create_dir(root.path().join("directory.mp4")).unwrap();
        assert!(thumbnail(&root.path().join("directory.mp4"), 0.0, &cache).is_err());
        assert!(!cache.exists());
    }

    #[test]
    fn real_ffmpeg_peaks_follow_audio_content_and_silence() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; reference waveform fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let tone = root.path().join("tone.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=1",
            "-c:a",
            "aac",
        ]);
        fixture.arg(&tone);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let tone_peaks = peaks(&tone, 32).unwrap();
        assert_eq!(tone_peaks.len(), 32);
        assert!(tone_peaks.iter().all(|p| (0.0..=1.0).contains(p)));
        assert_eq!(tone_peaks.iter().cloned().fold(0.0f64, f64::max), 1.0);
        let silent = root.path().join("silence.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=sample_rate=44100",
            "-t",
            "1",
            "-c:a",
            "aac",
        ]);
        fixture.arg(&silent);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        assert!(peaks(&silent, 32).unwrap().iter().all(|p| *p == 0.0));
        let video_only = root.path().join("video-only.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=64x64:r=4:d=0.5",
            "-c:v",
            "mpeg4",
        ]);
        fixture.arg(&video_only);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        assert_eq!(peaks(&video_only, 32).unwrap(), Vec::<f64>::new());
        assert!(peaks(&root.path().join("missing.mp4"), 32).is_err());
    }

    #[test]
    fn a_whole_song_has_a_waveform_that_follows_it() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; long waveform fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let song = root.path().join("song.flac");
        let mut fixture = Command::new("ffmpeg");
        // Three minutes: loud first half, quiet second half.
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=16000:duration=180",
            "-af",
            "volume='if(lt(t,90),1,0.25)':eval=frame",
        ]);
        fixture.arg(&song);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let wave = peaks(&song, 48).unwrap();
        assert_eq!(wave.len(), 48);
        assert!(wave[..23].iter().all(|p| *p > 0.9), "{wave:?}");
        assert!(
            wave[25..].iter().all(|p| (0.2..0.3).contains(p)),
            "{wave:?}"
        );
    }

    #[test]
    fn cached_peaks_decode_once_and_follow_file_changes() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; cached waveform fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let tone = root.path().join("tone.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=1",
            "-c:a",
            "aac",
        ]);
        fixture.arg(&tone);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let first = cached_peaks(&tone, 32, &cache).unwrap();
        assert_eq!(first.len(), 32);
        let json_files = || {
            std::fs::read_dir(&cache)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
                .collect::<Vec<_>>()
        };
        assert_eq!(json_files().len(), 1);
        // Overwrite the cache entry: the next call must read it instead of decoding.
        std::fs::write(
            json_files()[0].path(),
            serde_json::to_vec(&vec![0.5f64; 32]).unwrap(),
        )
        .unwrap();
        let reused = cached_peaks(&tone, 32, &cache).unwrap();
        assert!(reused.iter().all(|p| *p == 0.5));
        // Regenerate the tone with a different duration: new identity, new key.
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=2",
            "-c:a",
            "aac",
            "-y",
        ]);
        fixture.arg(&tone);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let regenerated = cached_peaks(&tone, 32, &cache).unwrap();
        assert!(!regenerated.iter().all(|p| *p == 0.5));
    }

    #[test]
    fn cached_peaks_rejects_invalid_cache_contents() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; cached waveform fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let tone = root.path().join("tone.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=1",
            "-c:a",
            "aac",
        ]);
        fixture.arg(&tone);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        cached_peaks(&tone, 32, &cache).unwrap();
        let json: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
            .collect();
        assert_eq!(json.len(), 1);
        std::fs::write(json[0].path(), b"[2.0]").unwrap();
        let repaired = cached_peaks(&tone, 32, &cache).unwrap();
        assert_eq!(repaired.len(), 32);
        assert!(repaired.iter().all(|p| (0.0..=1.0).contains(p)));
    }

    #[test]
    fn real_ffmpeg_t0_previews_offset_past_an_opening_black_frame() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; fade fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let source = root.path().join("fade.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=64x64:r=10:d=0.05",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=64x64:r=10:d=1",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
            "-c:v",
            "mpeg4",
            "-threads",
            "1",
        ]);
        fixture.arg(&source);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let frame = thumbnail(&source, 0.0, &cache).unwrap();
        let bytes = std::fs::read(&frame).unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        assert!(reader.info().width <= 320);
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels).unwrap();
        // rgb24: red high, green/blue low -> a content frame, not the black opening.
        assert!(pixels[0] > 200 && pixels[1] < 30 && pixels[2] < 30);
    }

    #[test]
    fn errors_reach_shared_reference_logging_without_paths() {
        let result: Result<(), String> = finish(Err("private-video.mp4".into()));
        assert!(result.is_err());
        assert!(crate::logs::native_logs(0)
            .iter()
            .any(|entry| entry.source == crate::logs::Source::Deas
                && entry.text.starts_with("ERROR: Studio ReferenceMedia")
                && !entry.text.contains("private-video.mp4")));
    }

    #[test]
    fn real_ffmpeg_frames_follow_trim_and_cache_without_touching_source() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; reference thumbnail fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("reference ü space.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=640x360:r=4:d=1",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=640x360:r=4:d=1",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map",
                "[v]",
                "-c:v",
                "mpeg4",
                "-threads",
                "1",
            ])
            .arg(&source);
        run_probe(fixture, Duration::from_secs(10)).unwrap();
        let original = std::fs::read(&source).unwrap();
        let cache = root.path().join("cache");
        let first = thumbnail(&source, 0.0, &cache).unwrap();
        let later = thumbnail(&source, 1.5, &cache).unwrap();
        assert_ne!(first, later);
        let pixels = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
            assert_eq!((reader.info().width, reader.info().height), (320, 180));
            let mut pixels = vec![0; reader.output_buffer_size()];
            reader.next_frame(&mut pixels).unwrap();
            pixels
        };
        let red = pixels(&first);
        let blue = pixels(&later);
        assert!(red[0] > 200 && red[2] < 30);
        assert!(blue[2] > 200 && blue[0] < 30);
        let modified = std::fs::metadata(&first).unwrap().modified().unwrap();
        assert_eq!(thumbnail(&source, 0.0, &cache).unwrap(), first);
        assert_eq!(
            std::fs::metadata(&first).unwrap().modified().unwrap(),
            modified
        );
        assert!(thumbnail(&source, 3600.0, &cache).is_err());
        let corrupt = root.path().join("corrupt.mp4");
        std::fs::write(&corrupt, b"not a video at all").unwrap();
        assert!(thumbnail(&corrupt, 0.0, &cache).is_err());
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 2);
        assert_eq!(std::fs::read(&source).unwrap(), original);

        let mut audio = Command::new("ffmpeg");
        let audio_path = root.path().join("audio-only.mp4");
        audio
            .args([
                "-v", "error", "-nostdin", "-f", "lavfi", "-i", "anullsrc", "-t", "0.1", "-c:a",
                "aac",
            ])
            .arg(&audio_path);
        run_probe(audio, Duration::from_secs(10)).unwrap();
        assert!(thumbnail(&audio_path, 0.0, &cache).is_err());
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 2);

        // A source mutation must not reuse its previous cached frame.
        let replacement = root.path().join("replacement.mp4");
        std::fs::copy(&source, &replacement).unwrap();
        let previous = thumbnail(&replacement, 0.0, &cache).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&replacement)
            .unwrap()
            .write_all(b"cache invalidation")
            .unwrap();
        assert_ne!(thumbnail(&replacement, 0.0, &cache).unwrap(), previous);
    }

    #[test]
    fn real_ffmpeg_filmstrip_is_one_cached_sprite() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("ffmpeg unavailable; filmstrip fixture skipped");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let clip = root.path().join("clip.mp4");
        let mut fixture = Command::new("ffmpeg");
        fixture.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=24:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ]);
        fixture.arg(&clip);
        run_probe(fixture, Duration::from_secs(20)).unwrap();
        let first = filmstrip(&clip, &cache).unwrap();
        let reader = png::Decoder::new(std::fs::File::open(&first).unwrap())
            .read_info()
            .unwrap();
        let info = reader.info();
        assert_eq!(
            (info.width, info.height),
            (FILMSTRIP_W * FILMSTRIP_FRAMES, FILMSTRIP_H)
        );
        let second = filmstrip(&clip, &cache).unwrap();
        assert_eq!(first, second);
        let pngs = std::fs::read_dir(&cache)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map(|x| x == "png").unwrap_or(false))
            .count();
        assert_eq!(pngs, 1);
    }

    #[test]
    fn filmstrip_rejects_non_video_paths_without_cache_writes() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        std::fs::write(root.path().join("image.png"), b"").unwrap();
        assert!(filmstrip(&root.path().join("image.png"), &cache).is_err());
        assert!(filmstrip(&root.path().join("missing.mp4"), &cache).is_err());
        assert!(!cache.exists());
    }
}
