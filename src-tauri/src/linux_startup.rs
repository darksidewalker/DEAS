// The test build's empty main() calls none of the startup hooks.
#![cfg_attr(test, allow(dead_code))]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;

/// Normalise the file-creation mask before any thread, worker process or child exists.
/// DEAS's owned-environment checks (`backend::identity`, `downloads::fs::validate_directory`,
/// `settings_move::safe_dir`) refuse anything group/world writable, but most paths inside an
/// environment are created by child processes DEAS does not write itself - uv's managed Python
/// and venv, `git checkout` of ComfyUI and the node packs, the ComfyUI backend itself. A mode
/// argument in a `mkdir`/`open` call is itself masked by the umask, so a host whose default is
/// `0002` (user private groups: most distributions) produced an environment that failed DEAS's
/// own check right after installing it (issue #50).
/// Only ever tightens: a stricter user umask such as `0077` is kept as it is.
pub fn normalize_umask() {
    // SAFETY: umask(2) is a process-wide syscall with no memory aliasing. main() calls this first,
    // before GTK, WebKit or any DEAS worker thread. The test build's main() is empty, so no test
    // ever changes the process mask: that would race with other tests' permission fixtures.
    let current = unsafe { libc::umask(0o022) };
    let wanted = tightened_umask(current);
    if wanted != current {
        unsafe { libc::umask(wanted) };
    }
}

/// The mask to install for `current`: clears the group/other write bits and nothing else, so a
/// stricter user umask (private files) survives.
fn tightened_umask(current: u32) -> u32 {
    current | 0o022
}

/// Apply process-local compatibility defaults before GTK/WebKit or worker threads start.
/// Explicit user overrides (including empty values) remain authoritative.
pub fn configure() {
    for (name, value) in [
        // WebKitGTK's GPU (DMA-BUF) renderer dies with a Wayland protocol error under NVIDIA explicit sync;
        // disabling the sync keeps GPU rendering (CPU rendering made every control feel sluggish).
        ("__NV_DISABLE_EXPLICIT_SYNC", "1"),
        // GTK tries available backends in order; X11-only sessions skip Wayland.
        ("GDK_BACKEND", "wayland,x11"),
    ] {
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, value);
        }
    }
    // NVIDIA's video DMA-BUF sink can display green frames; keep the rest of GPU rendering.
    // NVDEC decoders output CUDA memory WebKit cannot convert: <video> freezes on its first frame.
    // Rank 0 lets decodebin pick the software (gst-libav) decoders instead.
    if Path::new("/sys/module/nvidia").exists() {
        for (name, value) in [
            ("WEBKIT_GST_DMABUF_SINK_DISABLED", "1"),
            ("GST_PLUGIN_FEATURE_RANK", NVDEC_DEMOTED),
        ] {
            if std::env::var_os(name).is_none() {
                std::env::set_var(name, value);
            }
        }
        // B-12 (owner reproduction 2026-12-13): an external VRAM load makes the NVIDIA driver
        // pin gigabytes of system RAM while WebKitGTK's DMA-BUF renderer starts failing its own
        // allocations - the whole desktop froze until the kernel OOM killer recovered it. One
        // bounded probe at startup; when the least-free GPU sits below the floor the renderer is
        // disabled and the UI degrades to CPU presentation instead. An explicit
        // WEBKIT_DISABLE_DMABUF_RENDERER (including "0") stays authoritative, as everywhere here.
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            if let Some(least) =
                free_vram_bytes().and_then(|free| dmabuf_degrade(&free, DMABUF_VRAM_FLOOR_BYTES))
            {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
                deas::logs::push(
                    deas::logs::Source::Deas,
                    &format!(
                        "INFO: Linux startup: the least-free GPU reports {} MiB of free VRAM, below the {} MiB floor; the WebKit DMA-BUF renderer is disabled and the UI degrades to CPU presentation",
                        least / (1024 * 1024),
                        DMABUF_VRAM_FLOOR_BYTES / (1024 * 1024),
                    ),
                );
            }
        }
    }
}

/// The free-VRAM floor (bytes) below which the startup probe disables WebKit's DMA-BUF
/// renderer: the 2026-12-13 reproduction observed the renderer's allocations failing at
/// ~300 MiB free, so 512 MiB keeps a margin while a healthy idle card (gibabytes free)
/// never trips it.
const DMABUF_VRAM_FLOOR_BYTES: u64 = 512 * 1024 * 1024;

/// The least-free GPU's bytes when they fall below the floor. `None` - no readable GPU, an
/// empty probe, or every GPU comfortably above the floor - never degrades the renderer.
fn dmabuf_degrade(free_bytes: &[u64], floor_bytes: u64) -> Option<u64> {
    free_bytes
        .iter()
        .min()
        .copied()
        .filter(|&least| least < floor_bytes)
}

/// Parses `nvidia-smi --query-gpu=memory.free --format=csv,noheader,nounits` output: one
/// MiB integer per GPU. All-or-nothing - a single unexpected line means an unreadable probe.
fn parse_free_vram(output: &str) -> Option<Vec<u64>> {
    let free: Vec<u64> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.parse::<u64>()
                .ok()
                .map(|mib| mib.saturating_mul(1024 * 1024))
        })
        .collect::<Option<Vec<u64>>>()?;
    (!free.is_empty()).then_some(free)
}

/// One bounded `nvidia-smi` query for the free VRAM of every GPU, in bytes. `None` on any
/// unreadable answer (no binary, timeout, unexpected output): the renderer then stays on
/// rather than degrade on a guess. Every GPU is queried - the display GPU is not identifiable
/// from here, and the least-free one is the conservative reading.
fn free_vram_bytes() -> Option<Vec<u64>> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut command = Command::new("nvidia-smi");
    command.args([
        // `memory.free` is the exact nvidia-smi CSV field; `nounits` keeps plain MiB integers.
        "--query-gpu=memory.free",
        "--format=csv,noheader,nounits",
    ]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Never inherit into a process group the startup cannot clean up afterwards.
    command.process_group(0);
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // Bounded wait: a sick driver must not stall the startup. One integer per GPU stays far
    // below a pipe buffer, so polling for the exit before reading cannot deadlock on it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => break None,
        }
    };
    if !matches!(status, Some(ref s) if s.success()) {
        // Timeout or failed exit: never leave the probe behind.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
        return None;
    }
    let mut output = String::new();
    stdout.read_to_string(&mut output).ok()?;
    parse_free_vram(&output)
}

const NVDEC_DEMOTED: &str = "nvh264dec:0,nvh265dec:0,nvav1dec:0,nvvp8dec:0,nvvp9dec:0,nvjpegdec:0,nvmpeg2videodec:0,nvmpeg4videodec:0,nvmpegvideodec:0";

// Element WebKit needs, plugin file, bytes. See ../gstreamer/README.md for provenance.
#[cfg(target_arch = "x86_64")]
const GST_PLUGINS: [(&CStr, &str, &[u8]); 4] = [
    (
        c"autoaudiosink",
        "libgstautodetect.so",
        include_bytes!("../gstreamer/libgstautodetect.so"),
    ),
    (
        c"qtdemux",
        "libgstisomp4.so",
        include_bytes!("../gstreamer/libgstisomp4.so"),
    ),
    (
        c"matroskademux",
        "libgstmatroska.so",
        include_bytes!("../gstreamer/libgstmatroska.so"),
    ),
    (
        c"scaletempo",
        "libgstaudiofx.so",
        include_bytes!("../gstreamer/libgstaudiofx.so"),
    ),
];

/// WebKitGTK aborts on every `<video>` without `autoaudiosink` and cannot demux MP4/WebM
/// without gst-plugins-good. Expose bundled copies of exactly the elements the host lacks;
/// the inherited GST_PLUGIN_PATH reaches the WebKit web process. Call before any webview exists.
pub fn provide_gstreamer_plugins() {
    #[cfg(target_arch = "x86_64")]
    if let Err(error) = provide_gst_plugins() {
        log_gstreamer_failure(&error);
    }
}

#[cfg(target_arch = "x86_64")]
fn log_gstreamer_failure(error: &std::io::Error) {
    deas::logs::push(
        deas::logs::Source::Deas,
        &format!("ERROR: Linux playback plugin-cache: bundled plugins unavailable ({:?}); check cache permissions/storage", error.kind()),
    );
}

#[cfg(target_arch = "x86_64")]
fn provide_gst_plugins() -> std::io::Result<()> {
    let Some(present) = host_gst_elements(&GST_PLUGINS.map(|(element, ..)| element)) else {
        return Ok(());
    };
    let Some(cache) = std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))
    else {
        return Ok(());
    };
    let dir = cache.join("com.dasiwa.deas/gstreamer");
    let plugins: Vec<_> = GST_PLUGINS
        .iter()
        .zip(present)
        .map(|(&(_, name, bytes), present)| (name, (!present).then_some(bytes)))
        .collect();
    if sync_plugins(&dir, &plugins)? {
        let mut paths: Vec<_> = std::env::var_os("GST_PLUGIN_PATH")
            .map(|value| std::env::split_paths(&value).collect())
            .unwrap_or_default();
        paths.push(dir);
        std::env::set_var(
            "GST_PLUGIN_PATH",
            std::env::join_paths(paths).map_err(std::io::Error::other)?,
        );
    }
    Ok(())
}

/// Writes plugins given bytes and removes the rest, so a later host install is never shadowed
/// by a stale copy. Returns whether any plugin is provided.
fn sync_plugins(dir: &Path, plugins: &[(&str, Option<&[u8]>)]) -> std::io::Result<bool> {
    std::fs::create_dir_all(dir)?;
    for (name, bytes) in plugins {
        let path = dir.join(name);
        match bytes {
            Some(bytes) if std::fs::read(&path).ok().as_deref() != Some(*bytes) => {
                // Rename, never rewrite in place: another running DEAS may have the file mapped.
                let staged = dir.join(format!(".{name}.{}", std::process::id()));
                std::fs::write(&staged, bytes)?;
                std::fs::rename(&staged, &path)?;
            }
            Some(_) => {}
            None => match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            },
        }
    }
    Ok(plugins.iter().any(|(_, bytes)| bytes.is_some()))
}

/// Asks the host GStreamer (already a WebKitGTK dependency) which elements it can create.
fn host_gst_elements<const N: usize>(elements: &[&CStr; N]) -> Option<[bool; N]> {
    // SAFETY: documented GStreamer 1.x C signatures; the library handle is intentionally kept open.
    unsafe {
        let lib = libc::dlopen(
            c"libgstreamer-1.0.so.0".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_GLOBAL,
        );
        if lib.is_null() {
            return None;
        }
        let symbol = |name: &CStr| libc::dlsym(lib, name.as_ptr());
        let (init, find, unref) = (
            symbol(c"gst_init_check"),
            symbol(c"gst_element_factory_find"),
            symbol(c"gst_object_unref"),
        );
        if init.is_null() || find.is_null() || unref.is_null() {
            return None;
        }
        let init: extern "C" fn(*mut c_int, *mut c_void, *mut c_void) -> c_int =
            std::mem::transmute(init);
        let find: extern "C" fn(*const c_char) -> *mut c_void = std::mem::transmute(find);
        let unref: extern "C" fn(*mut c_void) = std::mem::transmute(unref);
        if init(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
        {
            return None;
        }
        Some(elements.map(|element| {
            let factory = find(element.as_ptr());
            if !factory.is_null() {
                unref(factory);
            }
            !factory.is_null()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        configure, dmabuf_degrade, host_gst_elements, parse_free_vram, sync_plugins,
        tightened_umask, DMABUF_VRAM_FLOOR_BYTES,
    };
    use std::path::Path;

    // Issue #50: DEAS's child processes must never create group/world writable entries, while a
    // deliberately strict umask keeps the user's private files private.
    #[test]
    fn umask_normalisation_only_clears_write_bits() {
        for (current, wanted) in [
            (0o000, 0o022),
            (0o002, 0o022),
            (0o022, 0o022),
            (0o007, 0o027),
            (0o027, 0o027),
            (0o077, 0o077),
        ] {
            assert_eq!(tightened_umask(current), wanted);
        }
    }

    #[test]
    fn host_gstreamer_probe() {
        assert_eq!(
            host_gst_elements(&[c"fakesink", c"deas-no-such-element"]),
            Some([true, false])
        );
    }

    #[test]
    fn plugins_are_written_kept_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("libgsta.so");
        assert!(sync_plugins(dir.path(), &[("libgsta.so", Some(b"one"))]).unwrap());
        assert!(sync_plugins(dir.path(), &[("libgsta.so", Some(b"two"))]).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert!(!sync_plugins(dir.path(), &[("libgsta.so", None)]).unwrap());
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "no staged leftovers"
        );
    }

    // This binary's only environment-mutating test; no GTK or worker threads run.
    #[test]
    fn defaults_and_explicit_overrides() {
        let names = [
            "__NV_DISABLE_EXPLICIT_SYNC",
            "GDK_BACKEND",
            "WEBKIT_GST_DMABUF_SINK_DISABLED",
            "GST_PLUGIN_FEATURE_RANK",
            "WEBKIT_DISABLE_DMABUF_RENDERER",
        ];
        let original = names.map(std::env::var_os);
        for name in names {
            std::env::remove_var(name);
        }
        configure();
        assert_eq!(std::env::var(names[0]).unwrap(), "1");
        assert_eq!(std::env::var(names[1]).unwrap(), "wayland,x11");
        let nvidia = Path::new("/sys/module/nvidia").exists();
        assert_eq!(std::env::var_os(names[2]), nvidia.then(|| "1".into()));
        assert_eq!(
            std::env::var_os(names[3]),
            nvidia.then(|| super::NVDEC_DEMOTED.into())
        );

        for backend in ["wayland", "x11", ""] {
            std::env::set_var(names[0], "0");
            std::env::set_var(names[1], backend);
            std::env::set_var(names[2], backend);
            std::env::set_var(names[3], backend);
            std::env::set_var(names[4], backend);
            configure();
            assert_eq!(std::env::var(names[0]).unwrap(), "0");
            assert_eq!(std::env::var(names[1]).unwrap(), backend);
            assert_eq!(std::env::var(names[2]).unwrap(), backend);
            assert_eq!(std::env::var(names[3]).unwrap(), backend);
            // The automatic B-12 degradation never second-guesses an explicit value; the
            // probe's own verdict on a given host is not asserted (it changes with live VRAM).
            assert_eq!(std::env::var(names[4]).unwrap(), backend);
        }
        #[cfg(target_arch = "x86_64")]
        {
            super::log_gstreamer_failure(&std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "/private/path must not reach Logs",
            ));
            assert!(deas::logs::native_logs(0).iter().any(|entry| {
                entry.text.contains("ERROR: Linux playback plugin-cache:")
                    && entry.text.contains("PermissionDenied")
                    && !entry.text.contains("/private/path")
            }));
        }
        for (name, value) in names.into_iter().zip(original) {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }

    // B-12: the degradation is a pure decision the probe only feeds; the floor boundary and
    // the least-free reading are pinned here so no host's live VRAM can make them flaky.
    #[test]
    fn dmabuf_degrade_rule() {
        let mib = 1024 * 1024;
        assert_eq!(dmabuf_degrade(&[], DMABUF_VRAM_FLOOR_BYTES), None);
        assert_eq!(dmabuf_degrade(&[600 * mib], DMABUF_VRAM_FLOOR_BYTES), None);
        assert_eq!(
            dmabuf_degrade(&[512 * mib], DMABUF_VRAM_FLOOR_BYTES),
            None,
            "exactly at the floor keeps the renderer"
        );
        assert_eq!(
            dmabuf_degrade(&[511 * mib], DMABUF_VRAM_FLOOR_BYTES),
            Some(511 * mib)
        );
        assert_eq!(
            dmabuf_degrade(&[300 * mib, 8192 * mib], DMABUF_VRAM_FLOOR_BYTES),
            Some(300 * mib),
            "the least-free GPU decides"
        );
    }

    #[test]
    fn free_vram_parsing_is_all_or_nothing() {
        let mib = 1024 * 1024;
        assert_eq!(
            parse_free_vram("300\n8192\n"),
            Some(vec![300 * mib, 8192 * mib])
        );
        assert_eq!(parse_free_vram("  300  \n"), Some(vec![300 * mib]));
        assert_eq!(parse_free_vram(""), None);
        assert_eq!(parse_free_vram("\n\n"), None);
        assert_eq!(parse_free_vram("abc\n"), None);
        assert_eq!(
            parse_free_vram("300\nbad\n"),
            None,
            "one bad line voids the probe"
        );
    }
}
