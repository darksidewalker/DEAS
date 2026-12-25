//! Draws the comparison view of a packed A|B picture (`video_pair.rs`) with one small shader. The packed picture stays in a
//! texture, so a new divider position, view or zoom is one draw. Owned by the player's GL context.
use super::super::pair::{Mode, Pair, View};
use std::ffi::{c_char, c_int, c_void, CString};

type Name = unsafe extern "C" fn(c_int, *const u32);
macro_rules! gl {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?),* $(,)?) => {
        #[allow(non_snake_case)]
        struct Gl { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?),* }
        impl Gl {
            /// `get` = the context's symbol lookup.
            unsafe fn load(get: unsafe fn(*const c_char) -> *mut c_void) -> Result<Self, String> {
                $(let symbol = get(concat!(stringify!($name), "\0").as_ptr().cast());
                if symbol.is_null() { return Err(concat!("OpenGL is missing ", stringify!($name)).into()); }
                #[allow(non_snake_case)]
                let $name = std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(symbol);)*
                Ok(Self { $($name),* })
            }
        }
    };
}
gl! {
    glGenTextures: fn(c_int, *mut u32),
    glDeleteTextures: fn(c_int, *const u32),
    glBindTexture: fn(u32, u32),
    glActiveTexture: fn(u32),
    glTexImage2D: fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void),
    glTexParameteri: fn(u32, u32, c_int),
    glGenerateMipmap: fn(u32),
    glGenFramebuffers: fn(c_int, *mut u32),
    glDeleteFramebuffers: fn(c_int, *const u32),
    glBindFramebuffer: fn(u32, u32),
    glFramebufferTexture2D: fn(u32, u32, u32, u32, c_int),
    glCheckFramebufferStatus: fn(u32) -> u32,
    glGenVertexArrays: fn(c_int, *mut u32),
    glDeleteVertexArrays: fn(c_int, *const u32),
    glBindVertexArray: fn(u32),
    glCreateShader: fn(u32) -> u32,
    glShaderSource: fn(u32, c_int, *const *const c_char, *const c_int),
    glCompileShader: fn(u32),
    glDeleteShader: fn(u32),
    glCreateProgram: fn() -> u32,
    glAttachShader: fn(u32, u32),
    glLinkProgram: fn(u32),
    glGetProgramiv: fn(u32, u32, *mut c_int),
    glDeleteProgram: fn(u32),
    glUseProgram: fn(u32),
    glGetUniformLocation: fn(u32, *const c_char) -> c_int,
    glUniform1i: fn(c_int, c_int),
    glUniform1f: fn(c_int, f32),
    glUniform2f: fn(c_int, f32, f32),
    glUniform4f: fn(c_int, f32, f32, f32, f32),
    glViewport: fn(c_int, c_int, c_int, c_int),
    glDisable: fn(u32),
    glDrawArrays: fn(u32, c_int, c_int),
}
const TEXTURE_2D: u32 = 0x0de1;
const FRAMEBUFFER: u32 = 0x8d40;

const VERTEX: &str = "#version 150
void main(){vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);gl_Position=vec4(p*2.0-1.0,0.0,1.0);}";
/// `place` = the picture's rectangle in the area, from the top left. Texture row 0 is the picture's top.
const FRAGMENT: &str = "#version 150
uniform sampler2D pair;uniform vec2 area;uniform vec4 place;uniform vec2 centre;
uniform float zoom;uniform float amount;uniform int mode;out vec4 colour;
vec3 clip(vec2 p,float side){
 vec2 q=centre+(p-0.5)/zoom;
 vec2 size=vec2(textureSize(pair,0));
 // Stay inside this clip's half, also where the picture is shrunk and one sample covers several pixels.
 float shrink=max(1.0,size.y/(place.w*zoom));
 float edge=0.5*shrink/size.x;
 return texture(pair,vec2(clamp(q.x*0.5,edge,0.5-edge)+side*0.5,q.y)).rgb;
}
void main(){
 vec2 at=vec2(gl_FragCoord.x,area.y-gl_FragCoord.y)-place.xy;
 vec2 p=at/place.zw;
 colour=vec4(0.0,0.0,0.0,1.0);
 if(p.x<0.0||p.y<0.0||p.x>=1.0||p.y>=1.0)return;
 if(mode==0){float side=step(0.5,p.x);colour.rgb=clip(vec2(p.x*2.0-side,p.y),side);}
 else if(mode==1){
  colour.rgb=clip(p,step(amount,p.x));
  if(abs(at.x-amount*place.z)<1.0)colour.rgb=vec3(0.784,0.463,0.173);
 }
 else{
  vec3 a=clip(p,0.0),b=clip(p,1.0);
  colour.rgb=mode==2?mix(a,b,amount):min(abs(a-b)*(1.0+15.0*amount),1.0);
 }
}";

pub struct Compositor {
    gl: Gl,
    program: u32,
    vertices: u32,
    texture: u32,
    framebuffer: u32,
    /// The packed picture's size: two clips wide.
    pub size: (c_int, c_int),
}
impl Compositor {
    /// Needs the player's GL context to be current, here, in `draw` and on drop.
    pub unsafe fn new(
        get: unsafe fn(*const c_char) -> *mut c_void,
        pair: &Pair,
    ) -> Result<Self, String> {
        let gl = Gl::load(get)?;
        let mut c = Self {
            gl,
            program: 0,
            vertices: 0,
            texture: 0,
            framebuffer: 0,
            size: (pair.width as c_int * 2, pair.height as c_int),
        };
        let gl = &c.gl;
        c.program = (gl.glCreateProgram)();
        for (kind, source) in [(0x8b31, VERTEX), (0x8b30, FRAGMENT)] {
            let shader = (gl.glCreateShader)(kind);
            let text = CString::new(source).map_err(|_| "Invalid shader")?;
            (gl.glShaderSource)(shader, 1, &text.as_ptr(), std::ptr::null());
            (gl.glCompileShader)(shader);
            (gl.glAttachShader)(c.program, shader);
            // The program keeps it until it is deleted itself.
            (gl.glDeleteShader)(shader);
        }
        (gl.glLinkProgram)(c.program);
        let mut linked = 0;
        (gl.glGetProgramiv)(c.program, 0x8b82, &mut linked);
        if linked == 0 {
            return Err("The comparison shader does not work on this graphics driver".into());
        }
        (gl.glGenVertexArrays)(1, &mut c.vertices);
        (gl.glGenTextures)(1, &mut c.texture);
        (gl.glBindTexture)(TEXTURE_2D, c.texture);
        (gl.glTexImage2D)(
            TEXTURE_2D,
            0,
            0x8058, // RGBA8
            c.size.0,
            c.size.1,
            0,
            0x1908,
            0x1401,
            std::ptr::null(),
        );
        // Mipmaps for a shrunk picture, whole pixels when zoomed in, no wrap-around.
        for (name, value) in [
            (0x2801, 0x2703),
            (0x2800, 0x2601),
            (0x2802, 0x812f),
            (0x2803, 0x812f),
        ] {
            (gl.glTexParameteri)(TEXTURE_2D, name, value);
        }
        (gl.glGenerateMipmap)(TEXTURE_2D);
        (gl.glGenFramebuffers)(1, &mut c.framebuffer);
        (gl.glBindFramebuffer)(FRAMEBUFFER, c.framebuffer);
        (gl.glFramebufferTexture2D)(FRAMEBUFFER, 0x8ce0, TEXTURE_2D, c.texture, 0);
        let complete = (gl.glCheckFramebufferStatus)(FRAMEBUFFER) == 0x8cd5;
        (gl.glBindTexture)(TEXTURE_2D, 0);
        if !complete {
            return Err("The graphics driver cannot hold both pictures".into());
        }
        Ok(c)
    }
    /// The framebuffer the player renders the packed picture into (unflipped: row 0 = top).
    pub fn target(&self) -> u32 {
        self.framebuffer
    }
    /// After the player rendered a new pair of frames.
    pub unsafe fn updated(&self) {
        (self.gl.glBindTexture)(TEXTURE_2D, self.texture);
        (self.gl.glGenerateMipmap)(TEXTURE_2D);
        (self.gl.glBindTexture)(TEXTURE_2D, 0);
    }
    pub unsafe fn draw(&self, output: u32, width: c_int, height: c_int, pair: &Pair, view: &View) {
        let gl = &self.gl;
        let place = view.place(pair, width as f64, height as f64);
        (gl.glBindFramebuffer)(FRAMEBUFFER, output);
        for state in [0x0c11, 0x0be2, 0x0b71, 0x0b44] {
            (gl.glDisable)(state); // scissor, blend, depth, cull
        }
        (gl.glViewport)(0, 0, width, height);
        (gl.glUseProgram)(self.program);
        (gl.glActiveTexture)(0x84c0);
        (gl.glBindTexture)(TEXTURE_2D, self.texture);
        let at = |name: &std::ffi::CStr| (gl.glGetUniformLocation)(self.program, name.as_ptr());
        (gl.glUniform1i)(at(c"pair"), 0);
        (gl.glUniform2f)(at(c"area"), width as f32, height as f32);
        (gl.glUniform4f)(
            at(c"place"),
            place.x as f32,
            place.y as f32,
            place.width as f32,
            place.height as f32,
        );
        (gl.glUniform2f)(at(c"centre"), view.centre.0 as f32, view.centre.1 as f32);
        (gl.glUniform1f)(at(c"zoom"), view.zoom as f32);
        (gl.glUniform1f)(at(c"amount"), view.amount as f32);
        let mode = match view.mode {
            Mode::Side => 0,
            Mode::Wipe => 1,
            Mode::Blend => 2,
            Mode::Difference => 3,
        };
        (gl.glUniform1i)(at(c"mode"), mode);
        (gl.glBindVertexArray)(self.vertices);
        (gl.glDrawArrays)(0x0004, 0, 3);
        // libmpv expects default state at its next render.
        (gl.glBindVertexArray)(0);
        (gl.glBindTexture)(TEXTURE_2D, 0);
        (gl.glUseProgram)(0);
    }
}
impl Drop for Compositor {
    fn drop(&mut self) {
        let delete: [(Name, u32); 3] = [
            (self.gl.glDeleteFramebuffers, self.framebuffer),
            (self.gl.glDeleteTextures, self.texture),
            (self.gl.glDeleteVertexArrays, self.vertices),
        ];
        unsafe {
            for (name, id) in delete {
                name(1, &id);
            }
            (self.gl.glDeleteProgram)(self.program);
        }
    }
}
