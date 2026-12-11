//! Teardown compatibility: the palette-index material layout, model checks and
//! export of a ready-to-play mod folder.
//!
//! Teardown decides what a voxel is made of from its palette *index*, not its colour.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use glam::IVec3;

use crate::model::{Grid, Object, Project, Transform, dict_get};
use crate::vox;

/// Metres per voxel.
pub const VOXEL_METRES: f32 = 0.1;
/// Objects bigger than this in volume are allowed but hurt performance.
const COMFORTABLE_VOLUME: i32 = 128 * 128 * 128;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Material {
    Glass,
    Grass,
    Dirt,
    Rock,
    Wood,
    Concrete,
    Brick,
    Plaster,
    WeakMetal,
    HeavyMetal,
    Plastic,
    HardMetal,
    HardMasonry,
    Unphysical,
    Reserved,
}

impl Material {
    pub const ALL: [Material; 15] = [
        Material::Glass,
        Material::Grass,
        Material::Dirt,
        Material::Rock,
        Material::Wood,
        Material::Concrete,
        Material::Brick,
        Material::Plaster,
        Material::WeakMetal,
        Material::HeavyMetal,
        Material::Plastic,
        Material::HardMetal,
        Material::HardMasonry,
        Material::Unphysical,
        Material::Reserved,
    ];

    /// Inclusive palette index ranges.
    pub fn ranges(self) -> &'static [(u8, u8)] {
        match self {
            Material::Glass => &[(1, 8)],
            Material::Grass => &[(9, 24)],
            Material::Dirt => &[(25, 40)],
            Material::Rock => &[(41, 56)],
            Material::Wood => &[(57, 72)],
            Material::Concrete => &[(73, 88)],
            Material::Brick => &[(89, 104)],
            Material::Plaster => &[(105, 120)],
            Material::WeakMetal => &[(121, 136)],
            Material::HeavyMetal => &[(137, 152)],
            Material::Plastic => &[(153, 168)],
            Material::HardMetal => &[(169, 176)],
            Material::HardMasonry => &[(177, 184)],
            Material::Unphysical => &[(225, 240)],
            Material::Reserved => &[(185, 224), (241, 255)],
        }
    }

    pub fn indices(self) -> impl Iterator<Item = u8> {
        self.ranges().iter().flat_map(|(a, b)| *a..=*b)
    }

    pub fn label(self) -> &'static str {
        match self {
            Material::Glass => "Glass",
            Material::Grass => "Grass",
            Material::Dirt => "Dirt",
            Material::Rock => "Rock",
            Material::Wood => "Wood",
            Material::Concrete => "Concrete",
            Material::Brick => "Brick",
            Material::Plaster => "Plaster",
            Material::WeakMetal => "Weak metal",
            Material::HeavyMetal => "Heavy metal",
            Material::Plastic => "Plastic",
            Material::HardMetal => "Hard metal",
            Material::HardMasonry => "Hard masonry",
            Material::Unphysical => "Unphysical",
            Material::Reserved => "Reserved",
        }
    }

    /// How the material behaves in game.
    pub fn behaviour(self) -> &'static str {
        match self {
            Material::Glass => "Soft and see-through. Everything breaks it.",
            Material::Grass => "Soft. Everything breaks it.",
            Material::Dirt => "Soft. Sledge, guns and explosives break it.",
            Material::Rock => "Unbreakable.",
            Material::Wood => "Soft. Everything breaks it.",
            Material::Concrete => "Medium. Guns and explosives break it.",
            Material::Brick => "Medium. Guns and explosives break it.",
            Material::Plaster => "Soft. Sledge, guns and explosives break it.",
            Material::WeakMetal => "Medium. Blowtorch, guns and explosives break it.",
            Material::HeavyMetal => "Unbreakable.",
            Material::Plastic => "Soft. Everything breaks it.",
            Material::HardMetal => "Hard. Only explosives break it.",
            Material::HardMasonry => "Hard. Only explosives break it.",
            Material::Unphysical => "Not physical: use for purely visual detail.",
            Material::Reserved => "Reserved by the game. Avoid these indices.",
        }
    }
}

/// Voxels with this palette index add holes to objects.
pub const HOLE_INDEX: u8 = 255;

pub fn material_of(index: u8) -> Material {
    Material::ALL
        .into_iter()
        .find(|m| m.ranges().iter().any(|(a, b)| (*a..=*b).contains(&index)))
        .unwrap_or(Material::Reserved)
}

// ---------------------------------------------------------------- checks

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Warning,
    Info,
}

#[derive(Debug)]
pub struct Issue {
    pub severity: Severity,
    pub object: Option<u64>,
    pub message: String,
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || " _-".contains(c))
}

/// Looks for things that would behave unexpectedly in Teardown.
pub fn check(project: &Project) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut names = HashSet::new();
    for object in &project.objects {
        let mut add = |severity, message: String| {
            issues.push(Issue { severity, object: Some(object.id), message });
        };
        let name = &object.name;
        if project.is_hidden(object) {
            add(Severity::Info, format!("\"{name}\" is hidden and will not be exported."));
            continue;
        }
        if object.grid.count() == 0 {
            add(Severity::Info, format!("\"{name}\" is empty and will not be exported."));
            continue;
        }
        let reserved = object
            .grid
            .voxels()
            .filter(|(_, i)| *i != HOLE_INDEX && material_of(*i) == Material::Reserved)
            .count();
        if reserved > 0 {
            add(
                Severity::Warning,
                format!("\"{name}\" has {reserved} voxels on reserved palette indices."),
            );
        }
        let holes = object.grid.voxels().filter(|(_, i)| *i == HOLE_INDEX).count();
        if holes > 0 {
            add(
                Severity::Info,
                format!("\"{name}\" has {holes} voxels on index 255, which add holes."),
            );
        }
        let size = object.grid.size();
        if size.x * size.y * size.z > COMFORTABLE_VOLUME {
            add(
                Severity::Info,
                format!(
                    "\"{name}\" is {} x {} x {}. Splitting large objects improves performance.",
                    size.x, size.y, size.z
                ),
            );
        }
        if !is_safe_name(name) {
            add(
                Severity::Info,
                format!("\"{name}\" will be renamed on export (use letters, digits, spaces)."),
            );
        }
        if !names.insert(name.to_lowercase()) {
            add(
                Severity::Info,
                format!("More than one object is called \"{name}\"; export will number them."),
            );
        }
    }

    let used = project.used_indices();
    for index in (1..=255u8).filter(|i| used[*i as usize]) {
        let material = material_of(index);
        let glass = project.is_glass(index);
        if material == Material::Glass && !glass {
            issues.push(Issue {
                severity: Severity::Info,
                object: None,
                message: format!("Colour {index} is glass in game but does not look like glass."),
            });
        }
        if material != Material::Glass && glass {
            issues.push(Issue {
                severity: Severity::Warning,
                object: None,
                message: format!(
                    "Colour {index} looks like glass but behaves as {}.",
                    material.label().to_lowercase()
                ),
            });
        }
        if project.is_emissive(index) {
            let power = project
                .materials
                .get(&(index as i32))
                .and_then(|m| dict_get(m, "_flux"))
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.0);
            if power < 2.0 {
                issues.push(Issue {
                    severity: Severity::Info,
                    object: None,
                    message: format!("Colour {index} is emissive but needs Power 2+ to glow."),
                });
            }
        }
    }
    issues
}

// ---------------------------------------------------------------- baking

/// Applies an object's rotation to its voxels and trims empty space, giving a grid
/// with no rotation plus the position it needs to stay exactly where it was.
/// Returns `None` for an empty object.
pub fn bake(project: &Project, object: &Object) -> Option<(Grid, IVec3)> {
    let placement = project.placement(object);
    let Transform { rot, pos } = placement.transform;
    let cells: Vec<(IVec3, u8)> = object
        .grid
        .voxels()
        .map(|(p, index)| {
            // Work in half voxels so that voxel centres stay integers.
            let centre = pos * 2 + rot.apply(p * 2 + IVec3::ONE - placement.half * 2);
            ((centre - IVec3::ONE) / 2, index)
        })
        .collect();
    let first = cells.first()?.0;
    let (min, max) = cells
        .iter()
        .fold((first, first), |(lo, hi), (c, _)| (lo.min(*c), hi.max(*c)));
    let mut grid = Grid::new(max - min + IVec3::ONE);
    for (cell, index) in cells {
        grid.set(cell - min, index);
    }
    let translation = min + grid.size() / 2;
    Some((grid, translation))
}

// ---------------------------------------------------------------- export

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Physics {
    /// Fixed to the world.
    Static,
    /// All objects form one movable body.
    OneBody,
    /// Every object is its own movable body.
    SeparateBodies,
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub mod_name: String,
    pub author: String,
    pub description: String,
    pub physics: Physics,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mod_name: "My VBuild Model".into(),
            author: String::new(),
            description: "Made with VBuild".into(),
            physics: Physics::OneBody,
        }
    }
}

pub struct ModFiles {
    /// Suggested name of the mod folder.
    pub folder: String,
    /// Paths relative to the mod folder.
    pub files: Vec<(PathBuf, Vec<u8>)>,
    pub object_count: usize,
}

/// Keeps ASCII letters, digits, spaces, `_` and `-`.
fn safe_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || " _-".contains(c) { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.chars().any(|c| c.is_ascii_alphanumeric()) {
        cleaned.to_owned()
    } else {
        fallback.to_owned()
    }
}

/// Voxel count along an axis written as metres.
fn metres(voxels: i32) -> String {
    let sign = if voxels < 0 { "-" } else { "" };
    let v = voxels.unsigned_abs();
    format!("{sign}{}.{}", v / 10, v % 10)
}

/// MagicaVoxel is Z up, Teardown is Y up: (x, y, z) becomes (x, z, -y).
fn teardown_pos(p: IVec3) -> String {
    format!("{} {} {}", metres(p.x), metres(p.z), metres(-p.y))
}

struct Piece {
    name: String,
    /// Where Teardown anchors the shape, in MagicaVoxel voxel coordinates.
    anchor: IVec3,
}

fn body_xml(pieces: &[Piece], file: &str, physics: Physics, shift: IVec3, indent: &str) -> String {
    let vox_line = |piece: &Piece| {
        format!(
            "<vox pos=\"{}\" file=\"MOD/vox/{file}\" object=\"{}\"/>\n",
            teardown_pos(piece.anchor - shift),
            piece.name
        )
    };
    let mut out = String::new();
    match physics {
        Physics::Static | Physics::OneBody => {
            let dynamic = if physics == Physics::OneBody { " dynamic=\"true\"" } else { "" };
            out += &format!("{indent}<body{dynamic}>\n");
            for piece in pieces {
                out += &format!("{indent}\t{}", vox_line(piece));
            }
            out += &format!("{indent}</body>\n");
        }
        Physics::SeparateBodies => {
            for piece in pieces {
                out += &format!("{indent}<body dynamic=\"true\">\n");
                out += &format!("{indent}\t{}", vox_line(piece));
                out += &format!("{indent}</body>\n");
            }
        }
    }
    out
}

/// Builds the contents of a Teardown mod: a flattened `.vox` file, a spawnable
/// prefab and a small test level.
pub fn build_mod(project: &Project, options: &ExportOptions) -> Result<ModFiles, String> {
    let folder = safe_name(&options.mod_name, "vbuild mod");
    let slug = folder.to_lowercase().replace([' ', '-'], "_");

    let mut flat = Project::empty();
    flat.palette = project.palette;
    flat.materials = project.materials.clone();
    flat.extra_chunks = project.extra_chunks.clone();

    let mut pieces = Vec::new();
    let mut names = HashSet::new();
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    for object in project.objects.iter().filter(|o| !project.is_hidden(o)) {
        let Some((grid, translation)) = bake(project, object) else {
            continue;
        };
        let base = safe_name(&object.name, "object");
        let mut name = base.clone();
        let mut n = 2;
        while !names.insert(name.to_lowercase()) {
            name = format!("{base}_{n}");
            n += 1;
        }
        let size = grid.size();
        let min = translation - size / 2;
        lo = lo.min(min);
        hi = hi.max(min + size);
        // Teardown puts a shape's origin at the bottom of the model, at
        // floor(size / 2) along MagicaVoxel X and Y.
        let anchor = translation - IVec3::new(0, 0, size.z / 2);
        let id = flat.add_object(&name, grid, Transform::at(translation));
        if let Some(o) = flat.object_mut(id) {
            o.name = name.clone();
        }
        pieces.push(Piece { name, anchor });
    }
    if pieces.is_empty() {
        return Err("There is nothing to export: every object is empty or hidden.".into());
    }

    // The prefab origin is the bottom centre of the whole model.
    let shift = IVec3::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, lo.z);
    let vox_file = format!("{slug}.vox");
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");

    let info = format!(
        "name = {}\nauthor = {}\ndescription = {}\ntags = Map, Asset\n",
        one_line(&options.mod_name),
        one_line(&options.author),
        one_line(&options.description)
    );
    let prefab = format!(
        "<prefab version=\"1.0.0\">\n\t<group name=\"{folder}\">\n{}\t</group>\n</prefab>\n",
        body_xml(&pieces, &vox_file, options.physics, shift, "\t\t")
    );
    // The spawn point stands a few metres in front of the model.
    let spawn_distance = (hi.y - lo.y) / 2 + 60;
    let level = format!(
        "<scene version=\"3\" shadowVolume=\"100 50 100\">\n\
         \t<environment template=\"sunny\"/>\n\
         \t<spawnpoint pos=\"0.0 0.5 {}\"/>\n\
         \t<voxbox pos=\"-50.0 -0.1 -50.0\" size=\"1000 1 1000\" color=\"0.45 0.45 0.45\"/>\n\
         {}</scene>\n",
        metres(spawn_distance),
        body_xml(&pieces, &vox_file, options.physics, shift, "\t")
    );
    let spawn = format!("prefab/{slug}.xml : VBuild/{folder}\n");

    let object_count = pieces.len();
    Ok(ModFiles {
        folder,
        object_count,
        files: vec![
            (PathBuf::from("info.txt"), info.into_bytes()),
            (PathBuf::from("main.xml"), level.into_bytes()),
            (PathBuf::from("spawn.txt"), spawn.into_bytes()),
            (Path::new("prefab").join(format!("{slug}.xml")), prefab.into_bytes()),
            (Path::new("vox").join(vox_file), vox::write(&flat)),
        ],
    })
}

/// Writes the mod into `dir`, which is created if needed.
pub fn write_mod(dir: &Path, files: &ModFiles) -> std::io::Result<()> {
    for (relative, contents) in &files.files {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, contents)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Group, Rot};

    #[test]
    fn every_index_has_one_material() {
        for index in 1..=255u8 {
            let owners = Material::ALL
                .iter()
                .filter(|m| m.indices().any(|i| i == index))
                .count();
            assert_eq!(owners, 1, "index {index}");
        }
        assert_eq!(material_of(9), Material::Grass);
        assert_eq!(material_of(57), Material::Wood);
        assert_eq!(material_of(72), Material::Wood);
    }

    /// World cells of a project, independent of how the objects are stored.
    fn cells(project: &Project) -> Vec<([i32; 3], u8)> {
        let mut out: Vec<_> = project
            .objects
            .iter()
            .flat_map(|o| {
                let place = project.placement(o);
                o.grid.voxels().map(move |(p, i)| {
                    let c = place.grid_to_world(p.as_vec3() + 0.5).floor().as_ivec3();
                    (c.to_array(), i)
                })
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn bake_keeps_voxels_in_place() {
        let mut grid = Grid::new(IVec3::new(7, 4, 5));
        grid.set(IVec3::new(0, 0, 0), 1);
        grid.set(IVec3::new(6, 1, 2), 2);
        grid.set(IVec3::new(3, 3, 4), 3);
        for byte in 0..128u8 {
            let Some(rot) = Rot::from_byte(byte) else { continue };
            let mut project = Project::empty();
            let group = project.allocate_id();
            project.groups.push(Group {
                id: group,
                name: "g".into(),
                parent: None,
                local: Transform { rot: Rot::quarter_turn(0), pos: IVec3::new(2, 3, 4) },
                hidden: false,
                layer: 0,
                attrs: Vec::new(),
            });
            let id = project.add_object("a", grid.clone(), Transform { rot, pos: IVec3::new(-9, 5, 11) });
            project.object_mut(id).unwrap().parent = Some(group);

            let (baked, translation) = bake(&project, &project.objects[0]).unwrap();
            let mut flat = Project::empty();
            flat.add_object("a", baked, Transform::at(translation));
            assert_eq!(cells(&project), cells(&flat), "rotation {byte}");
        }
    }

    #[test]
    fn export_places_shapes_in_metres() {
        let mut project = Project::empty();
        // A 5 x 3 x 2 box and a second one 10 voxels further along X and Y.
        for (name, pos) in [("a", IVec3::new(0, 0, 1)), ("a", IVec3::new(10, 10, 1))] {
            let mut grid = Grid::new(IVec3::new(5, 3, 2));
            for x in 0..5 {
                for y in 0..3 {
                    for z in 0..2 {
                        grid.set(IVec3::new(x, y, z), 57);
                    }
                }
            }
            let id = project.add_object(name, grid, Transform::at(pos));
            project.object_mut(id).unwrap().name = name.into();
        }
        let files = build_mod(&project, &ExportOptions::default()).unwrap();
        assert_eq!(files.object_count, 2);
        let prefab = files
            .files
            .iter()
            .find(|(p, _)| p.starts_with("prefab"))
            .map(|(_, c)| String::from_utf8(c.clone()).unwrap())
            .unwrap();
        // Model spans x -2..13, y -1..12, so the shift is (5, 5, 0).
        // Anchors are (0, 0, 0) and (10, 10, 0); Teardown is (x, z, -y).
        assert!(prefab.contains("pos=\"-0.5 0.0 0.5\""), "{prefab}");
        assert!(prefab.contains("pos=\"0.5 0.0 -0.5\""), "{prefab}");
        assert!(prefab.contains("object=\"a\"") && prefab.contains("object=\"a_2\""));
        assert!(prefab.contains("file=\"MOD/vox/my_vbuild_model.vox\""));
    }

    #[test]
    fn metres_formats_negatives() {
        assert_eq!(metres(0), "0.0");
        assert_eq!(metres(-5), "-0.5");
        assert_eq!(metres(123), "12.3");
    }
}
