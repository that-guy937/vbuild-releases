//! Reading and writing MagicaVoxel `.vox` files, including the scene graph
//! (multiple named objects, groups, layers) and materials.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::IVec3;
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush};

use crate::model::{Dict, Grid, Group, Layer, MAX_DIM, Object, Project, Rot, Transform, dict_get};

const VERSION: i32 = 150;
/// Guards against files that would exhaust memory.
const MAX_TOTAL_VOLUME: usize = 1 << 30;
const MAX_NODES_VISITED: usize = 50_000;
const MAX_DEPTH: usize = 64;
/// Positions further out than this are clamped, which keeps transform maths from overflowing.
const MAX_COORD: i32 = 1 << 20;

#[derive(Debug)]
pub struct VoxError(pub String);

impl std::fmt::Display for VoxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VoxError {}

fn err<T>(message: impl Into<String>) -> Result<T, VoxError> {
    Err(VoxError(message.into()))
}

// ---------------------------------------------------------------- reading

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], VoxError> {
        if n > self.remaining() {
            return err("file ends unexpectedly");
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn id(&mut self) -> Result<[u8; 4], VoxError> {
        let b = self.bytes(4)?;
        Ok([b[0], b[1], b[2], b[3]])
    }

    fn i32(&mut self) -> Result<i32, VoxError> {
        let b = self.bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn len(&mut self) -> Result<usize, VoxError> {
        let n = self.i32()?;
        usize::try_from(n).map_err(|_| VoxError("negative length in file".into()))
    }

    fn string(&mut self) -> Result<String, VoxError> {
        let n = self.len()?;
        Ok(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }

    fn dict(&mut self) -> Result<Dict, VoxError> {
        let n = self.len()?;
        // Every entry takes at least 8 bytes.
        if n > self.remaining() / 8 {
            return err("corrupt dictionary");
        }
        (0..n).map(|_| Ok((self.string()?, self.string()?))).collect()
    }

    fn chunk(&mut self) -> Result<Chunk<'a>, VoxError> {
        let id = self.id()?;
        let content = self.len()?;
        let children = self.len()?;
        Ok(Chunk { id, content: self.bytes(content)?, children: self.bytes(children)? })
    }
}

struct Chunk<'a> {
    id: [u8; 4],
    content: &'a [u8],
    children: &'a [u8],
}

enum Node {
    Transform { attrs: Dict, child: i32, layer: i32, frame: Dict, frames: usize },
    Group { children: Vec<i32> },
    Shape { models: Vec<i32> },
}

/// A parsed document plus notes about anything that could not be kept.
pub struct Loaded {
    pub project: Project,
    pub warnings: Vec<String>,
}

pub fn read(data: &[u8]) -> Result<Loaded, VoxError> {
    let mut file = Reader::new(data);
    if file.id()? != *b"VOX " {
        return err("not a MagicaVoxel .vox file");
    }
    let _version = file.i32()?;
    let Chunk { id, children: body, .. } = file.chunk()?;
    if id != *b"MAIN" {
        return err("missing MAIN chunk");
    }

    let mut project = Project::empty();
    let mut warnings = Vec::new();
    let mut models: Vec<Arc<Grid>> = Vec::new();
    let mut pending_size: Option<IVec3> = None;
    let mut nodes: HashMap<i32, Node> = HashMap::new();
    let mut total_volume = 0usize;

    let mut chunks = Reader::new(body);
    while chunks.remaining() >= 12 {
        let Chunk { id, content, children } = chunks.chunk()?;
        let mut r = Reader::new(content);
        match &id {
            b"SIZE" => {
                let size = IVec3::new(r.i32()?, r.i32()?, r.i32()?);
                if size.min_element() < 1 || size.max_element() > MAX_DIM {
                    return err(format!(
                        "unsupported object size {} x {} x {}",
                        size.x, size.y, size.z
                    ));
                }
                pending_size = Some(size);
            }
            b"XYZI" => {
                let Some(size) = pending_size.take() else {
                    return err("voxel data without a size");
                };
                total_volume += (size.x * size.y * size.z) as usize;
                if total_volume > MAX_TOTAL_VOLUME {
                    return err("file is too large to open");
                }
                let count = r.len()?;
                let Some(bytes) = count.checked_mul(4) else {
                    return err("corrupt voxel count");
                };
                let mut grid = Grid::new(size);
                for v in r.bytes(bytes)?.as_chunks::<4>().0 {
                    grid.set(IVec3::new(v[0] as i32, v[1] as i32, v[2] as i32), v[3]);
                }
                models.push(Arc::new(grid));
            }
            // Teardown's own compressed voxel data, used in place of `XYZI`.
            b"TDCZ" => {
                let Some(size) = pending_size.take() else {
                    return err("voxel data without a size");
                };
                total_volume += (size.x * size.y * size.z) as usize;
                if total_volume > MAX_TOTAL_VOLUME {
                    return err("file is too large to open");
                }
                if IVec3::new(r.i32()?, r.i32()?, r.i32()?) != size {
                    return err("compressed voxel data does not match its size");
                }
                models.push(Arc::new(decompress(size, r.bytes(r.remaining())?)?));
            }
            b"RGBA" => {
                // File entry i holds the colour of palette index i + 1. Some tools
                // leave out the unused 256th entry.
                let raw = r.bytes(r.remaining())?;
                project.palette[0] = [0; 4];
                for (i, c) in raw.as_chunks::<4>().0.iter().take(255).enumerate() {
                    project.palette[i + 1] = *c;
                }
            }
            b"MATL" => {
                let material = r.i32()?;
                project.materials.insert(material, r.dict()?);
            }
            b"nTRN" => {
                let node = r.i32()?;
                let attrs = r.dict()?;
                let child = r.i32()?;
                let _reserved = r.i32()?;
                let layer = r.i32()?;
                let frames = r.len()?;
                let frame = if frames > 0 { r.dict()? } else { Vec::new() };
                nodes.insert(node, Node::Transform { attrs, child, layer, frame, frames });
            }
            b"nGRP" => {
                let node = r.i32()?;
                let _attrs = r.dict()?;
                let n = r.len()?;
                if n > r.remaining() / 4 {
                    return err("corrupt group node");
                }
                let children = (0..n).map(|_| r.i32()).collect::<Result<_, _>>()?;
                nodes.insert(node, Node::Group { children });
            }
            b"nSHP" => {
                let node = r.i32()?;
                let _attrs = r.dict()?;
                let n = r.len()?;
                if n > r.remaining() / 8 {
                    return err("corrupt shape node");
                }
                let mut ids = Vec::with_capacity(n);
                for _ in 0..n {
                    ids.push(r.i32()?);
                    r.dict()?;
                }
                nodes.insert(node, Node::Shape { models: ids });
            }
            b"LAYR" => {
                let layer = r.i32()?;
                project.layers.push(Layer { id: layer, attrs: r.dict()? });
            }
            // The model count is implied by the chunks themselves.
            b"PACK" => {}
            _ => {
                if !children.is_empty() {
                    warnings.push(format!(
                        "Skipped unsupported nested chunk {}",
                        String::from_utf8_lossy(&id)
                    ));
                } else {
                    project.extra_chunks.push((id, content.to_vec()));
                }
            }
        }
    }

    if nodes.is_empty() {
        // Old files have no scene graph: one object per model, resting on the ground.
        for grid in &models {
            let id = project.allocate_id();
            let z = grid.size().z / 2;
            project.objects.push(Object {
                id,
                name: String::new(),
                parent: None,
                local: Transform::at(IVec3::new(0, 0, z)),
                hidden: false,
                layer: 0,
                attrs: Vec::new(),
                grid: grid.clone(),
            });
        }
    } else {
        let mut builder = SceneBuilder {
            nodes: &nodes,
            models: &models,
            project: &mut project,
            warnings: &mut warnings,
            visited: 0,
            animated: false,
        };
        builder.transform_node(0, None, 0, true)?;
        if builder.animated {
            warnings.push("Animation frames are not supported; only the first was kept".into());
        }
    }

    // A palette-only file still opens, with somewhere to draw.
    if project.objects.is_empty() {
        let size = IVec3::splat(40);
        project.add_object("object", Grid::new(size), Transform::at(IVec3::new(0, 0, size.z / 2)));
        warnings.push("The file has no voxel models, so an empty object was added".into());
    }
    Ok(Loaded { project, warnings })
}

/// Inflates a zlib stream holding one byte per cell, X changing fastest. Teardown
/// ends the stream with a flush rather than a final block, so it is read as a stream.
fn decompress(size: IVec3, data: &[u8]) -> Result<Grid, VoxError> {
    let mut cells = vec![0u8; (size.x * size.y * size.z) as usize];
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let result = inflate(&mut state, data, &mut cells, MZFlush::Sync);
    if result.bytes_written != cells.len() {
        return err("compressed voxel data is damaged");
    }
    let mut grid = Grid::new(size);
    for (i, value) in cells.into_iter().enumerate().filter(|(_, v)| *v != 0) {
        let i = i as i32;
        grid.set(IVec3::new(i % size.x, (i / size.x) % size.y, i / (size.x * size.y)), value);
    }
    Ok(grid)
}

struct SceneBuilder<'a> {
    nodes: &'a HashMap<i32, Node>,
    models: &'a [Arc<Grid>],
    project: &'a mut Project,
    warnings: &'a mut Vec<String>,
    visited: usize,
    animated: bool,
}

impl SceneBuilder<'_> {
    fn transform_node(
        &mut self,
        node: i32,
        parent: Option<u64>,
        depth: usize,
        is_root: bool,
    ) -> Result<(), VoxError> {
        self.visited += 1;
        if depth > MAX_DEPTH || self.visited > MAX_NODES_VISITED {
            return err("scene graph is too deep or contains a loop");
        }
        let nodes = self.nodes;
        let Some(Node::Transform { attrs, child, layer, frame, frames }) = nodes.get(&node) else {
            return err("broken scene graph: expected a transform node");
        };
        self.animated |= *frames > 1;
        let local = parse_transform(frame);
        // Unnamed objects stay unnamed so saving does not invent names.
        let name = dict_get(attrs, "_name").filter(|n| !n.is_empty()).map(str::to_owned);
        let hidden = dict_get(attrs, "_hidden") == Some("1");
        let extra: Dict = attrs
            .iter()
            .filter(|(k, _)| k != "_name" && k != "_hidden")
            .cloned()
            .collect();

        match nodes.get(child) {
            Some(Node::Group { children }) => {
                // A plain root needs no group of its own.
                let plain_root =
                    is_root && local == Transform::default() && name.is_none() && !hidden;
                let group = if plain_root {
                    parent
                } else {
                    let id = self.project.allocate_id();
                    self.project.groups.push(Group {
                        id,
                        name: name.unwrap_or_default(),
                        parent,
                        local,
                        hidden,
                        layer: *layer,
                        attrs: extra,
                    });
                    Some(id)
                };
                for c in children {
                    self.transform_node(*c, group, depth + 1, false)?;
                }
            }
            Some(Node::Shape { models }) => {
                self.animated |= models.len() > 1;
                let Some(grid) = models
                    .first()
                    .and_then(|m| usize::try_from(*m).ok())
                    .and_then(|m| self.models.get(m))
                else {
                    self.warnings.push("Skipped an object that refers to a missing model".into());
                    return Ok(());
                };
                let id = self.project.allocate_id();
                self.project.objects.push(Object {
                    id,
                    name: name.unwrap_or_default(),
                    parent,
                    local,
                    hidden,
                    layer: *layer,
                    attrs: extra,
                    grid: grid.clone(),
                });
            }
            _ => return err("broken scene graph: transform node without a child"),
        }
        Ok(())
    }
}

fn parse_transform(frame: &Dict) -> Transform {
    let rot = dict_get(frame, "_r")
        .and_then(|s| s.parse::<u8>().ok())
        .and_then(Rot::from_byte)
        .unwrap_or_default();
    let pos = dict_get(frame, "_t")
        .map(|s| {
            let mut parts = s
                .split_whitespace()
                .map(|p| p.parse::<i32>().unwrap_or(0).clamp(-MAX_COORD, MAX_COORD));
            let mut next = || parts.next().unwrap_or(0);
            IVec3::new(next(), next(), next())
        })
        .unwrap_or(IVec3::ZERO);
    Transform { rot, pos }
}

// ---------------------------------------------------------------- writing

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    put_i32(out, s.len() as i32);
    out.extend_from_slice(s.as_bytes());
}

fn put_dict(out: &mut Vec<u8>, dict: &[(String, String)]) {
    put_i32(out, dict.len() as i32);
    for (k, v) in dict {
        put_string(out, k);
        put_string(out, v);
    }
}

fn put_chunk(out: &mut Vec<u8>, id: &[u8; 4], content: &[u8]) {
    out.extend_from_slice(id);
    put_i32(out, content.len() as i32);
    put_i32(out, 0);
    out.extend_from_slice(content);
}

struct NodeInfo<'a> {
    name: &'a str,
    hidden: bool,
    layer: i32,
    local: Transform,
    attrs: &'a Dict,
}

fn transform_chunk(out: &mut Vec<u8>, node: i32, child: i32, info: &NodeInfo) {
    let mut attrs = Vec::new();
    if !info.name.is_empty() {
        attrs.push(("_name".to_owned(), info.name.to_owned()));
    }
    if info.hidden {
        attrs.push(("_hidden".to_owned(), "1".to_owned()));
    }
    attrs.extend(info.attrs.iter().cloned());
    let mut frame = Vec::new();
    if info.local.rot != Rot::IDENTITY {
        frame.push(("_r".to_owned(), info.local.rot.to_byte().to_string()));
    }
    let p = info.local.pos;
    if p != IVec3::ZERO {
        frame.push(("_t".to_owned(), format!("{} {} {}", p.x, p.y, p.z)));
    }
    let mut c = Vec::new();
    put_i32(&mut c, node);
    put_dict(&mut c, &attrs);
    put_i32(&mut c, child);
    put_i32(&mut c, -1);
    put_i32(&mut c, info.layer);
    put_i32(&mut c, 1);
    put_dict(&mut c, &frame);
    put_chunk(out, b"nTRN", &c);
}

enum Child<'a> {
    Group(&'a Group),
    Object(&'a Object),
}

struct SceneWriter<'a> {
    /// Children of each group (`None` is the root), in creation order.
    children: BTreeMap<Option<u64>, BTreeMap<u64, Child<'a>>>,
    model_of: HashMap<*const Grid, i32>,
    next_node: i32,
    out: Vec<u8>,
}

impl<'a> SceneWriter<'a> {
    /// Writes the `nGRP` node `node` and everything below it.
    fn group(&mut self, node: i32, parent: Option<u64>) {
        let children = self.children.remove(&parent).unwrap_or_default();
        let ids: Vec<i32> = children
            .iter()
            .map(|_| {
                // Each child takes a transform node followed by its group or shape.
                let id = self.next_node;
                self.next_node += 2;
                id
            })
            .collect();
        let mut c = Vec::new();
        put_i32(&mut c, node);
        put_dict(&mut c, &[]);
        put_i32(&mut c, ids.len() as i32);
        for id in &ids {
            put_i32(&mut c, *id);
        }
        put_chunk(&mut self.out, b"nGRP", &c);

        for (child, id) in children.into_values().zip(ids) {
            match child {
                Child::Group(g) => {
                    let info = NodeInfo {
                        name: &g.name,
                        hidden: g.hidden,
                        layer: g.layer,
                        local: g.local,
                        attrs: &g.attrs,
                    };
                    transform_chunk(&mut self.out, id, id + 1, &info);
                    self.group(id + 1, Some(g.id));
                }
                Child::Object(o) => {
                    let info = NodeInfo {
                        name: &o.name,
                        hidden: o.hidden,
                        layer: o.layer,
                        local: o.local,
                        attrs: &o.attrs,
                    };
                    transform_chunk(&mut self.out, id, id + 1, &info);
                    let mut c = Vec::new();
                    put_i32(&mut c, id + 1);
                    put_dict(&mut c, &[]);
                    put_i32(&mut c, 1);
                    put_i32(&mut c, self.model_of[&Arc::as_ptr(&o.grid)]);
                    put_dict(&mut c, &[]);
                    put_chunk(&mut self.out, b"nSHP", &c);
                }
            }
        }
    }
}

pub fn write(project: &Project) -> Vec<u8> {
    let mut body = Vec::new();

    // Objects sharing a grid are instances and share one model.
    let mut model_of: HashMap<*const Grid, i32> = HashMap::new();
    for object in &project.objects {
        let key = Arc::as_ptr(&object.grid);
        if model_of.contains_key(&key) {
            continue;
        }
        model_of.insert(key, model_of.len() as i32);

        let size = object.grid.size();
        let mut c = Vec::new();
        put_i32(&mut c, size.x);
        put_i32(&mut c, size.y);
        put_i32(&mut c, size.z);
        put_chunk(&mut body, b"SIZE", &c);

        let mut c = Vec::with_capacity(4 + object.grid.count() * 4);
        put_i32(&mut c, object.grid.count() as i32);
        for (p, index) in object.grid.voxels() {
            c.extend_from_slice(&[p.x as u8, p.y as u8, p.z as u8, index]);
        }
        put_chunk(&mut body, b"XYZI", &c);
    }

    let mut children: BTreeMap<Option<u64>, BTreeMap<u64, Child>> = BTreeMap::new();
    let exists = |parent: Option<u64>| parent.filter(|p| project.group(*p).is_some());
    for g in &project.groups {
        children.entry(exists(g.parent)).or_default().insert(g.id, Child::Group(g));
    }
    for o in &project.objects {
        children.entry(exists(o.parent)).or_default().insert(o.id, Child::Object(o));
    }

    let mut scene = SceneWriter { children, model_of, next_node: 2, out: Vec::new() };
    let root = NodeInfo {
        name: "",
        hidden: false,
        layer: -1,
        local: Transform::default(),
        attrs: &Vec::new(),
    };
    transform_chunk(&mut scene.out, 0, 1, &root);
    scene.group(1, None);
    body.extend_from_slice(&scene.out);

    for layer in &project.layers {
        let mut c = Vec::new();
        put_i32(&mut c, layer.id);
        put_dict(&mut c, &layer.attrs);
        put_i32(&mut c, -1);
        put_chunk(&mut body, b"LAYR", &c);
    }

    let mut c = Vec::with_capacity(1024);
    for i in 0..255 {
        c.extend_from_slice(&project.palette[i + 1]);
    }
    c.extend_from_slice(&[0; 4]);
    put_chunk(&mut body, b"RGBA", &c);

    for (id, dict) in &project.materials {
        let mut c = Vec::new();
        put_i32(&mut c, *id);
        put_dict(&mut c, dict);
        put_chunk(&mut body, b"MATL", &c);
    }

    for (id, content) in &project.extra_chunks {
        put_chunk(&mut body, id, content);
    }

    let mut out = Vec::with_capacity(body.len() + 20);
    out.extend_from_slice(b"VOX ");
    put_i32(&mut out, VERSION);
    out.extend_from_slice(b"MAIN");
    put_i32(&mut out, 0);
    put_i32(&mut out, body.len() as i32);
    out.extend_from_slice(&body);
    out
}
