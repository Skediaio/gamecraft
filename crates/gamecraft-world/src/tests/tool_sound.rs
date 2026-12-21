//! The sound of tools and actuators (`docs/design/sound.md`, *Tools and actuators*): the
//! `sound` block of a tool written after the tool and read back, every field checked by
//! name; the `actuator_sound` component read and written like every component, checked by
//! name, and only on an entity whose joint has an actuator.

use crate::joint::{Revolute, RotaryActuator};
use crate::limits::{ACTUATOR_FADE_MAX_S, CUT_FULL_MAX_M3S, CUT_LOOPS_MAX, LEVEL_MAX_DB};
use crate::{
    ActuatorSound, Body, Component, CutLoop, EntityDraft, EntityId, Joint, JointKind, Shape,
    SoundSample, StrainLayer, Tool, ToolSound, World,
};

const EDGE: [[f64; 3]; 2] = [[-0.6, 0.0, 0.6], [0.6, 0.0, 0.6]];

fn shape() -> Component {
    Component::Shape(Shape::default())
}

fn body() -> Component {
    Component::Body(Body::default())
}

/// The world the tool `tool` makes: valid or not.
fn check(tool: Tool) -> Result<World, crate::WorldError> {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Bucket".into(),
        position: [0.0; 3],
        components: vec![shape(), body(), Component::Tool(tool)],
        ..EntityDraft::default()
    })?;
    Ok(w)
}

fn sound_with_cut(cut: Vec<CutLoop>) -> ToolSound {
    ToolSound {
        cut,
        ..ToolSound::default()
    }
}

fn cut(file: &str, soil: Option<&str>) -> CutLoop {
    CutLoop {
        file: file.into(),
        soil: soil.map(str::to_owned),
        full_m3s: None,
        level_db: None,
        bus: None,
    }
}

fn sample(file: &str) -> SoundSample {
    SoundSample {
        file: file.into(),
        level_db: None,
        bus: None,
    }
}

/// A world with a crate that is a body and a frame that is a body.
fn two_bodies() -> (World, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    let arm = w
        .add_entity(EntityDraft {
            name: "Arm".into(),
            position: [1.0, 0.0, 0.0],
            components: vec![shape(), body()],
            ..EntityDraft::default()
        })
        .unwrap();
    let frame = w
        .add_entity(EntityDraft {
            name: "Frame".into(),
            position: [2.0, 0.0, 0.0],
            components: vec![shape(), body()],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, arm, frame)
}

/// A hinge to `other`, a quarter turn, with or without an actuator.
fn hinge(other: Option<EntityId>, actuator: Option<RotaryActuator>) -> Joint {
    Joint {
        other,
        ..Joint::to_world(JointKind::Revolute(Revolute {
            axis: [0.0, 1.0, 0.0],
            limits_deg: Some([0.0, 90.0]),
            motor: None,
            actuator,
        }))
    }
}

/// A hinge to `other` that turns by an actuator.
fn driven_hinge(other: Option<EntityId>) -> Joint {
    hinge(
        other,
        Some(RotaryActuator {
            speed_dps: 30.0,
            max_torque_nm: 6000.0,
            accel_dps2: None,
        }),
    )
}

/// A hinge to `other` that is moved by nothing of its own.
fn free_hinge(other: Option<EntityId>) -> Joint {
    hinge(other, None)
}

fn hydraulics() -> Component {
    Component::ActuatorSound(ActuatorSound {
        flow: Some(sample("assets/sounds/excavator/hydraulics.wav")),
        strain: None,
        end_stop: None,
        fade_s: None,
    })
}

#[test]
fn a_tool_sound_is_written_after_the_tool_and_read_back() {
    // A tool without a sound writes none.
    assert_eq!(
        serde_json::to_string(&Component::Tool(Tool::bucket(EDGE))).unwrap(),
        r#"{"type":"tool","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]]}"#
    );
    // What is given is written after the tool's own fields, in a stable order: a sample's
    // level and bus only when given.
    let given = Tool {
        sound: Some(ToolSound {
            cut: vec![cut("assets/sounds/excavator/cut_sand.wav", Some("sand"))],
            dump: Some(SoundSample {
                file: "assets/sounds/excavator/dump.wav".into(),
                level_db: Some(100.0),
                bus: Some("vehicle".into()),
            }),
            spill: Some(sample("assets/sounds/excavator/spill.ogg")),
            scrape: None,
        }),
        ..Tool::bucket(EDGE)
    };
    assert_eq!(
        serde_json::to_string(&Component::Tool(given.clone())).unwrap(),
        r#"{"type":"tool","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]],"sound":{"cut":[{"file":"assets/sounds/excavator/cut_sand.wav","soil":"sand"}],"dump":{"file":"assets/sounds/excavator/dump.wav","level_db":100.0,"bus":"vehicle"},"spill":{"file":"assets/sounds/excavator/spill.ogg"}}}"#
    );
    // Read back, the same.
    let read: Component =
        serde_json::from_str(&serde_json::to_string(&Component::Tool(given.clone())).unwrap())
            .unwrap();
    let Component::Tool(read) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(read, given);
    // An empty block is a tool that does not sound, and is kept as given.
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "sound": {}}"#,
    )
    .unwrap();
    let Component::Tool(read) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(read.sound, Some(ToolSound::default()));
    // A field that is not one is refused, and names its block.
    let e = serde_json::from_str::<Component>(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "sound": {"cutting": true}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `cutting`"), "{e}");
    let e = serde_json::from_str::<Component>(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "sound": {"cut": [{"file": "a.wav", "volume": 1}]}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `volume`"), "{e}");
}

#[test]
fn a_tool_sound_is_checked_field_by_field() {
    // A sound that is whole.
    check(Tool {
        sound: Some(ToolSound {
            cut: vec![
                cut("assets/sounds/excavator/cut_sand.wav", Some("sand")),
                cut("assets/sounds/excavator/cut.wav", None),
            ],
            dump: Some(sample("assets/sounds/excavator/dump.wav")),
            spill: Some(sample("assets/sounds/excavator/spill.ogg")),
            scrape: Some(sample("assets/sounds/excavator/scrape.wav")),
        }),
        ..Tool::bucket(EDGE)
    })
    .unwrap();
    check(Tool {
        sound: Some(ToolSound::default()),
        ..Tool::blade(EDGE)
    })
    .unwrap();
    // Too many cut loops.
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![
            cut(
                "assets/sounds/excavator/cut.wav",
                None
            );
            CUT_LOOPS_MAX + 1
        ])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tool.sound.cut") && e.contains(&format!("{CUT_LOOPS_MAX}")),
        "{e}"
    );
    // Each field of a cut loop, by name: the loop's place in the list is in the name.
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![cut(
            "assets/sounds/excavator/cut.mp3",
            None,
        )])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(e.contains("tool.sound.cut[0].file"), "{e}");
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![
            cut("assets/sounds/excavator/cut_sand.wav", Some("sand")),
            CutLoop {
                soil: Some("wet sand!".into()),
                ..cut("assets/sounds/excavator/cut_clay.wav", Some("clay"))
            },
        ])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(e.contains("tool.sound.cut[1].soil"), "{e}");
    // A soil gets one loop.
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![
            cut("assets/sounds/excavator/cut_a.wav", Some("sand")),
            cut("assets/sounds/excavator/cut_b.wav", Some("sand")),
        ])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tool.sound.cut[1].soil") && e.contains("\"sand\""),
        "{e}"
    );
    // And at most one loop names no soil.
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![
            cut("assets/sounds/excavator/cut_a.wav", None),
            cut("assets/sounds/excavator/cut_b.wav", None),
        ])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(e.contains("tool.sound.cut[1].soil"), "{e}");
    // The volume a loop is whole at: above 0, at most the largest, finite.
    for full_m3s in [0.0, -1.0, CUT_FULL_MAX_M3S * 2.0, f64::INFINITY, f64::NAN] {
        let e = check(Tool {
            sound: Some(sound_with_cut(vec![CutLoop {
                full_m3s: Some(full_m3s),
                ..cut("assets/sounds/excavator/cut.wav", None)
            }])),
            ..Tool::bucket(EDGE)
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains("tool.sound.cut[0].full_m3s"), "{full_m3s}: {e}");
    }
    // The level and the bus.
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![CutLoop {
            level_db: Some(LEVEL_MAX_DB + 1.0),
            ..cut("assets/sounds/excavator/cut.wav", None)
        }])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tool.sound.cut[0].level_db") && e.contains(&format!("{LEVEL_MAX_DB}")),
        "{e}"
    );
    let e = check(Tool {
        sound: Some(sound_with_cut(vec![CutLoop {
            bus: Some("not a bus".into()),
            ..cut("assets/sounds/excavator/cut.wav", None)
        }])),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err()
    .to_string();
    assert!(e.contains("tool.sound.cut[0].bus"), "{e}");
    // Each one-shot: its file, its level and its bus.
    for name in ["dump", "spill", "scrape"] {
        let with = |sample: SoundSample| ToolSound {
            dump: (name == "dump").then(|| sample.clone()),
            spill: (name == "spill").then(|| sample.clone()),
            scrape: (name == "scrape").then(|| sample.clone()),
            cut: Vec::new(),
        };
        let e = check(Tool {
            sound: Some(with(SoundSample {
                file: "sounds/dump.wav".into(),
                level_db: None,
                bus: None,
            })),
            ..Tool::bucket(EDGE)
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains(&format!("tool.sound.{name}.file")), "{e}");
        let e = check(Tool {
            sound: Some(with(SoundSample {
                file: "assets/sounds/excavator/dump.wav".into(),
                level_db: Some(-1.0),
                bus: None,
            })),
            ..Tool::bucket(EDGE)
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains(&format!("tool.sound.{name}.level_db")), "{e}");
        let e = check(Tool {
            sound: Some(with(SoundSample {
                file: "assets/sounds/excavator/dump.wav".into(),
                level_db: None,
                bus: Some("no bus".into()),
            })),
            ..Tool::bucket(EDGE)
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains(&format!("tool.sound.{name}.bus")), "{e}");
    }
    // Outside a world the block checks the same: the tool commands give the same sentences.
    let e = ToolSound::check(&sound_with_cut(vec![cut("nope", None)]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("tool.sound.cut[0].file"), "{e}");
}

#[test]
fn an_actuator_sound_is_read_and_written_like_every_component() {
    assert_eq!(hydraulics().kind(), "actuator_sound");
    assert!(Component::KINDS.contains(&"actuator_sound"));
    // Only what is given is written; the flow loop is `loop` in JSON.
    let json = serde_json::to_string(&hydraulics()).unwrap();
    assert_eq!(
        json,
        r#"{"type":"actuator_sound","loop":{"file":"assets/sounds/excavator/hydraulics.wav"}}"#
    );
    let given = ActuatorSound {
        flow: Some(SoundSample {
            file: "assets/sounds/excavator/hydraulics.wav".into(),
            level_db: Some(90.0),
            bus: Some("vehicle".into()),
        }),
        strain: Some(StrainLayer {
            file: "assets/sounds/excavator/strain.wav".into(),
            level_db: None,
            from: Some(0.6),
            bus: None,
        }),
        end_stop: Some(sample("assets/sounds/excavator/clunk.ogg")),
        fade_s: Some(0.5),
    };
    assert_eq!(
        serde_json::to_string(&Component::ActuatorSound(given.clone())).unwrap(),
        r#"{"type":"actuator_sound","loop":{"file":"assets/sounds/excavator/hydraulics.wav","level_db":90.0,"bus":"vehicle"},"strain":{"file":"assets/sounds/excavator/strain.wav","from":0.6},"end_stop":{"file":"assets/sounds/excavator/clunk.ogg"},"fade_s":0.5}"#
    );
    let read: Component =
        serde_json::from_str(&serde_json::to_string(&Component::ActuatorSound(given)).unwrap())
            .unwrap();
    let Component::ActuatorSound(read) = read else {
        panic!("an actuator's sound reads back as one");
    };
    assert_eq!(read.fade_or_default(), 0.5);
    assert_eq!(read.strain.as_ref().unwrap().from_or_default(), 0.6);
    // A field that is not one is refused.
    let e = serde_json::from_str::<Component>(
        r#"{"type": "actuator_sound", "flow": {"file": "a.wav"}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `flow`"), "{e}");
    let e = serde_json::from_str::<Component>(
        r#"{"type": "actuator_sound", "strain": {"file": "a.wav", "until": 1}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `until`"), "{e}");
}

#[test]
fn an_actuator_sound_is_checked_field_by_field() {
    // It names at least one sound.
    let e = Component::ActuatorSound(ActuatorSound {
        fade_s: Some(0.2),
        ..ActuatorSound::default()
    })
    .validate(crate::error::Ctx::WORLD)
    .unwrap_err()
    .to_string();
    assert!(e.contains("actuator_sound") && e.contains("`loop`"), "{e}");
    // The flow loop, the strain layer and the end stop: file, level and bus by name.
    let with = |sound: ActuatorSound| {
        Component::ActuatorSound(sound)
            .validate(crate::error::Ctx::WORLD)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    for at in ["loop", "end_stop"] {
        let part = |sample: SoundSample| ActuatorSound {
            flow: (at == "loop").then(|| sample.clone()),
            end_stop: (at == "end_stop").then(|| sample.clone()),
            ..ActuatorSound::default()
        };
        let e = with(part(SoundSample {
            file: "hydraulics.mp3".into(),
            level_db: None,
            bus: None,
        }))
        .unwrap_err();
        assert!(e.contains(&format!("actuator_sound.{at}.file")), "{e}");
        let e = with(part(SoundSample {
            file: "assets/sounds/excavator/a.wav".into(),
            level_db: Some(1.0e9),
            bus: None,
        }))
        .unwrap_err();
        assert!(e.contains(&format!("actuator_sound.{at}.level_db")), "{e}");
        let e = with(part(SoundSample {
            file: "assets/sounds/excavator/a.wav".into(),
            level_db: None,
            bus: Some("?".into()),
        }))
        .unwrap_err();
        assert!(e.contains(&format!("actuator_sound.{at}.bus")), "{e}");
    }
    let strain = |layer: StrainLayer| ActuatorSound {
        strain: Some(layer),
        ..ActuatorSound::default()
    };
    let e = with(strain(StrainLayer {
        file: "a.wav".into(),
        level_db: None,
        from: None,
        bus: None,
    }))
    .unwrap_err();
    assert!(e.contains("actuator_sound.strain.file"), "{e}");
    for from in [-0.1, 1.1, f64::NAN] {
        let e = with(strain(StrainLayer {
            file: "assets/sounds/excavator/strain.wav".into(),
            level_db: None,
            from: Some(from),
            bus: None,
        }))
        .unwrap_err();
        assert!(e.contains("actuator_sound.strain.from"), "{from}: {e}");
    }
    for fade_s in [-1.0, ACTUATOR_FADE_MAX_S + 1.0, f64::INFINITY] {
        let e = with(ActuatorSound {
            fade_s: Some(fade_s),
            ..ActuatorSound {
                flow: Some(sample("assets/sounds/excavator/hydraulics.wav")),
                ..ActuatorSound::default()
            }
        })
        .unwrap_err();
        assert!(e.contains("actuator_sound.fade_s"), "{fade_s}: {e}");
    }
    // Outside a world too: the joint commands give the same sentences.
    let e = ActuatorSound::check(&ActuatorSound::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("actuator_sound"), "{e}");
}

#[test]
fn an_actuator_sound_needs_an_actuator_on_the_entity_s_joint() {
    // Without a joint, or with one that has no actuator, it is refused by name.
    let (mut w, arm, frame) = two_bodies();
    w.entity_mut(arm).unwrap().set_component(hydraulics());
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("components.actuator_sound") && e.contains("`actuator`"),
        "{e}"
    );
    w.entity_mut(arm)
        .unwrap()
        .set_component(Component::Joint(free_hinge(Some(frame))));
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("components.actuator_sound"), "{e}");
    // With an actuator it stands, and it comes off with its joint.
    w.entity_mut(arm)
        .unwrap()
        .set_component(Component::Joint(driven_hinge(Some(frame))));
    w.validate().unwrap();
    assert!(w.entity(arm).unwrap().actuator_sound().is_some());
    w.remove_entity(frame);
    assert!(w.entity(arm).unwrap().joint().is_none());
    assert!(w.entity(arm).unwrap().actuator_sound().is_none());
    w.validate().unwrap();
    // An entity added with a sound and a driven joint is valid from the start.
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Arm".into(),
        position: [0.0; 3],
        components: vec![
            shape(),
            body(),
            Component::Joint(driven_hinge(None)),
            hydraulics(),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w.validate().unwrap();
}
