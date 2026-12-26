//! The pipelines a world's frames draw with, compiled before they do (`docs/decisions.md`,
//! 2026-12-25): the first compile of the scene's shaders on a machine takes its driver a
//! minute of one core, which was a window that showed nothing for that long and then held its
//! first frame of the world for half of it. VisionCraft compiles a pipeline when a pass first
//! uses it and lists what frames will need; here the list is asked for a **world**: what
//! stands in it, and what it can come to need while it is played (a soldier who walks in, the
//! first smoke, the first rain), as the files, the prefabs and the water it has say. A host
//! compiles the list on its threads, or in slices where it has none, before it shows the
//! world, and tells the renderer to say what a frame needed later all the same, and to leave
//! out the particles of it ([`WorldRenderer::set_leave_out_uncompiled`]).

use super::WorldRenderer;
use gamecraft_world::{Component, World};
use visioncraft_render as vc;

/// One pipeline to compile, on any thread natively ([`WorldRenderer::pipelines_ahead`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineJob(vc::PipelineJob);

impl PipelineJob {
    /// Compiles it on this thread; nothing when it is compiled.
    pub fn compile(&self) {
        self.0.compile();
    }

    /// Whether it is compiled.
    pub fn is_compiled(&self) -> bool {
        self.0.is_compiled()
    }

    /// What names its shader: the driver compiles the first pipeline of a shader and finds the
    /// others in its cache, so two threads must not take two of one at once.
    pub fn shader(&self) -> &str {
        self.0.shader()
    }

    /// Its name, for a log.
    pub fn label(&self) -> &str {
        self.0.label()
    }
}

/// What the model files of a world can make a scene draw, read from their glTF text: a word
/// that is there and means something else costs a compile too many, never a wrong picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileNeeds {
    skinned: bool,
    tangents: bool,
    glass: bool,
    /// Blended materials in a file with skins, in one with tangents.
    skinned_blended: bool,
    tangents_blended: bool,
}

impl FileNeeds {
    /// The needs of the model file `bytes` at `path`; none for a file that is no model.
    pub(crate) fn of(path: &str, bytes: &[u8]) -> FileNeeds {
        let lower = path.to_ascii_lowercase();
        let text = if lower.ends_with(".glb") {
            // The header (12 bytes), then the JSON chunk: its length, its type, its text.
            let length = bytes
                .get(12..16)
                .and_then(|b| b.try_into().ok())
                .map_or(0, u32::from_le_bytes);
            let end = usize::try_from(length)
                .ok()
                .and_then(|length| length.checked_add(20));
            end.and_then(|end| bytes.get(20..end)).unwrap_or_default()
        } else if lower.ends_with(".gltf") {
            bytes
        } else {
            return FileNeeds::default();
        };
        let text = String::from_utf8_lossy(text).to_ascii_lowercase();
        let has = |word: &str| text.contains(word);
        let (skinned, tangents) = (has("\"skins\""), has("\"tangent\""));
        let glass = has("glass") || has("khr_materials_transmission");
        let blended = glass || has("\"blend\"");
        FileNeeds {
            skinned,
            tangents,
            glass,
            skinned_blended: skinned && blended,
            tangents_blended: tangents && blended,
        }
    }

    pub(crate) fn add(&mut self, other: FileNeeds) {
        self.skinned |= other.skinned;
        self.tangents |= other.tangents;
        self.glass |= other.glass;
        self.skinned_blended |= other.skinned_blended;
        self.tangents_blended |= other.tangents_blended;
    }
}

impl WorldRenderer {
    /// The pipelines that are not compiled yet of what live frames draw with, the dearest
    /// first: without a `world` what every frame needs, whatever it shows; with one also what
    /// the scene as it was built needs, and what the world can come to need. The model files
    /// count that were handed over so far ([`WorldRenderer::provide_asset`]: those of the
    /// prefabs, placed or not, among them), so ask again when more came or the scene was built.
    pub fn pipelines_ahead(&mut self, world: Option<&World>) -> Vec<PipelineJob> {
        let what = match world {
            None => vc::Ahead::AnyScene,
            Some(world) => vc::Ahead::WithMore(self.needs_of(world)),
        };
        jobs(self.renderer.pipelines_ahead(what))
    }

    /// How many times a file was handed over that the renderer did not have: what
    /// [`WorldRenderer::pipelines_ahead`] lists changes no more often, but for the scene and
    /// the quality.
    pub fn assets_revision(&self) -> u64 {
        self.assets_revision
    }

    /// What `world` can come to need. Particles, rain and blended quads (dust, marks, a
    /// flash) are any world's: an effect, the weather or a game master brings them.
    fn needs_of(&self, world: &World) -> vc::SceneNeeds {
        let files = self.file_needs;
        let water =
            |components: &[Component]| components.iter().any(|c| matches!(c, Component::Water(_)));
        vc::SceneNeeds {
            skinned: files.skinned,
            skinned_blended: files.skinned_blended,
            tangents: files.tangents,
            tangents_blended: files.tangents_blended,
            glass: files.glass,
            water: world.entities().any(|e| water(&e.components))
                || world.prefabs.iter().any(|p| water(&p.components)),
            particles: true,
            rain: true,
            impostors: false,
        }
    }

    /// Whether live frames leave out the smoke, the rain and the other particles whose
    /// pipeline is not compiled, instead of coming late for it. What stands in the world (a
    /// character, a vehicle, a wall, the ground, water) is never left out: a player must not
    /// be hit by what the picture does not show, so its frame compiles what it needs. Both are
    /// said of ([`WorldRenderer::take_pipelines_waited_for`]) and neither happens once the list
    /// of the world is compiled ([`WorldRenderer::pipelines_ahead`]). Off unless a host turns it
    /// on, and pictures ([`WorldRenderer::render`]) are always whole.
    pub fn set_leave_out_uncompiled(&mut self, on: bool) {
        self.renderer.set_leave_out_uncompiled(on);
    }

    /// The pipelines live frames needed and found not compiled since this was last asked:
    /// those a frame came late for and those of the particles it left out.
    pub fn take_pipelines_waited_for(&mut self) -> Vec<PipelineJob> {
        jobs(self.renderer.take_pipelines_waited_for())
    }
}

fn jobs(list: Vec<vc::PipelineJob>) -> Vec<PipelineJob> {
    list.into_iter().map(PipelineJob).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glb(json: &str) -> Vec<u8> {
        let mut out = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json.as_bytes());
        out
    }

    #[test]
    fn a_model_file_says_what_it_can_bring() {
        let soldier = glb(r#"{"skins":[{}],"meshes":[{"attributes":{"TANGENT":1}}]}"#);
        let needs = FileNeeds::of("a/Soldier.GLB", &soldier);
        assert!(needs.skinned && needs.tangents);
        assert!(!needs.glass && !needs.skinned_blended && !needs.tangents_blended);
        let car = br#"{"materials":[{"name":"Window Glass","alphaMode":"BLEND"}]}"#;
        let needs = FileNeeds::of("car.gltf", car);
        assert!(needs.glass && !needs.skinned && !needs.skinned_blended);
        assert_eq!(FileNeeds::of("notes.txt", car), FileNeeds::default());
        // A broken file asks for nothing and does not end the program.
        for broken in [&b""[..], &soldier[..14], &soldier[..30]] {
            assert_eq!(FileNeeds::of("x.glb", broken), FileNeeds::default());
        }
        let mut lies = soldier.clone();
        lies[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(FileNeeds::of("x.glb", &lies), FileNeeds::default());
    }
}
