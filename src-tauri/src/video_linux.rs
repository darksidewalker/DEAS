//! GTK-owned render contexts; only nonblocking libmpv commands/events on the UI thread.
use super::{
    pair::{Mode, Pair, Sound, View},
    Action,
};
use gtk::prelude::*;
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{c_char, c_int, c_void, CStr, CString},
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::Manager;
#[path = "video_pair_gl.rs"]
mod pair_gl;
use pair_gl::Compositor;
type Ptr = *mut c_void;
#[repr(C)]
struct Param {
    kind: c_int,
    data: Ptr,
}
#[repr(C)]
struct Init {
    get: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    ctx: Ptr,
}
#[repr(C)]
struct Fbo {
    id: c_int,
    width: c_int,
    height: c_int,
    format: c_int,
}
#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply: u64,
    data: Ptr,
}
#[repr(C)]
struct Property {
    name: *const c_char,
    format: c_int,
    data: Ptr,
}
macro_rules! api {
 ($($name:ident: $ty:ty),* $(,)?) => {
 struct Api { _library:libloading::Library,$($name:$ty),* }
 impl Api { unsafe fn load()->Result<Self,String> {
 let library=libloading::Library::new(std::env::var_os("DEAS_LIBMPV").unwrap_or_else(||"libmpv.so.2".into())).map_err(|_|"Install libmpv.so.2 (or set DEAS_LIBMPV)".to_string())?;
 $(let $name=*library.get::<$ty>(concat!(stringify!($name),"\0").as_bytes()).map_err(|_|"Incompatible libmpv".to_string())?;)*
 Ok(Self{_library:library,$($name),*})
 } }
 };
}
api! {
 mpv_create:unsafe extern "C" fn()->Ptr,
 mpv_initialize:unsafe extern "C" fn(Ptr)->c_int,
 mpv_set_option_string:unsafe extern "C" fn(Ptr,*const c_char,*const c_char)->c_int,
 mpv_command_async:unsafe extern "C" fn(Ptr,u64,*const *const c_char)->c_int,
 mpv_observe_property:unsafe extern "C" fn(Ptr,u64,*const c_char,c_int)->c_int,
 mpv_wait_event:unsafe extern "C" fn(Ptr,f64)->*const Event,
 mpv_terminate_destroy:unsafe extern "C" fn(Ptr),
 mpv_render_context_create:unsafe extern "C" fn(*mut Ptr,Ptr,*mut Param)->c_int,
 mpv_render_context_render:unsafe extern "C" fn(Ptr,*mut Param)->c_int,
 mpv_render_context_free:unsafe extern "C" fn(Ptr),
 mpv_render_context_set_update_callback:unsafe extern "C" fn(Ptr,Option<unsafe extern "C" fn(Ptr)>,Ptr),
}
#[link(name = "EGL")]
extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> Ptr;
}
#[link(name = "GL")]
extern "C" {
    fn glGetIntegerv(name: u32, value: *mut c_int);
    fn glGetString(name: u32) -> *const c_char;
    fn glBindFramebuffer(target: u32, id: u32);
    fn glReadPixels(x: c_int, y: c_int, w: c_int, h: c_int, format: u32, kind: u32, data: Ptr);
    fn glGetError() -> u32;
}
unsafe extern "C" fn get_proc(_: Ptr, name: *const c_char) -> Ptr {
    eglGetProcAddress(name)
}
unsafe fn gl_symbol(name: *const c_char) -> Ptr {
    eglGetProcAddress(name)
}
unsafe extern "C" fn redraw(data: Ptr) {
    (*(data as *const AtomicBool)).store(true, Ordering::Release);
}
/// The two-video half of a player (PLAN R-01).
struct Comparison {
    pair: Pair,
    view: Cell<View>,
    /// Set by a new decoded pair of frames, not by a changed view.
    fresh: Cell<bool>,
    gl: RefCell<Option<Compositor>>,
}
impl Comparison {
    /// The picture's place in the widget, in its logical pixels.
    fn place(&self, area: &gtk::GLArea) -> super::pair::Rect {
        self.view.get().place(
            &self.pair,
            area.allocated_width() as f64,
            area.allocated_height() as f64,
        )
    }
    fn change(&self, area: &gtk::GLArea, change: impl FnOnce(&mut View)) {
        let mut view = self.view.get();
        change(&mut view);
        self.view.set(view);
        area.queue_render();
    }
}
struct Player {
    api: Api,
    handle: Ptr,
    context: Cell<Ptr>,
    dirty: AtomicBool,
    status: RefCell<Value>,
    id: String,
    _temporary: Option<std::sync::Arc<tempfile::NamedTempFile>>,
    probe: bool,
    frames: Cell<u64>,
    crop: Cell<bool>,
    audio_only: Cell<bool>,
    repeat: bool,
    path: PathBuf,
    loaded: Cell<bool>,
    comparison: Option<Comparison>,
}
impl Player {
    fn check(code: c_int) -> Result<(), String> {
        if code < 0 {
            Err(format!("libmpv operation failed ({code})"))
        } else {
            Ok(())
        }
    }
    fn fail(&self, message: &str) {
        let mut status = self.status.borrow_mut();
        if status["error"].as_str() != Some(message) {
            super::notice(&self.id, "playback", true);
            status["error"] = json!(message);
        }
    }
    fn command(&self, args: &[&str]) -> Result<(), String> {
        let strings: Result<Vec<_>, _> = args.iter().map(|s| CString::new(*s)).collect();
        let strings = strings.map_err(|_| "Invalid video argument".to_string())?;
        let mut pointers: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
        pointers.push(std::ptr::null());
        Self::check(unsafe { (self.api.mpv_command_async)(self.handle, 0, pointers.as_ptr()) })
    }
    /// Starts the file once. Video loads when its surface realizes (the render context exists then); an audio-only preview
    /// never shows its surface, so it loads from its first bounds update instead.
    fn load(&self) -> Result<(), String> {
        if self.loaded.replace(true) {
            return Ok(());
        }
        if let Some(c) = &self.comparison {
            let external = c.pair.external.to_str().ok_or("Video path is not UTF-8")?;
            self.command(&["change-list", "external-files", "append", external])?;
        }
        self.command(&[
            "loadfile",
            self.path.to_str().ok_or("Video path is not UTF-8")?,
            "replace",
        ])
    }
    fn set_paused(&self, paused: bool) -> Result<(), String> {
        if !paused {
            self.clear_crop()?;
        }
        if !paused && self.status.borrow()["ended"] == true {
            self.command(&["seek", "0", "absolute+exact"])?;
        }
        self.command(&["set", "pause", if paused { "yes" } else { "no" }])
    }
    fn clear_crop(&self) -> Result<(), String> {
        if self.crop.get() {
            self.command(&["set", "file-local-options/end", "none"])?;
            self.command(&[
                "set",
                "file-local-options/loop-file",
                if self.repeat { "inf" } else { "no" },
            ])?;
            self.crop.set(false);
        }
        Ok(())
    }
    fn poll(&self) {
        for _ in 0..100 {
            unsafe {
                let event = &*(self.api.mpv_wait_event)(self.handle, 0.0);
                if event.id == 0 {
                    break;
                }
                if event.error < 0 {
                    self.fail("Video decode or control failed; see Logs");
                }
                if event.id == 7 && !event.data.is_null() {
                    // mpv_event_end_file starts with reason and error.
                    let end = event.data as *const c_int;
                    if *end == 4 {
                        self.fail("Cannot decode this video");
                    }
                }
                if event.id == 22 && !event.data.is_null() {
                    let p = &*(event.data as *const Property);
                    if p.data.is_null() {
                        continue;
                    }
                    let key = match CStr::from_ptr(p.name).to_bytes() {
                        b"time-pos" => "position",
                        b"duration" => "duration",
                        b"width" => "width",
                        b"height" => "height",
                        b"pause" => "paused",
                        b"mute" => "muted",
                        b"volume" => "volume",
                        b"eof-reached" => "ended",
                        b"estimated-frame-number" => "frame",
                        // The container rate wins; the decoder's estimate fills in when it is absent.
                        b"container-fps" => "fps",
                        b"estimated-vf-fps"
                            if self.status.borrow()["fps"].as_f64().unwrap_or(0.0) <= 0.0 =>
                        {
                            "fps"
                        }
                        _ => continue,
                    };
                    let value = match p.format {
                        3 => json!(*(p.data as *const c_int) != 0),
                        4 => json!(*(p.data as *const i64)),
                        5 => json!(*(p.data as *const f64)),
                        _ => continue,
                    };
                    self.status.borrow_mut()[key] = value;
                }
            }
        }
    }
    fn free_render(&self, area: &gtk::GLArea) {
        let ctx = self.context.replace(std::ptr::null_mut());
        if !ctx.is_null() {
            area.make_current();
            if let Some(c) = &self.comparison {
                c.gl.replace(None);
            }
            unsafe {
                (self.api.mpv_render_context_set_update_callback)(ctx, None, std::ptr::null_mut());
                (self.api.mpv_render_context_free)(ctx);
            }
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            (self.api.mpv_terminate_destroy)(self.handle);
        }
        super::notice(&self.id, "destroy", false);
    }
}
struct Surface {
    area: gtk::GLArea,
    player: Rc<Player>,
    timer: Option<gtk::glib::SourceId>,
}
impl Drop for Surface {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            if let Some(source) = gtk::glib::MainContext::default().find_source_by_id(&timer) {
                source.destroy();
            }
        }
        self.player.free_render(&self.area);
        unsafe {
            self.area.destroy();
        }
    }
}
#[derive(Default)]
struct State {
    fixed: Option<gtk::Fixed>,
    players: HashMap<String, Surface>,
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
// An empty visible GTK overlay intercepts external drags before WebKit receives them.
fn sync_video_layer(fixed: &gtk::Fixed) {
    fixed.set_visible(fixed.children().iter().any(|child| child.get_visible()));
}
pub fn install(app: &tauri::AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("Main window missing")?;
    window
        .with_webview(|platform| {
            let web = platform.inner();
            let Some(parent) = web.parent().and_then(|p| p.downcast::<gtk::Box>().ok()) else {
                super::notice("shell", "install", true);
                return;
            };
            let overlay = gtk::Overlay::new();
            let fixed = gtk::Fixed::new();
            fixed.set_no_show_all(true);
            parent.remove(&web);
            overlay.add(&web);
            overlay.add_overlay(&fixed);
            overlay.set_overlay_pass_through(&fixed, true);
            // GTK pass-through forwards clicks, but this full-window layer still blocks drag targets.
            let restore = Rc::new(Cell::new(false));
            let layer = fixed.clone();
            let visible = restore.clone();
            web.connect_drag_begin(move |_, _| {
                visible.set(layer.get_visible());
                layer.hide();
            });
            let layer = fixed.clone();
            web.connect_drag_end(move |_, _| {
                if restore.replace(false) {
                    sync_video_layer(&layer);
                }
            });
            overlay.set_hexpand(true);
            overlay.set_vexpand(true);
            parent.pack_start(&overlay, true, true, 0);
            overlay.show_all();
            STATE.with(|s| s.borrow_mut().fixed = Some(fixed));
        })
        .map_err(|e| e.to_string())
}
pub fn open(
    id: String,
    path: PathBuf,
    temporary: Option<std::sync::Arc<tempfile::NamedTempFile>>,
    auto_play: bool,
    repeat: bool,
    muted: bool,
    pair: Option<Pair>,
) -> Result<(), String> {
    STATE.with(|s|{
 let mut state=s.borrow_mut();
 let fixed=state.fixed.as_ref().ok_or("Native video surface is unavailable")?;
 if state.players.len()>=8 || state.players.contains_key(&id){return Err("Too many video previews".into());}
 unsafe{libc::setlocale(libc::LC_NUMERIC,c"C".as_ptr());}
 let api=unsafe{Api::load()?};let handle=unsafe{(api.mpv_create)()};if handle.is_null(){return Err("Cannot create video player".into());}
 let p=Rc::new(Player{api,handle,context:Cell::new(std::ptr::null_mut()),dirty:AtomicBool::new(true),status:RefCell::new(json!({"position":0,"duration":0,"width":0,"height":0,"paused":!auto_play,"muted":muted,"volume":100,"ended":false,"fps":0,"frame":0})),id:id.clone(),_temporary:temporary,probe:std::env::var_os("DEAS_VIDEO_PROBE").is_some(),frames:Cell::new(0),crop:Cell::new(false),audio_only:Cell::new(false),repeat,path:path.clone(),loaded:Cell::new(false),comparison:pair.map(|pair|Comparison{pair,view:Cell::new(View::default()),fresh:Cell::new(true),gl:RefCell::new(None)})});
 // shortcut: software decode until hardware decode is verified on supported native displays.
 for (key,value) in [("config","no"),("load-scripts","no"),("ytdl","no"),("vo","libmpv"),("hwdec","no"),("video-timing-offset","0"),("idle","yes"),("keep-open","yes"),("input-terminal","no"),("osc","no"),("audio-display","no"),("demuxer-lavf-o","protocol_whitelist=file"),("mute",if muted{"yes"}else{"no"}),("pause",if auto_play{"no"}else{"yes"}),("loop-file",if repeat{"inf"}else{"no"})] {
 let key=CString::new(key).unwrap();let value=CString::new(value).unwrap();Player::check(unsafe{(p.api.mpv_set_option_string)(handle,key.as_ptr(),value.as_ptr())}).map_err(|e|format!("{e}: {}",key.to_string_lossy()))?;
 }
 if let Some(c)=&p.comparison {
 let sound=c.pair.audio[0].or(c.pair.audio[1]).map_or("no".to_string(),|t|t.to_string());
 for (key,value) in [("lavfi-complex",c.pair.graph.as_str()),("aid",sound.as_str())] {
 let key=CString::new(key).unwrap();let value=CString::new(value).map_err(|_|"Invalid video argument")?;Player::check(unsafe{(p.api.mpv_set_option_string)(handle,key.as_ptr(),value.as_ptr())})?;
 }
 }
 Player::check(unsafe{(p.api.mpv_initialize)(handle)})?;
 for (key,format) in [("time-pos",5),("duration",5),("width",4),("height",4),("pause",3),("mute",3),("volume",5),("eof-reached",3),("container-fps",5),("estimated-vf-fps",5),("estimated-frame-number",4)] {let key=CString::new(key).unwrap();Player::check(unsafe{(p.api.mpv_observe_property)(handle,0,key.as_ptr(),format)})?;}
 let area=gtk::GLArea::new();area.set_required_version(3,2);area.set_auto_render(false);area.set_size_request(1,1);area.set_no_show_all(true);
 // Native GL windows receive picture clicks before WebKit's DOM surface can.
 area.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK | gtk::gdk::EventMask::BUTTON_RELEASE_MASK);
 if p.comparison.is_some(){compare_input(&area,&p);}
 let player=p.clone();area.connect_button_release_event(move |_,event| {
 if event.button()!=1{return gtk::glib::Propagation::Proceed;}
 player.poll();
 let paused=player.status.borrow()["paused"]!=true;
 if let Err(error)=player.set_paused(paused){player.fail(&error);}
 gtk::glib::Propagation::Stop
 });
 let player=p.clone();area.connect_realize(move |area| {
 area.make_current();
 let result=(|| {
 if let Some(e)=area.error(){return Err(e.to_string());}
 if player.probe {unsafe{eprintln!("DEAS_VIDEO_GL {}",CStr::from_ptr(glGetString(0x1f01)).to_string_lossy());}}
 let mut init=Init{get:get_proc,ctx:std::ptr::null_mut()};
 let mut params=[Param{kind:1,data:c"opengl".as_ptr() as Ptr},Param{kind:2,data:&mut init as *mut _ as Ptr},Param{kind:0,data:std::ptr::null_mut()}];
 let mut ctx=std::ptr::null_mut();Player::check(unsafe{(player.api.mpv_render_context_create)(&mut ctx,player.handle,params.as_mut_ptr())})?;player.context.set(ctx);
 unsafe{(player.api.mpv_render_context_set_update_callback)(ctx,Some(redraw),&player.dirty as *const _ as Ptr);}
 if let Some(c)=&player.comparison{c.gl.replace(Some(unsafe{Compositor::new(gl_symbol,&c.pair)}?));c.fresh.set(true);}
 player.load()?;Ok::<(),String>(())
 })();if let Err(error)=result{player.fail(&error);}
 });
 let player=p.clone();area.connect_render(move |area,_|{
 let ctx=player.context.get();if ctx.is_null(){return gtk::glib::Propagation::Stop;}
 let mut id=0;unsafe{glGetIntegerv(0x8ca6,&mut id);}
 let mut fbo=Fbo{id,width:area.allocated_width()*area.scale_factor(),height:area.allocated_height()*area.scale_factor(),format:0};let mut flip=1;
 let output=Fbo{..fbo};
 let compositor=player.comparison.as_ref().map(|c|(c,c.gl.borrow()));
 let mut render=true;
 if let Some((c,gl))=&compositor{let Some(gl)=gl.as_ref() else{return gtk::glib::Propagation::Stop;};
 fbo=Fbo{id:gl.target() as c_int,width:gl.size.0,height:gl.size.1,format:0};flip=0;render=c.fresh.replace(false);}
 if render {
 let mut params=[Param{kind:3,data:&mut fbo as *mut _ as Ptr},Param{kind:4,data:&mut flip as *mut _ as Ptr},Param{kind:0,data:std::ptr::null_mut()}];
 if Player::check(unsafe{(player.api.mpv_render_context_render)(ctx,params.as_mut_ptr())}).is_err(){player.fail("Video rendering failed");}
 }
 if let Some((c,Some(gl)))=compositor.as_ref().map(|(c,gl)|(*c,gl.as_ref())){unsafe{if render{gl.updated();}gl.draw(output.id as u32,output.width,output.height,&c.pair,&c.view.get());}}
 fbo=output;
 if player.probe {
 player.frames.set(player.frames.get()+1);
 if player.frames.get().is_multiple_of(30) && fbo.width>=32 && fbo.height>=24 {
 let mut pixels=[0u8;32*24*4];unsafe{glBindFramebuffer(0x8ca8,id as u32);glReadPixels(fbo.width/2-16,fbo.height/2-12,32,24,0x1908,0x1401,pixels.as_mut_ptr().cast());}
 let hash=pixels.iter().fold(2166136261u32,|h,b|(h^*b as u32).wrapping_mul(16777619));
 let range=pixels.iter().max().unwrap()-pixels.iter().min().unwrap();
 eprintln!("DEAS_VIDEO_FRAME id={} hash={hash} range={range} gl_error={} position={}",player.id,unsafe{glGetError()},player.status.borrow()["position"]);
 }
 }
 gtk::glib::Propagation::Stop
 });
 let player=p.clone();area.connect_unrealize(move |a|player.free_render(a));
 // Register handlers before insertion: a realized parent may realize children immediately.
 fixed.put(&area,0,0);
 let weak=area.downgrade();let player=p.clone();let timer=gtk::glib::timeout_add_local(std::time::Duration::from_millis(16),move ||{
 let Some(area)=weak.upgrade() else{return gtk::glib::ControlFlow::Break;};player.poll();if player.dirty.swap(false,Ordering::AcqRel){if let Some(c)=&player.comparison{c.fresh.set(true);}area.queue_render();}gtk::glib::ControlFlow::Continue
 });
 state.players.insert(id,Surface{area,player:p,timer:Some(timer)});Ok(())
 })
}
/// Mouse on a comparison: the wheel zooms at the pointer, the middle button moves the zoomed picture, and in the wipe view the
/// left button drags the divider. A plain left click still plays or pauses (the release handler every player has).
fn compare_input(area: &gtk::GLArea, player: &Rc<Player>) {
    use gtk::gdk::{EventMask, ScrollDirection};
    use gtk::glib::Propagation::{Proceed, Stop};
    area.add_events(
        EventMask::SCROLL_MASK | EventMask::SMOOTH_SCROLL_MASK | EventMask::BUTTON_MOTION_MASK,
    );
    // The pressed button, where it started and where it was last seen; `moved` turns a click into a drag.
    #[derive(Clone, Copy)]
    struct Drag {
        button: u32,
        start: (f64, f64),
        last: (f64, f64),
        moved: bool,
    }
    let drag = Rc::new(Cell::new(None::<Drag>));
    let pressed = drag.clone();
    area.connect_button_press_event(move |_, event| {
        if !matches!(event.button(), 1 | 2) {
            return Proceed;
        }
        pressed.set(Some(Drag {
            button: event.button(),
            start: event.position(),
            last: event.position(),
            moved: false,
        }));
        Stop
    });
    let (moving, p) = (drag.clone(), player.clone());
    area.connect_motion_notify_event(move |area, event| {
        let (Some(mut d), Some(c)) = (moving.get(), p.comparison.as_ref()) else {
            return Proceed;
        };
        let at = event.position();
        d.moved |= (at.0 - d.start.0).abs() + (at.1 - d.start.1).abs() > 3.0;
        if d.moved {
            let place = c.place(area);
            c.change(area, |view| {
                if d.button == 1 && view.mode == Mode::Wipe {
                    view.divide(place, at.0);
                } else if d.button == 2 {
                    view.pan(place, at.0 - d.last.0, at.1 - d.last.1);
                }
            });
        }
        d.last = at;
        moving.set(Some(d));
        Stop
    });
    let released = drag;
    area.connect_button_release_event(move |_, _| {
        // Connected before the play/pause handler: a drag must not also toggle playback.
        match released.take() {
            Some(d) if d.moved || d.button == 2 => Stop,
            _ => Proceed,
        }
    });
    let p = player.clone();
    area.connect_scroll_event(move |area, event| {
        let Some(c) = &p.comparison else {
            return Proceed;
        };
        let steps = match event.direction() {
            ScrollDirection::Up => -1.0,
            ScrollDirection::Down => 1.0,
            ScrollDirection::Smooth => event.delta().1,
            _ => return Proceed,
        };
        let (place, at) = (c.place(area), event.position());
        c.change(area, |view| {
            view.zoom_at(place, at.0, at.1, (-steps * 0.15).exp())
        });
        Stop
    });
}
pub fn update(id: &str, action: Action) -> Result<Value, String> {
    STATE.with(|s| {
        let mut state = s.borrow_mut();
        if matches!(action, Action::Close) {
            state.players.remove(id);
            if let Some(fixed) = &state.fixed {
                sync_video_layer(fixed);
            }
            return Ok(Value::Null);
        }
        let surface = state.players.get(id).ok_or("Video preview closed")?;
        let p = &surface.player;
        match action {
            Action::Bounds {
                x,
                y,
                width,
                height,
                visible,
                audio_only,
            } => {
                if p.audio_only.replace(audio_only) != audio_only {
                    // Hidden GLAreas cannot render; disable video so its output never stalls audio.
                    p.command(&["set", "vid", if audio_only { "no" } else { "auto" }])?;
                }
                if audio_only {
                    p.load()?;
                }
                if visible && !audio_only && width > 0 && height > 0 {
                    state
                        .fixed
                        .as_ref()
                        .ok_or("Native video surface is unavailable")?
                        .move_(&surface.area, x, y);
                    surface.area.set_size_request(width, height);
                    surface.area.show();
                } else {
                    surface.area.hide();
                    if !visible || width <= 0 || height <= 0 {
                        p.command(&["set", "pause", "yes"])?;
                    }
                }
            }
            Action::Pause { paused } => p.set_paused(paused)?,
            Action::Seek { seconds } => {
                p.clear_crop()?;
                p.command(&["seek", &seconds.to_string(), "absolute+exact"])?
            }
            Action::Rate { rate } => p.command(&["set", "speed", &rate.to_string()])?,
            Action::Step { frames } => {
                p.clear_crop()?;
                match frames {
                    // mpv's own single-frame steps pause and land on the exact decoded frame.
                    1 => p.command(&["frame-step"])?,
                    -1 => p.command(&["frame-back-step"])?,
                    _ => {
                        let fps = p.status.borrow()["fps"].as_f64().unwrap_or(0.0);
                        if !(fps.is_finite() && fps > 0.0) {
                            return Err("Frame rate unknown".into());
                        }
                        p.command(&["set", "pause", "yes"])?;
                        p.command(&[
                            "seek",
                            &(f64::from(frames) / fps).to_string(),
                            "relative+exact",
                        ])?
                    }
                }
            }
            Action::Crop { start, end } => {
                p.crop.set(true);
                p.command(&["set", "pause", "yes"])?;
                // mpv clips video frames and audio samples at this file-local end, not a UI timer.
                p.command(&["set", "file-local-options/end", &end.to_string()])?;
                p.command(&["set", "file-local-options/loop-file", "no"])?;
                p.command(&["seek", &start.to_string(), "absolute+exact"])?;
                p.command(&["set", "pause", "no"])?;
            }
            Action::Compare { mode, amount, fit } => {
                let c = p.comparison.as_ref().ok_or("Not a comparison")?;
                c.change(&surface.area, |view| {
                    view.mode = mode;
                    view.amount = amount;
                    if fit {
                        view.fit();
                    }
                });
            }
            Action::Sound { from } => {
                let c = p.comparison.as_ref().ok_or("Not a comparison")?;
                let track = match from {
                    Sound::A => c.pair.audio[0],
                    Sound::B => c.pair.audio[1],
                    Sound::Off => None,
                };
                p.command(&[
                    "set",
                    "aid",
                    &track.map_or("no".to_string(), |t| t.to_string()),
                ])?
            }
            Action::Mute { muted } => {
                p.command(&["set", "mute", if muted { "yes" } else { "no" }])?
            }
            Action::Volume { volume } => p.command(&["set", "volume", &volume.to_string()])?,
            Action::Status => {
                p.poll();
                // mpv's estimated-frame-number does not update through the GL render
                // context, so the counter froze on frame 1 while position advanced.
                // Derive it from position x fps exactly like the web player does.
                let mut status = p.status.borrow().clone();
                if let Some(c) = &p.comparison {
                    let view = c.view.get();
                    let (width, height) = view.size(&c.pair);
                    // mpv reports the packed picture; the page needs the shown one.
                    if status["width"].as_i64().unwrap_or(0) > 0 {
                        status["width"] = json!(width);
                        status["height"] = json!(height);
                    }
                    status["fps"] = json!(c.pair.fps);
                    status["compare"] = json!({"amount": view.amount, "zoom": view.zoom});
                }
                let fps = status["fps"].as_f64().unwrap_or(0.0);
                let position = status["position"].as_f64().unwrap_or(0.0);
                if fps.is_finite() && fps > 0.0 && position.is_finite() && position >= 0.0 {
                    status["frame"] = json!((position * fps + 1e-6).floor() as i64);
                }
                return Ok(status);
            }
            Action::Close | Action::PreviewError => unreachable!(),
        };
        if let Some(fixed) = &state.fixed {
            sync_video_layer(fixed);
        }
        Ok(Value::Null)
    })
}
pub fn shutdown() {
    STATE.with(|s| {
        let mut state = s.borrow_mut();
        state.players.clear();
        if let Some(fixed) = &state.fixed {
            sync_video_layer(fixed);
        }
    });
}

#[cfg(test)]
mod overlay_tests {
    use super::*;
    #[test]
    #[ignore = "requires a dedicated GTK display"]
    fn native_video_layer_tracks_visible_surfaces() {
        gtk::init().unwrap();
        let overlay = gtk::Overlay::new();
        let fixed = gtk::Fixed::new();
        fixed.set_no_show_all(true);
        overlay.add_overlay(&fixed);
        overlay.show_all();
        assert!(!fixed.get_visible());
        let area = gtk::DrawingArea::new();
        area.set_no_show_all(true);
        fixed.put(&area, 0, 0);
        sync_video_layer(&fixed);
        assert!(!fixed.get_visible());
        area.show();
        sync_video_layer(&fixed);
        assert!(fixed.get_visible());
        area.hide();
        sync_video_layer(&fixed);
        assert!(!fixed.get_visible());
        area.show();
        sync_video_layer(&fixed);
        assert!(fixed.get_visible());
        unsafe {
            area.destroy();
        }
        sync_video_layer(&fixed);
        assert!(!fixed.get_visible());
    }

    /// PLAN R-01 on the real player and shader. Needs a display and FFmpeg; a headless software one is enough:
    /// `tools/headless_gtk.sh cargo test --lib comparison_draws -- --ignored --nocapture`.
    #[test]
    #[ignore = "requires a GTK display, libmpv and FFmpeg"]
    fn a_comparison_draws_every_view_and_holds_the_short_clip() {
        use super::super::pair::pair;
        gtk::init().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let clip = |name: &str, source: &str| {
            let path = dir.path().join(name);
            let made = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", source])
                .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success());
            crate::tve_finish::inspect(&path).unwrap()
        };
        let a = clip("röt, a.mp4", "color=red:s=640x360:r=24:d=4");
        let b = clip("b.mkv", "color=blue:s=240x240:r=30:d=2");
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(800, 400);
        let fixed = gtk::Fixed::new();
        window.add(&fixed);
        window.show_all();
        STATE.with(|s| s.borrow_mut().fixed = Some(fixed));
        let id = uuid::Uuid::new_v4().to_string();
        let pair = pair(&a, &b, [0, 0]);
        open(
            id.clone(),
            pair.main.clone(),
            None,
            false,
            false,
            true,
            Some(pair),
        )
        .unwrap();
        let spin = |ms: u64| {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                gtk::main_iteration_do(false);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let act = |v: Value| update(&id, serde_json::from_value(v).unwrap()).unwrap();
        let status = || act(json!({"kind":"status"}));
        // Colour at a point of the 640×360 area, from the top left.
        let colour = |x: c_int, y: c_int| {
            STATE.with(|s| {
                let state = s.borrow();
                let area = &state.players[&id].area;
                area.make_current();
                area.attach_buffers();
                let k = area.scale_factor();
                let mut c = [0u8; 4];
                unsafe {
                    glReadPixels(
                        x * k,
                        (359 - y) * k,
                        1,
                        1,
                        0x1908,
                        0x1401,
                        c.as_mut_ptr().cast(),
                    )
                };
                [c[0], c[1], c[2]]
            })
        };
        let near = |got: [u8; 3], want: [u8; 3], what: &str| {
            println!("{what}: {got:?}");
            let close = got.iter().zip(want).all(|(g, w)| g.abs_diff(w) < 12);
            assert!(close, "{what}: {got:?} instead of {want:?}");
        };
        act(json!({"kind":"bounds","x":0,"y":0,"width":640,"height":360,"visible":true}));
        for _ in 0..50 {
            spin(100);
            if status()["width"].as_i64().unwrap_or(0) > 0 {
                break;
            }
        }
        spin(500);
        let s = status();
        assert_eq!(s["error"], Value::Null, "{s}");
        assert_eq!((&s["width"], &s["height"]), (&json!(1280), &json!(360)));
        assert_eq!(s["fps"], json!(30.0));
        assert!((s["duration"].as_f64().unwrap() - 4.0).abs() < 0.1);
        let (red, blue, black) = ([255, 0, 0], [0, 0, 255], [0, 0, 0]);
        // Side by side: 640×180 in the middle; B is square, so its pane has bars.
        near(colour(160, 180), red, "side: A");
        near(colour(480, 180), blue, "side: B");
        near(colour(330, 180), black, "side: bar beside B");
        near(colour(160, 20), black, "side: above the picture");
        act(json!({"kind":"compare","mode":"wipe","amount":0.4}));
        spin(300);
        near(colour(200, 180), red, "wipe: left of the divider");
        near(colour(320, 180), blue, "wipe: right of the divider");
        act(json!({"kind":"compare","mode":"wipe","amount":0.8}));
        spin(300);
        near(colour(320, 180), red, "wipe: divider moved while paused");
        act(json!({"kind":"compare","mode":"blend","amount":0.5}));
        spin(300);
        near(colour(320, 180), [128, 0, 128], "blend");
        act(json!({"kind":"compare","mode":"difference","amount":0.0}));
        spin(300);
        near(colour(320, 180), [255, 0, 255], "difference");
        near(colour(50, 180), red, "difference: A over B's bar");
        // B ended after two seconds and is held.
        act(json!({"kind":"seek","seconds":3.5}));
        act(json!({"kind":"compare","mode":"side","amount":0.5}));
        spin(1200);
        assert!((status()["position"].as_f64().unwrap() - 3.5).abs() < 0.05);
        near(colour(480, 180), blue, "held B");
        act(json!({"kind":"step","frames":1}));
        spin(500);
        let stepped = status()["position"].as_f64().unwrap();
        assert!((stepped - 3.5333).abs() < 0.01, "{stepped}");
        // Zoomed in, B's bars leave its pane.
        STATE.with(|s| {
            let state = s.borrow();
            let surface = &state.players[&id];
            let c = surface.player.comparison.as_ref().unwrap();
            let place = c.place(&surface.area);
            c.change(&surface.area, |v| v.zoom_at(place, 480.0, 180.0, 4.0));
        });
        spin(300);
        near(colour(330, 180), blue, "zoomed B");
        assert_eq!(status()["compare"]["zoom"], json!(4.0));
        act(json!({"kind":"compare","mode":"side","amount":0.5,"fit":true}));
        spin(300);
        near(colour(330, 180), black, "fitted again");
        assert_eq!(unsafe { glGetError() }, 0);
        assert_eq!(status()["error"], Value::Null);
        shutdown();
    }
}
