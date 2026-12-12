//! OpenGL drawing of the voxel scene inside an egui paint callback.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::PaintCallbackInfo;
use egui_glow::glow::{self, HasContext};
use glam::{IVec3, Mat3, Mat4};
use vbuild::mesh::{self, Vertex};
use vbuild::model::Grid;

pub struct DrawObject {
    pub id: u64,
    pub grid: Arc<Grid>,
    pub model: Mat4,
    pub rotation: Mat3,
    pub brightness: f32,
}

pub struct Lines {
    pub points: Vec<[f32; 3]>,
    pub color: [f32; 4],
    /// Draw even where voxels are in front.
    pub on_top: bool,
}

/// Voxels drawn see-through, to preview a change before it is made.
pub struct Ghost {
    /// Keys the mesh cache, so it must differ from every object id.
    pub id: u64,
    pub grid: Arc<Grid>,
    pub model: Mat4,
    pub rotation: Mat3,
    /// Colour to blend in, with the strength of the blend as its alpha.
    pub tint: [f32; 4],
}

pub struct Scene {
    pub objects: Vec<DrawObject>,
    pub ghosts: Vec<Ghost>,
    /// Flat see-through shapes; their points are the corners of triangles.
    pub sheets: Vec<Lines>,
    /// RGB colours; alpha below 192 marks an emissive entry.
    pub palette: Box<[[u8; 4]; 256]>,
    pub glass: [bool; 256],
    pub view_projection: Mat4,
    pub lines: Vec<Lines>,
    /// Strength of the shading in corners; 1 is normal.
    pub occlusion: f32,
}

struct ChunkBuffer {
    stamp: u64,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    opaque: i32,
    glass: i32,
}

struct ObjectMesh {
    size: IVec3,
    chunks: Vec<Option<ChunkBuffer>>,
}

pub struct Renderer {
    voxel_program: glow::Program,
    line_program: glow::Program,
    palette_texture: glow::Texture,
    palette: Option<Box<[[u8; 4]; 256]>>,
    glass: [bool; 256],
    meshes: HashMap<u64, ObjectMesh>,
    line_vao: glow::VertexArray,
    line_vbo: glow::Buffer,
}

const VOXEL_VERTEX: &str = r#"
in vec3 a_pos;
in vec2 a_info;
uniform mat4 u_mvp;
uniform mat3 u_rotation;
uniform sampler2D u_palette;
uniform float u_brightness;
uniform float u_occlusion;
uniform vec4 u_tint;
out vec3 v_color;
void main() {
    gl_Position = u_mvp * vec4(a_pos, 1.0);
    int index = int(a_info.x + 0.5);
    int packed_shade = int(a_info.y + 0.5);
    int face = packed_shade / 4;
    vec3 normals[6] = vec3[6](
        vec3(1, 0, 0), vec3(-1, 0, 0), vec3(0, 1, 0),
        vec3(0, -1, 0), vec3(0, 0, 1), vec3(0, 0, -1));
    vec3 n = normalize(u_rotation * normals[face]);
    vec4 base = texelFetch(u_palette, ivec2(index, 0), 0);
    float sun = max(dot(n, normalize(vec3(0.38, -0.62, 0.70))), 0.0);
    float light = 0.55 + 0.40 * sun + 0.08 * max(n.z, 0.0);
    float occlusion = 1.0 - u_occlusion * (0.42 - 0.14 * float(packed_shade - face * 4));
    float shade = base.a < 0.75 ? 1.15 : light * occlusion * u_brightness;
    v_color = mix(base.rgb * shade, u_tint.rgb, u_tint.a);
}
"#;

const VOXEL_FRAGMENT: &str = r#"
in vec3 v_color;
uniform float u_alpha;
out vec4 out_color;
void main() {
    out_color = vec4(v_color, u_alpha);
}
"#;

const LINE_VERTEX: &str = r#"
in vec3 a_pos;
uniform mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(a_pos, 1.0);
}
"#;

const LINE_FRAGMENT: &str = r#"
uniform vec4 u_color;
out vec4 out_color;
void main() {
    out_color = u_color;
}
"#;

unsafe fn compile(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
    attributes: &[&str],
) -> Result<glow::Program, String> {
    unsafe {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return Err("VBuild needs OpenGL 3.1 or newer.".into());
        }
        let header = version.version_declaration();
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, source) in [(glow::VERTEX_SHADER, vertex), (glow::FRAGMENT_SHADER, fragment)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}precision highp float;\n{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        for (i, name) in attributes.iter().enumerate() {
            gl.bind_attrib_location(program, i as u32, name);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        Ok(program)
    }
}

impl Renderer {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let voxel_program = compile(gl, VOXEL_VERTEX, VOXEL_FRAGMENT, &["a_pos", "a_info"])?;
            let line_program = compile(gl, LINE_VERTEX, LINE_FRAGMENT, &["a_pos"])?;

            let palette_texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(palette_texture));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }

            let line_vao = gl.create_vertex_array()?;
            let line_vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(line_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(line_vbo));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
            gl.bind_vertex_array(None);

            Ok(Self {
                voxel_program,
                line_program,
                palette_texture,
                palette: None,
                glass: [false; 256],
                meshes: HashMap::new(),
                line_vao,
                line_vbo,
            })
        }
    }

    /// Brings GPU buffers up to date with the scene, rebuilding only changed chunks.
    unsafe fn sync(&mut self, gl: &glow::Context, scene: &Scene) {
        unsafe {
            // Which indices are see-through changes which faces exist.
            if self.glass != scene.glass {
                self.glass = scene.glass;
                for (_, mesh) in self.meshes.drain() {
                    delete_mesh(gl, mesh);
                }
            }

            let meshed = || {
                let objects = scene.objects.iter().map(|o| (o.id, &o.grid));
                objects.chain(scene.ghosts.iter().map(|g| (g.id, &g.grid)))
            };
            let live: HashSet<u64> = meshed().map(|(id, _)| id).collect();
            let dead: Vec<u64> = self.meshes.keys().filter(|k| !live.contains(k)).copied().collect();
            for id in dead {
                if let Some(mesh) = self.meshes.remove(&id) {
                    delete_mesh(gl, mesh);
                }
            }

            for (id, grid) in meshed() {
                self.sync_mesh(gl, id, grid);
            }

            if self.palette.as_ref() != Some(&scene.palette) {
                gl.bind_texture(glow::TEXTURE_2D, Some(self.palette_texture));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    256,
                    1,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(&scene.palette[..]))),
                );
                self.palette = Some(scene.palette.clone());
            }
        }
    }

    unsafe fn sync_mesh(&mut self, gl: &glow::Context, id: u64, grid: &Grid) {
        unsafe {
            let size = grid.size();
            let dims = grid.chunk_dims();
            if self.meshes.get(&id).is_some_and(|m| m.size != size)
                && let Some(old) = self.meshes.remove(&id)
            {
                delete_mesh(gl, old);
            }
            let entry = self.meshes.entry(id).or_insert_with(|| ObjectMesh {
                size,
                chunks: (0..dims.x * dims.y * dims.z).map(|_| None).collect(),
            });
            for (i, slot) in entry.chunks.iter_mut().enumerate() {
                let stamp = grid.chunk_stamp(i);
                if slot.as_ref().is_some_and(|c| c.stamp == stamp) {
                    continue;
                }
                let n = i as i32;
                let chunk = IVec3::new(n % dims.x, (n / dims.x) % dims.y, n / (dims.x * dims.y));
                let built = mesh::build_chunk(grid, chunk, &self.glass);
                let buffer = match slot.take() {
                    Some(buffer) => Some(buffer),
                    None => new_chunk_buffer(gl).ok(),
                };
                let Some(mut buffer) = buffer else { continue };
                buffer.stamp = stamp;
                buffer.opaque = built.opaque.len() as i32;
                buffer.glass = built.glass.len() as i32;
                let mut vertices: Vec<Vertex> = built.opaque;
                vertices.extend(built.glass);
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer.vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::cast_slice(&vertices),
                    glow::STATIC_DRAW,
                );
                *slot = Some(buffer);
            }
        }
    }

    pub fn paint(&mut self, gl: &glow::Context, scene: &Scene, _info: PaintCallbackInfo) {
        unsafe {
            self.sync(gl, scene);

            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.disable(glow::CULL_FACE);
            // Limited to the viewport by egui's scissor rectangle.
            gl.clear(glow::DEPTH_BUFFER_BIT);

            gl.use_program(Some(self.voxel_program));
            let location = |name| gl.get_uniform_location(self.voxel_program, name);
            let (mvp, rotation, brightness, alpha) = (
                location("u_mvp"),
                location("u_rotation"),
                location("u_brightness"),
                location("u_alpha"),
            );
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.palette_texture));
            gl.uniform_1_i32(location("u_palette").as_ref(), 0);
            gl.uniform_1_f32(location("u_occlusion").as_ref(), scene.occlusion);
            let tint = location("u_tint");
            gl.uniform_4_f32(tint.as_ref(), 0.0, 0.0, 0.0, 0.0);

            // Solid faces first, then glass blended on top without writing depth.
            for glass_pass in [false, true] {
                if glass_pass {
                    gl.enable(glow::BLEND);
                    gl.blend_func_separate(
                        glow::SRC_ALPHA,
                        glow::ONE_MINUS_SRC_ALPHA,
                        glow::ZERO,
                        glow::ONE,
                    );
                    gl.depth_mask(false);
                } else {
                    gl.disable(glow::BLEND);
                }
                gl.uniform_1_f32(alpha.as_ref(), if glass_pass { 0.45 } else { 1.0 });
                for object in &scene.objects {
                    let Some(mesh) = self.meshes.get(&object.id) else { continue };
                    let matrix = scene.view_projection * object.model;
                    gl.uniform_matrix_4_f32_slice(mvp.as_ref(), false, &matrix.to_cols_array());
                    gl.uniform_matrix_3_f32_slice(
                        rotation.as_ref(),
                        false,
                        &object.rotation.to_cols_array(),
                    );
                    gl.uniform_1_f32(brightness.as_ref(), object.brightness);
                    for chunk in mesh.chunks.iter().flatten() {
                        let (first, count) = if glass_pass {
                            (chunk.opaque, chunk.glass)
                        } else {
                            (0, chunk.opaque)
                        };
                        if count > 0 {
                            gl.bind_vertex_array(Some(chunk.vao));
                            gl.draw_arrays(glow::TRIANGLES, first, count);
                        }
                    }
                }
            }

            // Previews. Depth goes down first so that only the nearest faces show
            // through, and the offset lifts them clear of the voxels they replace.
            gl.enable(glow::POLYGON_OFFSET_FILL);
            gl.polygon_offset(-1.0, -1.0);
            gl.uniform_1_f32(alpha.as_ref(), 0.55);
            gl.uniform_1_f32(brightness.as_ref(), 1.0);
            for ghost in &scene.ghosts {
                let Some(mesh) = self.meshes.get(&ghost.id) else { continue };
                let matrix = scene.view_projection * ghost.model;
                gl.uniform_matrix_4_f32_slice(mvp.as_ref(), false, &matrix.to_cols_array());
                gl.uniform_matrix_3_f32_slice(
                    rotation.as_ref(),
                    false,
                    &ghost.rotation.to_cols_array(),
                );
                let t = ghost.tint;
                gl.uniform_4_f32(tint.as_ref(), t[0], t[1], t[2], t[3]);
                for colour_pass in [false, true] {
                    gl.color_mask(colour_pass, colour_pass, colour_pass, colour_pass);
                    gl.depth_mask(!colour_pass);
                    if colour_pass {
                        gl.enable(glow::BLEND);
                    } else {
                        gl.disable(glow::BLEND);
                    }
                    for chunk in mesh.chunks.iter().flatten() {
                        gl.bind_vertex_array(Some(chunk.vao));
                        gl.draw_arrays(glow::TRIANGLES, 0, chunk.opaque + chunk.glass);
                    }
                }
            }
            gl.disable(glow::POLYGON_OFFSET_FILL);

            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            gl.depth_mask(false);
            gl.use_program(Some(self.line_program));
            let mvp = gl.get_uniform_location(self.line_program, "u_mvp");
            let color = gl.get_uniform_location(self.line_program, "u_color");
            gl.uniform_matrix_4_f32_slice(
                mvp.as_ref(),
                false,
                &scene.view_projection.to_cols_array(),
            );
            gl.bind_vertex_array(Some(self.line_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.line_vbo));
            let shapes = (scene.sheets.iter().map(|s| (s, glow::TRIANGLES)))
                .chain(scene.lines.iter().map(|l| (l, glow::LINES)));
            for (lines, mode) in shapes {
                if lines.on_top {
                    gl.disable(glow::DEPTH_TEST);
                } else {
                    gl.enable(glow::DEPTH_TEST);
                }
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::cast_slice(&lines.points),
                    glow::STREAM_DRAW,
                );
                let c = lines.color;
                gl.uniform_4_f32(color.as_ref(), c[0], c[1], c[2], c[3]);
                gl.draw_arrays(mode, 0, lines.points.len() as i32);
            }

            // Hand a clean state back to egui.
            gl.depth_mask(true);
            gl.disable(glow::DEPTH_TEST);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.use_program(None);
        }
    }

    pub fn destroy(&mut self, gl: &glow::Context) {
        unsafe {
            for (_, mesh) in self.meshes.drain() {
                delete_mesh(gl, mesh);
            }
            gl.delete_program(self.voxel_program);
            gl.delete_program(self.line_program);
            gl.delete_texture(self.palette_texture);
            gl.delete_vertex_array(self.line_vao);
            gl.delete_buffer(self.line_vbo);
        }
    }
}

unsafe fn new_chunk_buffer(gl: &glow::Context) -> Result<ChunkBuffer, String> {
    unsafe {
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let stride = std::mem::size_of::<Vertex>() as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 3, glow::UNSIGNED_SHORT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 2, glow::UNSIGNED_BYTE, false, stride, 6);
        gl.bind_vertex_array(None);
        Ok(ChunkBuffer { stamp: 0, vao, vbo, opaque: 0, glass: 0 })
    }
}

unsafe fn delete_mesh(gl: &glow::Context, mesh: ObjectMesh) {
    unsafe {
        for chunk in mesh.chunks.into_iter().flatten() {
            gl.delete_vertex_array(chunk.vao);
            gl.delete_buffer(chunk.vbo);
        }
    }
}
