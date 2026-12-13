//! WebGL2: one fullscreen triangle and one fragment shader that does the rest.

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlProgram, WebGlShader,
    WebGlUniformLocation, WebGlVertexArrayObject,
};

const VERT: &str = include_str!("shaders/fullscreen.vert");
const FRAG: &str = include_str!("shaders/eye.frag");

pub struct Uniforms {
    pub width: u32,
    pub height: u32,
    pub time: f32,
    /// Slit centre (eye units) and width multiplier.
    pub pupil: [f32; 3],
    pub flare: f32,
    pub scale: f32,
}

pub struct Renderer {
    gl: Gl,
    program: WebGlProgram,
    vao: WebGlVertexArrayObject,
    u_res: Option<WebGlUniformLocation>,
    u_time: Option<WebGlUniformLocation>,
    u_pupil: Option<WebGlUniformLocation>,
    u_flare: Option<WebGlUniformLocation>,
    u_scale: Option<WebGlUniformLocation>,
}

impl Renderer {
    pub fn new(canvas: &HtmlCanvasElement) -> Result<Self, String> {
        let opts = js_sys::Object::new();
        for (key, value) in [
            ("alpha", false),
            ("antialias", false),
            ("depth", false),
            ("stencil", false),
            ("premultipliedAlpha", false),
            ("preserveDrawingBuffer", false),
        ] {
            js_sys::Reflect::set(&opts, &key.into(), &value.into()).map_err(describe)?;
        }
        let gl: Gl = canvas
            .get_context_with_context_options("webgl2", &opts)
            .map_err(describe)?
            .ok_or("this browser has no WebGL2")?
            .dyn_into()
            .map_err(|_| "the canvas returned something other than WebGL2")?;

        let vs = compile(&gl, Gl::VERTEX_SHADER, VERT)?;
        let fs = compile(&gl, Gl::FRAGMENT_SHADER, FRAG)?;
        let program = gl.create_program().ok_or("could not create a shader program")?;
        gl.attach_shader(&program, &vs);
        gl.attach_shader(&program, &fs);
        gl.link_program(&program);
        if !gl.get_program_parameter(&program, Gl::LINK_STATUS).as_bool().unwrap_or(false) {
            return Err(gl.get_program_info_log(&program).unwrap_or_default());
        }
        gl.delete_shader(Some(&vs));
        gl.delete_shader(Some(&fs));

        let vao = gl.create_vertex_array().ok_or("could not create a vertex array")?;
        let uniform = |name: &str| gl.get_uniform_location(&program, name);
        Ok(Renderer {
            u_res: uniform("uRes"),
            u_time: uniform("uTime"),
            u_pupil: uniform("uPupil"),
            u_flare: uniform("uFlare"),
            u_scale: uniform("uScale"),
            gl,
            program,
            vao,
        })
    }

    pub fn draw(&self, u: &Uniforms) {
        let gl = &self.gl;
        if gl.is_context_lost() {
            return;
        }
        gl.viewport(0, 0, u.width as i32, u.height as i32);
        gl.use_program(Some(&self.program));
        gl.bind_vertex_array(Some(&self.vao));
        gl.uniform2f(self.u_res.as_ref(), u.width as f32, u.height as f32);
        gl.uniform1f(self.u_time.as_ref(), u.time);
        gl.uniform3f(self.u_pupil.as_ref(), u.pupil[0], u.pupil[1], u.pupil[2]);
        gl.uniform1f(self.u_flare.as_ref(), u.flare);
        gl.uniform1f(self.u_scale.as_ref(), u.scale);
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);
    }
}

fn compile(gl: &Gl, kind: u32, source: &str) -> Result<WebGlShader, String> {
    let shader = gl.create_shader(kind).ok_or("could not create a shader")?;
    gl.shader_source(&shader, source);
    gl.compile_shader(&shader);
    if gl.get_shader_parameter(&shader, Gl::COMPILE_STATUS).as_bool().unwrap_or(false) {
        Ok(shader)
    } else {
        Err(gl.get_shader_info_log(&shader).unwrap_or_else(|| "shader failed to compile".into()))
    }
}

fn describe(v: JsValue) -> String {
    v.as_string().unwrap_or_else(|| format!("{v:?}"))
}
