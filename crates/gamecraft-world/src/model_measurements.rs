//! What a host measured of model assets, as one value and as a file ([`ModelMeasurements`]):
//! an exported game carries it for the models it names only while it is played, so that a page
//! in a browser, which fetches such a model late, collides with it from its first tick as a
//! native host does (`docs/design/projects.md`, *Named only in play*).
//!
//! The file is derived data, compact and binary (postcard, as a cooked world is); every number
//! comes back to the bit, since a simulation is hashed over what follows from them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    HeldModels, ModelBounds, ModelBox, ModelClips, ModelCollider, ModelHulls, ModelMeshes, Nodes,
    Socket, World, WorldError,
};

/// The version of the file; one of another version is not read.
pub const MEASURED_FORMAT: u32 = 2;

/// The name of the file beside an exported world.
pub const MEASURED_FILE: &str = "measured.bin";

/// The first bytes of the file.
const MAGIC: [u8; 8] = *b"GCMODELS";

/// What a host measured of model assets, each by asset path: what the setters of a [`World`]
/// take ([`World::set_model_bounds`] and those beside it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelMeasurements {
    /// The bounding boxes.
    pub bounds: BTreeMap<String, ModelBounds>,
    /// The parts of the `mesh` collider.
    pub parts: BTreeMap<String, Vec<ModelBox>>,
    /// What each of those parts is made of, in their order.
    pub materials: BTreeMap<String, Vec<Option<String>>>,
    /// The hulls of the `convex` collider.
    pub hulls: BTreeMap<String, ModelHulls>,
    /// The triangles of the `trimesh` collider.
    pub meshes: BTreeMap<String, ModelMeshes>,
    /// The collider of a model that says `auto`, for the files that say one.
    #[serde(with = "as_json")]
    pub defaults: BTreeMap<String, ModelCollider>,
    /// The sockets attachments mount on.
    pub sockets: BTreeMap<String, BTreeMap<String, Socket>>,
    /// The holds and the lenses.
    pub held: HeldModels,
    /// The named nodes.
    pub nodes: Nodes,
    /// The clips.
    pub clips: ModelClips,
}

impl ModelMeasurements {
    /// Adds those of `other`, whose models stand in for the same ones here.
    pub fn extend(&mut self, other: ModelMeasurements) {
        self.bounds.extend(other.bounds);
        self.parts.extend(other.parts);
        self.materials.extend(other.materials);
        self.hulls.extend(other.hulls);
        self.meshes.extend(other.meshes);
        self.defaults.extend(other.defaults);
        self.sockets.extend(other.sockets);
        self.held.extend(other.held);
        self.nodes.extend(other.nodes);
        self.clips.extend(other.clips);
    }

    /// Hands them to `world`, whose setters leave out what is not valid.
    pub fn give(self, world: &mut World) {
        world.set_model_bounds(self.bounds);
        world.set_model_parts(self.parts, self.materials);
        world.set_model_hulls(self.hulls);
        world.set_model_meshes(self.meshes);
        world.set_model_defaults(self.defaults);
        world.set_model_sockets(self.sockets);
        world.set_model_holds(self.held);
        world.set_model_nodes(self.nodes);
        world.set_model_clips(self.clips);
    }

    /// The bytes of the file that holds them.
    pub fn to_bytes(&self) -> Result<Vec<u8>, WorldError> {
        postcard::to_allocvec(&(MAGIC, MEASURED_FORMAT, self)).map_err(|e| wrong(e.to_string()))
    }

    /// Reads them from `bytes`; a file of another format or a damaged one is an error.
    pub fn from_bytes(bytes: &[u8]) -> Result<ModelMeasurements, WorldError> {
        let not_read = |e: postcard::Error| wrong(format!("not readable: {e}"));
        let ((magic, format), rest): (([u8; 8], u32), &[u8]) =
            postcard::take_from_bytes(bytes).map_err(not_read)?;
        if magic != MAGIC || format != MEASURED_FORMAT {
            return Err(wrong(format!(
                "of another format (version {format}, this engine reads {MEASURED_FORMAT})"
            )));
        }
        postcard::from_bytes(rest).map_err(not_read)
    }
}

fn wrong(message: String) -> WorldError {
    WorldError::ModelMeasurements { message }
}

/// The colliders as the JSON a component has them in: that form says which it is by the kind
/// of its value, which a format that does not describe itself cannot read.
mod as_json {
    use super::{BTreeMap, ModelCollider};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};

    pub fn serialize<S: Serializer>(
        colliders: &BTreeMap<String, ModelCollider>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let texts: Result<BTreeMap<&String, String>, _> = colliders
            .iter()
            .map(|(asset, collider)| Ok((asset, serde_json::to_string(collider)?)))
            .collect();
        let texts = texts.map_err(|e: serde_json::Error| ser::Error::custom(e))?;
        texts.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, ModelCollider>, D::Error> {
        BTreeMap::<String, String>::deserialize(deserializer)?
            .into_iter()
            .map(|(asset, text)| {
                let collider = serde_json::from_str(&text).map_err(de::Error::custom)?;
                Ok((asset, collider))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalFrame, ModelClip, NodePart};

    fn some() -> ModelMeasurements {
        let asset = || "models/a.glb".to_string();
        // A third and a tenth have no short binary form: they must come back to the bit.
        let (third, tenth) = (1.0 / 3.0, 0.1);
        let cube = ModelBox {
            center: [third, tenth, -0.0],
            half: [tenth; 3],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        let socket = Socket {
            position: [third; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            joint: None,
            local: LocalFrame::IDENTITY,
            hides: vec!["cap".into()],
            covers: Vec::new(),
        };
        let node = NodePart {
            position: [third; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            bounds: None,
        };
        let clip = ModelClip {
            name: "wave".into(),
            duration_s: tenth,
            loops: true,
            fall: None,
        };
        let bounds = ModelBounds {
            min: [-third; 3],
            max: [tenth; 3],
        };
        let convex = ModelCollider::Convex {
            from: Some("hull".into()),
        };
        ModelMeasurements {
            bounds: [(asset(), bounds)].into(),
            parts: [(asset(), vec![cube])].into(),
            materials: [(asset(), vec![Some("steel".into())])].into(),
            defaults: [
                (asset(), convex),
                ("models/b.glb".into(), ModelCollider::Mesh),
            ]
            .into(),
            sockets: [(asset(), [("rail".to_string(), socket)].into())].into(),
            nodes: [(asset(), [("body".to_string(), node)].into())].into(),
            clips: [(asset(), vec![clip])].into(),
            ..ModelMeasurements::default()
        }
    }

    #[test]
    fn the_file_gives_back_to_the_bit_what_was_measured() {
        let bytes = some().to_bytes().unwrap();
        let read = ModelMeasurements::from_bytes(&bytes).unwrap();
        assert_eq!(read, some());
        assert_eq!(read.to_bytes().unwrap(), bytes);
        let mut world = World::new("w", 1);
        read.give(&mut world);
        assert!(world.model_bounds("models/a.glb").is_some());
    }

    #[test]
    fn a_damaged_file_is_an_error_and_never_a_panic() {
        let bytes = some().to_bytes().unwrap();
        for cut in 0..bytes.len() {
            assert!(
                ModelMeasurements::from_bytes(&bytes[..cut]).is_err(),
                "{cut}"
            );
        }
        for at in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[at] ^= 0xff;
            let _ = ModelMeasurements::from_bytes(&damaged);
        }
        let mut newer = bytes;
        // A version this engine does not read: the one after its own (the number is a varint
        // of one byte for every version a file will have).
        let version = MEASURED_FORMAT + 1;
        newer[8] = u8::try_from(version).unwrap();
        let error = ModelMeasurements::from_bytes(&newer).unwrap_err();
        assert!(
            error.to_string().contains(&format!("version {version}")),
            "{error}"
        );
    }
}
