//! Pictures for the host: `gamecraft-render` on a headless device made at the first picture
//! and kept for the next ones.

use gamecraft_automation::{
    CameraRequest, MapRequest, Pictures, PoseAnswer, PoseRequest, RenderRequest, Rendered,
    SocketFrame,
};
use gamecraft_project::streaming::{StreamingReport, StreamingSettings};
use gamecraft_render::foot_ik::{ElbowGround, FootGround, under_elbow, under_feet};
use gamecraft_render::frame_profile::{self, Drawn, FrameProfile, Totals};
use gamecraft_render::held::Held;
use gamecraft_render::map::{CompassOnSheet, MapFrame, MapView, Protractor};
use gamecraft_render::obstruct::{self, Ahead};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{
    Camera, CameraView, FarLevelFiles, PictureRequest, RenderError, ShadowFilter, WorldRenderer,
    encode_png, headless_gpu,
};
use gamecraft_sim::collisions_pass_over;
use gamecraft_sim::ray;
use gamecraft_world::layers::LayerTable;
use gamecraft_world::{CameraMode, EntityId, HeightField, World};
use glam::{DVec3, Mat4};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The host's [`Pictures`]. Without an adapter every picture is an error that says so.
#[derive(Default)]
pub struct GpuPictures {
    gpu: Option<Result<Gpu, String>>,
    /// Asset files handed over before the device was opened, for the renderer it gets.
    pending: Vec<(String, Vec<u8>)>,
    /// Where the host keeps the cooked far levels of the open project, and whether it may
    /// write there; given to the renderer when it changes.
    far_cache: Option<(PathBuf, bool)>,
    /// The fonts of the interface the host named, given to the renderer at the next picture.
    fonts: Option<(Option<String>, Option<String>)>,
}

/// The cooked far levels of the open project as the command line keeps them: the folder the
/// host named (`gamecraft_automation::far_cache::cache_dir`), its files read and written whole.
struct FarLevelFolder {
    cache: PathBuf,
    writable: bool,
}

impl FarLevelFiles for FarLevelFolder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        gamecraft_automation::far_cache::load(&self.cache, name)
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        if let Err(e) = gamecraft_automation::far_cache::store(&self.cache, name, bytes) {
            crate::say!("GameCraft: a cooked far level was not kept: {e}");
        }
    }

    fn writable(&self) -> bool {
        self.writable
    }
}

/// The lamps and the look the renderer was last given (`RenderRequest`): the lamps the running
/// simulation switched against the document's word, by entity, and where the character seen
/// through looks.
type Lamps = (BTreeMap<EntityId, bool>, Option<(EntityId, [f64; 3])>);

struct Gpu {
    renderer: WorldRenderer,
    /// The `view_revision` the renderer's scene was last synced to.
    synced: Option<u64>,
    /// The folder of cooked far levels the renderer was last given.
    far_cache: Option<(PathBuf, bool)>,
    /// The character the last picture's camera followed.
    followed: Option<EntityId>,
    /// The character the last picture left out (followed in first person).
    hidden: Option<EntityId>,
    /// Asset files were handed over since the last sync (a model rewritten in place by
    /// `asset.reimport`): the scene is checked against them before the next picture, whatever
    /// the world's revision.
    assets_given: bool,
    /// The lamps and the look the renderer was last given (`RenderRequest`).
    lamps: Lamps,
    /// What the pictures of a world cost and did, each a frame, for `view.stats` of a host
    /// without a window ([`Pictures::stats`]), with the size of the last one.
    profile: FrameProfile,
    size: (u32, u32),
}

fn open_gpu() -> Result<Gpu, String> {
    // The command line only makes pictures and poses: its renderer is made for stills, with
    // the pictures' pipelines compiled once (2026-12-07; a window's renderer compiles the
    // live view's set first and the pictures' at its first picture).
    match headless_gpu() {
        Ok((device, queue)) => Ok(Gpu {
            renderer: WorldRenderer::new_for_stills(device, queue),
            synced: None,
            far_cache: None,
            followed: None,
            hidden: None,
            assets_given: false,
            lamps: (BTreeMap::new(), None),
            profile: FrameProfile::new(),
            size: (0, 0),
        }),
        Err(RenderError::NoGpu(why)) => Err(format!(
            "no GPU was found ({why}); pictures need a GPU adapter or a software Vulkan \
             adapter (mesa-vulkan-drivers), everything else works without one"
        )),
        Err(other) => Err(other.to_string()),
    }
}

impl GpuPictures {
    /// What a picture of `world` needs before it is drawn, and with `draw` the picture
    /// itself; without it the clock and the pose of a picture at `request`'s time, drawing
    /// nothing (`WorldRenderer::advance`). `None` when nothing was drawn.
    fn scene(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
        draw: bool,
    ) -> Result<Option<Rendered>, String> {
        let gpu = match self.gpu.get_or_insert_with(open_gpu) {
            Ok(gpu) => gpu,
            Err(why) => return Err(why.clone()),
        };
        // The picture is a frame of this host (`view.stats`): its first stage starts here.
        let frame_clock = std::time::Instant::now();
        let ms = |clock: std::time::Instant| clock.elapsed().as_secs_f64() * 1000.0;
        *gpu.profile.stages() = Default::default();
        for (path, bytes) in self.pending.drain(..) {
            gpu.renderer.provide_asset(&path, bytes);
        }
        // The fonts of the interface the host named, after the files: the renderer installs
        // what arrived and says what did not.
        if let Some((body, title)) = self.fonts.take() {
            gpu.renderer.set_fonts(body.as_deref(), title.as_deref());
        }
        // Another project, or the first picture of one: its folder of cooked far levels.
        if gpu.far_cache != self.far_cache {
            gpu.far_cache = self.far_cache.clone();
            let files = gpu.far_cache.as_ref().map(|(cache, writable)| {
                Box::new(FarLevelFolder {
                    cache: cache.clone(),
                    writable: *writable,
                }) as Box<dyn FarLevelFiles>
            });
            gpu.renderer.set_far_level_cache(files);
        }
        // Files handed over since the last sync are part of the scene from this picture on,
        // even when the world did not change.
        let assets_changed = std::mem::take(&mut gpu.assets_given);
        let aspect = f64::from(request.width) / f64::from(request.height);
        let camera = camera_for(world, heights, &request.camera, aspect)?;
        let mut view = match &request.camera {
            CameraRequest::Configured { settings, .. } => {
                CameraView::resolve(settings, world, camera).map_err(|why| why.to_string())?
            }
            _ => CameraView::from(camera),
        };
        // Through the eyes of a body that lies, the picture rolls with it
        // (`docs/design/death.md`, *The picture*).
        view = view.rolled(roll_of(&request.camera));
        let camera = view.camera;
        // A camera that follows a character: its model is never culled by distance, which
        // is a change of the scene, not of the world. In its eyes, its own body is left out
        // (the host says which character, by the rule the window follows too).
        let followed = request.camera.followed().map(|(entity, _)| entity);
        let refollowed = gpu.followed != followed;
        gpu.followed = followed;
        gpu.renderer.set_followed_character(followed);
        gpu.renderer.set_hands(
            request
                .hands
                .iter()
                .map(|(&id, hands)| {
                    (
                        id,
                        gamecraft_render::held::Hands {
                            active: hands.active,
                            switching: hands.switching.map(|(from, to, progress)| {
                                gamecraft_render::held::Switch { from, to, progress }
                            }),
                        },
                    )
                })
                .collect(),
        );
        // What the simulation has of the vehicles' wheels: where each is drawn, steered and
        // spun (the window hands the same over every frame).
        gpu.renderer.set_wheels(
            request
                .wheels
                .iter()
                .map(|(id, wheels)| {
                    (
                        *id,
                        wheels.iter().map(gamecraft_render::WheelPose::of).collect(),
                    )
                })
                .collect(),
        );
        // ... and of the vehicles' ring mounts: where each ring and cradle stand.
        gpu.renderer.set_mounts(
            request
                .mounts
                .iter()
                .map(|(id, mounts)| {
                    (
                        *id,
                        mounts.iter().map(gamecraft_render::MountPose::of).collect(),
                    )
                })
                .collect(),
        );
        // The ruts the wheels of the run left in soft ground, as the layer stands at the
        // picture's tick.
        gpu.renderer
            .set_ruts(request.ruts.as_ref().map(|ruts| (ruts, request.tick)));
        // The water on the ground and the soaked ground under it, as the layer stands at the
        // picture's tick.
        gpu.renderer.set_runoff(request.runoff.clone());
        let rehidden = gpu.hidden != request.hidden;
        gpu.hidden = request.hidden;
        if rehidden {
            gpu.renderer.set_hidden_character(request.hidden);
        }
        // Through that character's eyes its weapon is held to the eye: aimed when its input
        // says so, resting at the height of its sight while its body lies (as the window
        // holds it: the request carries the share the simulation's posture gives), and the
        // view narrowed with it.
        let carried = request
            .hidden
            .and(followed)
            .and_then(|id| world.entity(id))
            .and_then(|entity| {
                let slot = request.hands.get(&entity.id).map(|hands| {
                    gamecraft_render::held::Hands {
                        active: hands.active,
                        switching: hands.switching.map(|(from, to, progress)| {
                            gamecraft_render::held::Switch { from, to, progress }
                        }),
                    }
                    .held()
                });
                gamecraft_render::held::carried_in(world, entity, slot)
            });
        let mut held = request.hidden.map(|_| {
            Held::settled(request.aiming)
                .lying(request.lying)
                .reloading(request.reload.map(|r| r.done))
                .down(request.down.map_or(gamecraft_render::hold::Down::UP, |d| {
                    gamecraft_render::hold::Down {
                        lowered: d.lowered as f32,
                        run: d.run as f32,
                    }
                }))
        });
        // While a simulation runs it is kept out of the solids in front of the eye and off the
        // ground, where the window's comes to rest (`gamecraft_render::obstruct::settled`): the
        // window's own ray, without the simulation's index, which finds the same.
        let mut held_info = None;
        if request.playing
            && let (Some(base), Some(carried), Some(id)) = (held, &carried, request.hidden)
        {
            let eye = DVec3::from_array(camera.position);
            let forward = DVec3::from_array(camera.target) - eye;
            let layers = LayerTable::of(world);
            let (kept, ahead) = obstruct::settled(
                eye,
                forward,
                base,
                carried,
                &obstruct::solid_cast(world, heights, None, &layers, id),
                &|x, z| heights.and_then(|h| h.height_at(x, z)),
            );
            held = Some(kept);
            held_info = held_answer(&kept, &ahead);
        }
        // A weapon that left the sights at a solid is not at the shoulder of the body either.
        let aim_let_go = request
            .hidden
            .filter(|_| request.aiming && held.is_some_and(|held| held.aim == 0.0));
        // What the simulation has of each character's body, for the renderer to pose a model
        // skinned on the canonical skeleton (the window hands the same over every frame).
        let motions: BTreeMap<EntityId, BodyMotion> = request
            .bodies
            .iter()
            .filter_map(|(id, state)| {
                let e = world.entity(*id)?;
                Some((
                    *id,
                    BodyMotion {
                        upright: state.upright as f32,
                        lean: state.lean as f32,
                        head_yaw_deg: state.head_yaw_deg as f32,
                        head_pitch_deg: state.head_pitch_deg as f32,
                        reach_m: state.reach_m as f32,
                        velocity: state.velocity_mps,
                        // From the ticks handed over below.
                        turn_rate_deg: 0.0,
                        grounded: state.grounded,
                        run: state.run,
                        aiming: state.aiming && aim_let_go != Some(*id),
                        seat: gamecraft_render::seated::Seat::leaning(state.seat.parts()),
                        swimming: state.swimming,
                        under_water: state.under_water,
                        // Down and alive, dead, or up again from lying: what the picture
                        // shows of it (`gamecraft_render::downpose`).
                        life: gamecraft_render::downpose::Life::of(
                            state.down_alive,
                            e.is_down(),
                            state.up_since_tick,
                        ),
                        carry: state.carry,
                        drag: state.drag,
                        dragged: state.dragged,
                        dragged_normal: state.dragged_normal,
                        place: state.place,
                        fall: state.fall.as_ref().map(|fallen| {
                            gamecraft_render::collapse_pose::Fall::of(fallen, e.rotation_y_deg)
                        }),
                    },
                ))
            })
            .collect();
        gpu.renderer.set_bodies(motions);
        // How each of them moved tick by tick: where it is in its stride follows from the
        // tick, whatever pictures were taken before.
        gpu.renderer.set_gaits(Some((
            request.tick as f64 * gamecraft_sim::DT,
            request.gaits.clone(),
        )));
        // The ground of the picture before is not this one's: the feet are looked for from the
        // pose on none, below.
        gpu.renderer.set_feet_ground(BTreeMap::new());
        gpu.renderer.set_elbow_ground(BTreeMap::new());
        // What the simulation has of the launchers' separable parts: held by state, loose in
        // the world, and the nodes of a weapon's model that are out.
        gpu.renderer.set_held_parts(
            request
                .parts
                .held
                .iter()
                .map(|(id, parts)| {
                    (
                        *id,
                        parts
                            .iter()
                            .map(|part| gamecraft_render::HeldPart {
                                node: part.node.clone(),
                                clip: part.clip.clone(),
                            })
                            .collect(),
                    )
                })
                .collect(),
        );
        gpu.renderer.set_loose_parts(
            request
                .parts
                .loose
                .iter()
                .map(|part| gamecraft_render::LoosePart {
                    asset: part.asset.clone(),
                    node: part.node.clone(),
                    position: part.position,
                    rotation: part.rotation,
                    thrown: Some(gamecraft_render::Thrown {
                        entity: part.entity,
                        id: part.id,
                        age_s: part.age_s,
                        socket: part.socket.clone(),
                        outlet: part.outlet,
                        outlet_rotation: part.outlet_rotation,
                    }),
                })
                .collect(),
        );
        gpu.renderer
            .set_out_nodes(request.parts.out.iter().cloned().collect());
        // The clips played by name: over the locomotion, on the joints of their layer.
        gpu.renderer.set_plays(
            request
                .plays
                .iter()
                .map(|(id, p)| {
                    (
                        *id,
                        gamecraft_render::plays::ClipPlay {
                            clip: p.clip.clone(),
                            time_s: p.time_s,
                            weight: p.weight,
                            looped: p.looped,
                            layer: gamecraft_render::plays::PlayLayer::of_name(&p.layer)
                                .unwrap_or(gamecraft_render::plays::PlayLayer::UpperBody),
                        },
                    )
                })
                .collect(),
        );
        // The weapons that are down: low against the chest, or low and across while it runs.
        gpu.renderer.set_down(
            request
                .downs
                .iter()
                .map(|(id, d)| {
                    (
                        *id,
                        gamecraft_render::hold::Down {
                            lowered: d.lowered as f32,
                            run: d.run as f32,
                        },
                    )
                })
                .collect(),
        );
        // The reloads under way: each weapon tilted, its support hand on the reload.
        gpu.renderer.set_reloads(
            request
                .reloads
                .iter()
                .map(|(id, r)| {
                    (
                        *id,
                        gamecraft_render::ReloadPose {
                            done: r.done,
                            empty: r.empty,
                            total_s: r.total_s,
                        },
                    )
                })
                .collect(),
        );
        // The streaks of the projectiles in flight, in the look of their rounds.
        gpu.renderer.set_effects(&gamecraft_render::Effects {
            tracers: request
                .tracers
                .iter()
                .map(|s| s.streak)
                .map(|s| gamecraft_render::Tracer {
                    from: s.from,
                    to: s.to,
                    age_s: s.age_s,
                    look: gamecraft_render::TracerLook::of_round(
                        s.color,
                        s.width_m,
                        s.brightness_cd,
                        s.min_width_px,
                    ),
                })
                .collect(),
            launches: request
                .tracers
                .iter()
                .enumerate()
                .filter_map(|(tracer, s)| {
                    Some(gamecraft_render::Launch {
                        tracer,
                        shooter: s.held_by?,
                        at: s.launch,
                    })
                })
                .collect(),
            own_tracers: Vec::new(),
            marks: request
                .marks
                .iter()
                .cloned()
                .map(gamecraft_render::marks::Mark::placed)
                .collect(),
        });
        // The particles of the effects on the clock of the picture, in the wind of the world:
        // the same runs at the same tick give the same particles, so two pictures of one tick
        // are the same picture.
        gpu.renderer.set_particles(
            &request.effects,
            request.time_s,
            request.wind.map(|c| c as f32),
        );
        gpu.renderer.set_held(held);
        let mut camera = match held {
            Some(held) => {
                // Aimed through a telescopic sight the lens magnifies the view
                // (`docs/design/held-weapon.md`, *Magnification*), and the eyepiece is drawn
                // over the picture when the eye is on its line.
                let lens = carried.as_ref().and_then(|carried| carried.lens.as_ref());
                let (hip, sight) = carried.as_ref().map_or_else(
                    || (Default::default(), Default::default()),
                    |carried| (carried.focus_hip, carried.focus_sight),
                );
                // ...and through what the mounts of the weapon declare (`aim_zoom`) the
                // picture that is left is magnified, met along the aim's way
                // (`docs/design/attachments.md`, *What an attachment changes about its weapon*).
                Camera {
                    fov_y_deg: gamecraft_render::held::fov_zoomed_deg(
                        gamecraft_render::held::fov_lens_deg(
                            camera.fov_y_deg,
                            held.aim,
                            request.focus,
                            hip,
                            sight,
                            lens,
                        ),
                        held.aim,
                        request.aim_zoom,
                    ),
                    ..camera
                }
            }
            None => camera,
        };
        // Raised into what the character carries: the first model mounted on its own model
        // when it declares a held view, the item the window raises with `raise_held`
        // ([`raised_view_of`], never a deeper mount's): the field of view narrowed, the
        // overlay and the compass face over the picture, the card settled on the character's
        // heading.
        let raised = request
            .held_view
            .then(|| {
                let entity = followed.and_then(|id| world.entity(id))?;
                let view = raised_view_of(world, entity)?;
                let values = gamecraft_render::held_view::Values::of_yaw(
                    entity.rotation_y_deg,
                    entity.position,
                );
                camera.fov_y_deg = gamecraft_render::held_view_fov_deg(camera.fov_y_deg, view, 1.0);
                Some(gamecraft_render::HeldViewFrame {
                    view: std::sync::Arc::new(view.clone()),
                    raise: 1.0,
                    card_deg: gamecraft_render::held_view::card_deg_of(values.heading_deg),
                    values,
                    place: gamecraft_render::Transform::window(
                        f64::from(request.width),
                        f64::from(request.height),
                    ),
                    overlay: true,
                })
            })
            .flatten();
        gpu.renderer.set_held_view(raised);
        // The map screen over the picture (`follow.map`): the sheet, how much of it is shown,
        // the notes and tools asked for, and the compass of what the named character carries
        // laid where asked, its card settled on the heading; the readouts in its font. The
        // renderer reads the sheet's image itself and says when it cannot.
        gpu.renderer
            .set_map(request.map.as_ref().and_then(|map| map_frame(map, world)));
        // The HUD over the picture (`view.render`'s `hud`): what the profile shows for the
        // followed character, drawn as the window draws it.
        gpu.renderer.set_debug_shapes(request.debug_shapes.clone());
        gpu.renderer.set_hud(
            request
                .hud
                .as_ref()
                .map(|hud| gamecraft_render::hud::HudFrame {
                    profile: hud.shown.profile.clone(),
                    shown: hud.shown.shown.clone(),
                }),
        );
        // The inventory screen over the picture (`view.render`'s `ui`): what the engine says it
        // shows, laid out by the pack's layout, drawn as the window draws it.
        gpu.renderer.set_inventory(request.ui.as_ref().map(|ui| {
            gamecraft_render::inventory::InventoryFrame {
                view: std::sync::Arc::new(ui.view.clone()),
                layout: ui.layout.clone(),
                pointer: None,
                dragging: None,
            }
        }));
        // The pause menu over the picture (`ui: "pause"`): what the host says it shows.
        // The interface's look and language: the player's settings and the engine's words in
        // the language in use (`docs/design/locale.md`).
        if let Some(look) = &request.look {
            gpu.renderer.set_ui(
                gamecraft_render::theme::Theme::new(look.settings.palette, look.settings.ui_scale),
                look.texts.clone(),
            );
        }
        gpu.renderer.set_menu(request.menu.as_ref().map(|menu| {
            gamecraft_render::menu::MenuFrame {
                view: std::sync::Arc::new(menu.view.clone()),
                pointer: None,
                look: gamecraft_render::menu::FrameLook {
                    pressed: menu.pressed.clone(),
                    notice: menu.notice,
                    ..Default::default()
                },
            }
        }));
        // The scene is built (or checked against the world) here: how long that took is said
        // with the picture, as the window says of its first frame.
        // The lamps the running world switched, and where the character seen through looks:
        // a light that changed is checked against the scene before the next picture, whatever
        // the world's revision.
        let lamps = gpu.lamps.0 != request.lamps || gpu.lamps.1 != request.lamp_look;
        if lamps {
            gpu.lamps = (request.lamps.clone(), request.lamp_look);
            gpu.renderer.set_lamps(&request.lamps);
            gpu.renderer.set_lamp_look(request.lamp_look);
        }
        // The surfaces the echoes of sounds showed, aged at the picture's tick. Their lights
        // are part of the scene from the next `sync`: every step grows the view revision, and
        // an echo is found, fades and goes with steps, so a picture never reuses a scene of
        // another tick.
        gpu.renderer
            .set_reveals(request.reveals.iter().copied(), request.tick);
        // What the launchers did in the steps, as the window hands them over from each step's
        // answer: the clips, the kicks and the flashes (`docs/design/animation.md`, *The
        // shot*). The same shot again changes nothing.
        for shot in &request.shots {
            let kind = match shot.shot {
                gamecraft_automation::ShotKind::Fire => gamecraft_render::Shot::Fire,
                gamecraft_automation::ShotKind::Dry => gamecraft_render::Shot::Dry,
                gamecraft_automation::ShotKind::Selector(mode) => {
                    gamecraft_render::Shot::Selector(mode)
                }
            };
            let cycle = shot.cycle.map(|c| gamecraft_render::Cycle {
                rate_s: c.rate_s,
                reload_s: c.reload_s,
            });
            if shot.mount {
                gpu.renderer
                    .mount_shot(shot.entity, kind, shot.at_s, shot.point, cycle);
            } else {
                gpu.renderer
                    .shot(shot.entity, kind, shot.at_s, shot.point, cycle);
            }
        }
        let mut scene_ms = None;
        // With cells streamed, where the picture is looked from is said before the scene is
        // built (`WorldRenderer::set_view_point`), so a drawn picture finds every cell within
        // the radius of its eye resident and builds the scene once for them.
        if draw {
            gpu.renderer.set_view_point(view.camera.position);
        }
        if gpu.synced != Some(view_revision) || refollowed || rehidden || assets_changed || lamps {
            let clock = std::time::Instant::now();
            gpu.renderer.set_natural_heights(request.natural.as_ref());
            gpu.renderer.sync(world, heights);
            scene_ms = Some(clock.elapsed().as_secs_f64() * 1000.0);
            gpu.synced = Some(view_revision);
            // The stages of the sync, as the renderer timed them and a window says them.
            let timings = gpu.renderer.last_timings();
            let stages = gpu.profile.stages();
            stages.sync = timings.sync_ms;
            stages.build = timings.build_ms;
            stages.plants = timings.plants_ms;
        }
        // The pose: the bodies posed once for their feet, the ground found under them, and
        // the picture's own pose (`WorldRenderer::last_picture_ms`).
        let pose_clock = std::time::Instant::now();
        // The ground under the characters' feet (`docs/design/animation.md`, *Feet on uneven
        // ground*): the bodies are posed once without drawing, which says where their feet
        // stood; the ground found under them, as `query.raycast` finds it, is handed over for
        // the picture itself, drawn at the same instant: it poses them the same way, with the
        // feet on that ground. A world without a character to pose takes the one pass.
        let posed = world
            .entities()
            .any(|e| e.character().is_some() && e.model().is_some());
        view.camera = camera;
        if posed {
            gpu.renderer
                .pose_picture(
                    &PictureRequest {
                        width: request.width,
                        height: request.height,
                        camera,
                        time_s: request.time_s,
                        shadow_filter: None,
                        exposure: None,
                    },
                    &view,
                )
                .map_err(|e| e.to_string())?;
            // The ground under their feet is found through what each one's collisions pass
            // over (`gamecraft_sim::collisions_pass_over`), by the world's collision layers.
            let layers = LayerTable::of(world);
            let mut feet: BTreeMap<EntityId, FootGround> = BTreeMap::new();
            for e in world.entities().filter(|e| e.character().is_some()) {
                let id = e.id;
                let Some(ankles) = gpu.renderer.character_feet(id) else {
                    continue;
                };
                let ankles: Vec<[f32; 3]> = ankles.iter().map(|at| at.to_array()).collect();
                feet.insert(
                    id,
                    under_feet(
                        &ankles,
                        gamecraft_sim::STEP_HEIGHT_M,
                        e.position[1],
                        |origin, max_m| {
                            let found = ray::cast_in(
                                world,
                                heights,
                                None,
                                origin,
                                [0.0, -1.0, 0.0],
                                max_m,
                                |hit| collisions_pass_over(world, &layers, id, hit),
                            )?;
                            Some((found.hit.distance_m, found.hit.normal))
                        },
                    ),
                );
            }
            gpu.renderer.set_feet_ground(feet);
            // The ground under the support elbow of a character the picture looks through
            // the eyes of, when it lies (`docs/design/held-weapon.md`, *Prone in the first
            // person*): one ray, under where the elbow stood in the pose above, as for a foot.
            let mut elbows: BTreeMap<EntityId, ElbowGround> = BTreeMap::new();
            if let Some(viewer) = gpu.renderer.hidden_character()
                && let Some(at) = gpu.renderer.support_elbow(viewer)
                && let Some(e) = world.entity(viewer)
            {
                let found = under_elbow(
                    at,
                    gamecraft_sim::STEP_HEIGHT_M,
                    e.position[1],
                    |origin, max_m| {
                        let found = ray::cast_in(
                            world,
                            heights,
                            None,
                            origin,
                            [0.0, -1.0, 0.0],
                            max_m,
                            |hit| collisions_pass_over(world, &layers, viewer, hit),
                        )?;
                        Some((found.hit.distance_m, found.hit.normal))
                    },
                );
                if let Some(ground) = found {
                    elbows.insert(viewer, ground);
                }
            }
            gpu.renderer.set_elbow_ground(elbows);
        }
        let posed_ms = ms(pose_clock);
        if !draw {
            // The picture's clock and pose at this instant, with nothing drawn: the bodies,
            // their hands and what they hold are where the picture would show them.
            gpu.renderer
                .advance(camera, request.time_s)
                .map_err(|e| e.to_string())?;
            return Ok(None);
        }
        // The picture's own sun shadow filter, over the highest quality's.
        let shadow_filter = request
            .shadow_filter
            .map(|filter| ShadowFilter::parse(filter.name(), request.shadow_radius_m))
            .transpose()
            .map_err(|e| format!("view.render: {e}"))?;
        // The picture's own exposure in stops, else the world's.
        let exposure = request.exposure.unwrap_or(world.environment.exposure);
        let picture = gpu
            .renderer
            .render_view_over(
                &PictureRequest {
                    width: request.width,
                    height: request.height,
                    camera,
                    time_s: request.time_s,
                    shadow_filter,
                    exposure: request.exposure,
                },
                &view,
                heights,
            )
            .map_err(|e| e.to_string())?;
        // The frame ends with its pixels read: what the host does with them after (the PNG,
        // the answer) is no part of what the scene costs.
        {
            let (pose_ms, draw_ms) = gpu.renderer.last_picture_ms();
            let stages = gpu.profile.stages();
            stages.pose = posed_ms + pose_ms;
            stages.draw = draw_ms;
            gpu.profile.end(
                ms(frame_clock),
                0,
                Totals::of(&gpu.renderer),
                Drawn::of(
                    &gpu.renderer,
                    picture.stats.instances,
                    picture.stats.triangles,
                ),
            );
            gpu.size = (picture.width, picture.height);
        }
        let png =
            encode_png(&picture.rgba, picture.width, picture.height).map_err(|e| e.to_string())?;
        let stats = gpu.renderer.far_level_cache_stats();
        let (holes, dust_puffs) = gpu.renderer.marks_drawn();
        let scuffs = gpu.renderer.scuffs_drawn();
        // The marks that stay on what they hit, a body or an entity that can move.
        let followed = gpu.renderer.followed_drawn();
        // After the picture: what it showed of the shots, counted on its clock (the pose
        // forgot the plays that were over, as it drew).
        let drawn = gpu.renderer.playback().shots_drawn(request.time_s);
        let far_levels = json!({
            "loaded": stats.loaded,
            "merged": stats.merged,
            "written": stats.written,
            "damaged": stats.damaged,
        });
        let kept = gpu.renderer.plant_cache_stats();
        let plants = json!({
            "loaded": kept.loaded,
            "generated": kept.generated,
            "written": kept.written,
            "damaged": kept.damaged,
        });
        let mut camera_info = json!({
            "position": camera.position,
            "target": camera.target,
            "fov_y_deg": camera.fov_y_deg,
        });
        if let CameraRequest::Configured { settings, .. } = &request.camera
            && let Some(info) = camera_info.as_object_mut()
        {
            info.insert("settings".into(), json!(settings));
        }
        let mut rendered = Rendered {
            png,
            info: json!({
                "renderer": "gpu",
                // Milliseconds of the scene's sync before the picture (built, or checked and
                // kept); null when the scene stood as it was.
                "scene_ms": scene_ms,
                "camera": camera_info,
                "stats": {
                    "triangles": picture.stats.triangles,
                    "draws": picture.stats.draws,
                    "instances": picture.stats.instances,
                    "forward_triangles": picture.stats.forward_triangles,
                    // The particles of the effects alive in this picture
                    // (`gamecraft_render::WorldRenderer::particles_alive`).
                    "particles": gpu.renderer.particles_alive(),
                    "hlod": {
                        "cells": picture.stats.hlod.cells,
                        "drawn": picture.stats.hlod.drawn,
                        "triangles": picture.stats.hlod.triangles,
                        "plants": picture.stats.hlod.plants,
                        "plant_triangles": picture.stats.hlod.plant_triangles,
                    },
                    // The cooked far levels of the project since it was opened: loaded from
                    // their files, merged (no file, or one of another content or damaged),
                    // kept for the next open, and damaged.
                    "far_levels": far_levels,
                    "plants": plants,
                    "water": picture.stats.water.iter().map(|w| {
                        json!({
                            "entity": w.entity.0,
                            "name": w.name,
                            "level_m": w.level_m,
                            "tier": w.tier,
                        })
                    }).collect::<Vec<_>>(),
                    "water_areas": picture.stats.water_areas,
                    // What the build of this picture kept of the world for the streamer's
                    // sake and left out (`view.streaming`): off and all zero while cells are
                    // not streamed.
                    "streaming": {
                        "on": picture.stats.streaming.on,
                        "entities": picture.stats.streaming.entities,
                        "entities_left_out": picture.stats.streaming.entities_left_out,
                        "chunks": picture.stats.streaming.chunks,
                        "chunks_left_out": picture.stats.streaming.chunks_left_out,
                    },
                    // The holes and puffs of dust where rounds hit or went through, and the
                    // scuffs where they glanced off.
                    "marks": {
                        "holes": holes,
                        "scuffs": scuffs,
                        "dust_puffs": dust_puffs,
                        "followed": followed,
                    },
                    // What the picture shows of the shots it was handed: the muzzle flashes
                    // that show at its clock, the kicks that hold what fired, and the clips of
                    // the shots that play (`gamecraft_render::Playback::shots_drawn`).
                    "shots": {
                        "flashes": drawn.flashes,
                        "kicks": drawn.kicks,
                        "clips": drawn.clips,
                    },
                    // The levels' `until_m` times this are metres of this picture: a narrow
                    // field keeps a model's detail as far as it magnifies.
                    "detail_scale": picture.stats.detail_scale,
                    "models": picture.stats.models.iter().map(|m| {
                        json!({
                            "asset": m.asset,
                            "instances": m.instances,
                            "drawn": m.drawn,
                            "culled": m.culled,
                            "until_m": m.until_m,
                            "own_until_m": m.own_until_m,
                            // What a layer worn over the model covers of the garment under:
                            // the triangles its meshes leave out.
                            "covered_triangles": m.covered_triangles,
                            "levels": m.levels.iter().map(|l| {
                                json!({"level": l.level, "instances": l.instances, "triangles": l.triangles})
                            }).collect::<Vec<_>>(),
                        })
                    }).collect::<Vec<_>>(),
                },
                "shadow": match shadow_filter {
                    Some(filter) => json!({
                        "filter": filter.name(),
                        "radius_m": filter.radius_m,
                    }),
                    None => Value::Null,
                },
                "exposure": json!(exposure),
                "problems": Value::from(picture.problems),
            }),
        };
        if let (Some(held), Some(info)) = (held_info, rendered.info.as_object_mut()) {
            info.insert("held".into(), held);
        }
        // A lying body's pose for its weapon (`docs/design/held-weapon.md`, *Prone in the
        // first person*): said when the body lies in the first person, with how far the
        // weapon came towards the eye along its bore, and absent otherwise.
        if let Some(info) = rendered.info.as_object_mut()
            && let Some(held) = request
                .hidden
                .and_then(|viewer| gpu.renderer.hold_of(viewer))
            && held.report.lying
        {
            info.insert(
                "lying".into(),
                json!({
                    "weapon_towards_eye_m": held.report.pull_m,
                    "shoulder_sag_deg": held.report.shoulder_sag_deg,
                }),
            );
        }
        Ok(Some(rendered))
    }
}

impl GpuPictures {
    /// `view.render {loading}`: the loading screen alone at the progress the request gives,
    /// drawn as the window draws it (`docs/design/hud.md`, *Loading screens*); nothing of the
    /// world is synced or drawn.
    fn loading_picture(
        &mut self,
        request: &RenderRequest,
        loading: &gamecraft_automation::LoadingRequest,
    ) -> Result<Rendered, String> {
        let gpu = match self.gpu.get_or_insert_with(open_gpu) {
            Ok(gpu) => gpu,
            Err(why) => return Err(why.clone()),
        };
        for (path, bytes) in self.pending.drain(..) {
            gpu.renderer.provide_asset(&path, bytes);
            gpu.assets_given = true;
        }
        if let Some((body, title)) = self.fonts.take() {
            gpu.renderer.set_fonts(body.as_deref(), title.as_deref());
        }
        let texts: std::sync::Arc<gamecraft_project::locale::CatalogTexts> = match &request.look {
            Some(look) => {
                gpu.renderer.set_ui(
                    gamecraft_render::theme::Theme::new(
                        look.settings.palette,
                        look.settings.ui_scale,
                    ),
                    look.texts.clone(),
                );
                look.texts.clone()
            }
            None => return Err("view.render: `loading` was asked without its language".into()),
        };
        gpu.renderer
            .set_loading(Some(gamecraft_render::loading::LoadingFrame::of(
                loading.screen.clone(),
                &loading.progress,
                &loading.title,
                texts.as_ref(),
            )));
        let picture = gpu.renderer.loading_still(request.width, request.height);
        gpu.renderer.set_loading(None);
        let picture = picture.map_err(|e| e.to_string())?;
        let png =
            encode_png(&picture.rgba, picture.width, picture.height).map_err(|e| e.to_string())?;
        Ok(Rendered {
            png,
            info: json!({
                "renderer": "gpu",
                "problems": picture.problems,
            }),
        })
    }
}

impl Pictures for GpuPictures {
    fn menu_problems(
        &mut self,
        views: &[gamecraft_project::menu::MenuView],
        ui_scale: f64,
        fonts: [Option<&[u8]>; 2],
    ) -> Vec<String> {
        let measure = gamecraft_render::menu::EguiMeasure::with_fonts(fonts[0], fonts[1]);
        gamecraft_render::menu::fit_problems(views, [1280.0, 720.0], ui_scale, &measure)
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        match &mut self.gpu {
            // A file handed over an open device replaces what the renderer read before: a
            // model rewritten in place (asset.reimport) is uploaded again at the next sync.
            Some(Ok(gpu)) => {
                gpu.renderer.provide_asset(path, bytes);
                gpu.assets_given = true;
            }
            _ => self.pending.push((path.to_string(), bytes)),
        }
    }

    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        let gpu = self.gpu.as_ref()?.as_ref().ok()?;
        let report = gpu.renderer.locomotion_of(entity)?;
        // The one JSON of `graph.state`: a window's own frames answer from the same method.
        Some(report.to_json(entity))
    }

    fn set_far_level_cache(&mut self, cache: Option<&Path>, writable: bool) {
        self.far_cache = cache.map(|dir| (dir.to_path_buf(), writable));
    }

    fn set_streaming(&mut self, settings: Option<StreamingSettings>) -> Result<(), String> {
        // The device is opened as a picture opens it: without an adapter this is its error.
        let gpu = match self.gpu.get_or_insert_with(open_gpu) {
            Ok(gpu) => gpu,
            Err(why) => return Err(why.clone()),
        };
        match settings {
            Some(settings) => gpu.renderer.set_streaming(settings)?,
            None => gpu.renderer.stop_streaming(),
        }
        // The scene is the resident cells' (or the whole world's again) from the next picture
        // on, whatever the world's revision.
        gpu.synced = None;
        Ok(())
    }

    fn set_view_point(&mut self, eye: [f64; 3]) {
        if let Some(Ok(gpu)) = self.gpu.as_mut() {
            gpu.renderer.set_view_point(eye);
        }
    }

    fn streaming(&mut self) -> Option<StreamingReport> {
        let gpu = self.gpu.as_ref()?.as_ref().ok()?;
        gpu.renderer.streaming()
    }

    fn set_fonts(&mut self, body: Option<&str>, title: Option<&str>) {
        self.fonts = Some((body.map(str::to_string), title.map(str::to_string)));
    }

    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        const NONE_YET: &str = "view.stats: this host has no window and drew no picture of the \
                                world since it started or last forgot them (`reset`); draw one \
                                with view.render first (twice for a frame of a scene that \
                                stands: the first picture builds it)";
        let Some(Ok(gpu)) = self.gpu.as_mut() else {
            return Err(NONE_YET.to_string());
        };
        let mut out = gpu
            .profile
            .picture_summary()
            .ok_or_else(|| NONE_YET.to_string())?;
        if let Some(fields) = out.as_object_mut() {
            fields.insert("size".into(), json!([gpu.size.0, gpu.size.1]));
            fields.insert("scene".into(), Totals::of(&gpu.renderer).to_json());
            fields.insert(
                "sheet_images".into(),
                frame_profile::sheet_images(&gpu.renderer),
            );
            fields.insert("passes".into(), frame_profile::passes(&gpu.renderer));
        }
        if reset {
            gpu.profile.reset();
        }
        Ok(out)
    }

    fn render(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
    ) -> Result<Rendered, String> {
        if let Some(loading) = &request.loading {
            return self.loading_picture(request, loading);
        }
        self.scene(world, heights, view_revision, request, true)?
            .ok_or_else(|| "view.render: the picture was not drawn".to_owned())
    }

    fn pose(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
        ask: &PoseRequest<'_>,
    ) -> Result<PoseAnswer, String> {
        // The body is posed as a picture poses it, and nothing is drawn
        // (`WorldRenderer::advance`): the camera is the one of the smallest picture there is,
        // which only says what the view frames. Until 2026-12-07 that picture (16 x 16) was
        // drawn for its pose alone and kept by nobody: the fixed cost of a picture on a
        // software adapter, some seconds, for a frame's worth of maths.
        let mut request = request.clone();
        request.width = 16;
        request.height = 16;
        self.scene(world, heights, view_revision, &request, false)?;
        let Some(Ok(gpu)) = self.gpu.as_ref() else {
            return Err("the GPU was lost between two pictures".into());
        };
        let frame = |m: Mat4| {
            let (_, rotation, position) = m.to_scale_rotation_translation();
            SocketFrame {
                position: position.to_array().map(f64::from),
                rotation: rotation.to_array().map(f64::from),
            }
        };
        let sockets: BTreeMap<String, Option<SocketFrame>> = ask
            .sockets
            .into_iter()
            .flatten()
            .map(|name| {
                let posed = gpu.renderer.socket_frame_of(ask.entity, name).map(frame);
                (name.clone(), posed)
            })
            .collect();
        let posed = sockets.values().any(Option::is_some);
        Ok(PoseAnswer {
            sockets,
            weapon: gpu
                .renderer
                .hold_of(ask.entity)
                .map(|held| frame(held.weapon)),
            posed,
        })
    }
}

/// The map screen a picture shows (`view.render`'s `follow.map`,
/// `docs/design/map.md`): the frame the renderer draws. The compass lies at `compass_at_m`
/// when the entity carries one and the request says where; without the place there is no
/// compass, and the font of what it carries writes the readouts all the same.
fn map_frame(map: &MapRequest, world: &World) -> Option<MapFrame> {
    let view = match (map.centre_m, map.zoom) {
        (Some(centre_m), Some(zoom)) => MapView::at(centre_m, zoom),
        _ => MapView::WHOLE,
    };
    let carried = map
        .entity
        .and_then(|id| world.entity(id))
        .and_then(|entity| gamecraft_render::held_item::view_of(world, entity));
    let compass = carried
        .filter(|view| view.needle.is_some())
        .zip(map.entity.and_then(|id| world.entity(id)))
        .zip(map.compass_at_m)
        .map(|((view, entity), at_m)| CompassOnSheet {
            view: std::sync::Arc::new(view.clone()),
            card_deg: gamecraft_render::held_view::card_deg_of(entity.rotation_y_deg),
            values: gamecraft_render::held_view::Values::of_yaw(
                entity.rotation_y_deg,
                entity.position,
            ),
            at_m,
        });
    let protractor_m = map.protractor_m;
    Some(MapFrame {
        sheet: std::sync::Arc::new(map.sheet.clone()),
        view,
        cursor_px: map.cursor_px,
        notes: std::sync::Arc::new(map.notes.clone()),
        stroke_in_hand: None,
        marker_in_hand: None,
        ruler_m: map.ruler_m,
        protractor: protractor_m.map(|[centre_m, arm_m]| Protractor {
            centre_m,
            arm_m: Some(arm_m),
        }),
        font: carried
            .and_then(|view| view.font.clone())
            .map(std::sync::Arc::new),
        compass,
    })
}

/// What a picture says of the held weapon in the first person (`view.render`'s `held`): how
/// far its muzzle would have gone past its clearance into the solid ahead, and how far the
/// weapon was drawn back, turned up and, where the ground is under its muzzle, lifted. `None`
/// when nothing was in its way.
fn held_answer(held: &Held, ahead: &Ahead) -> Option<Value> {
    let kept = held.obstruct;
    if kept.is_none() || !kept.is_finite() {
        return None;
    }
    let mut said = json!({
        "obstructed_m": if ahead.into_m.is_finite() { ahead.into_m.max(0.0) } else { 0.0 },
        "drawn_back_m": kept.back_m,
        "raised_deg": kept.raise_deg,
    });
    if kept.lift_m > 0.0
        && let Some(said) = said.as_object_mut()
    {
        said.insert("lifted_m".into(), json!(kept.lift_m));
    }
    Some(said)
}

/// The held view a picture is raised into: the one the window raises with `raise_held`
/// (`docs/design/held-weapon.md`, *Held view*), through the one resolution
/// [`gamecraft_render::held_item::view_of`]: the item in the character's hands (a weapon
/// slot's, with its own `held_view`) or the first model mounted on its own model. A view on
/// any other mount is not the window's to raise, so not a picture's.
fn raised_view_of<'a>(
    world: &'a World,
    entity: &'a gamecraft_world::Entity,
) -> Option<&'a gamecraft_world::held_view::HeldView> {
    gamecraft_render::held_item::view_of(world, entity)
}

/// The camera a request means, in `world`.
fn camera_for(
    world: &World,
    heights: Option<&HeightField>,
    request: &CameraRequest,
    aspect: f64,
) -> Result<Camera, String> {
    let lookup = |id: EntityId| {
        world.entity(id).ok_or_else(|| {
            format!(
                "entity {} does not exist in the world drawn; world.inspect lists the entities",
                id.0
            )
        })
    };
    match request {
        CameraRequest::Framing => Ok(Camera::framing(world, heights, aspect)),
        CameraRequest::LookAt {
            position,
            target,
            fov_y_deg,
        } => Ok(Camera {
            position: *position,
            target: *target,
            fov_y_deg: *fov_y_deg,
        }),
        CameraRequest::FirstPerson { entity: id, eye } => {
            let e = lookup(*id)?;
            // A running character is seen from where its posture puts its eyes.
            if let Some(eye) = eye {
                return Ok(Camera::first_person_from(
                    eye.position.into(),
                    eye.looking_deg,
                    eye.pitch_deg,
                ));
            }
            Camera::first_person(e).ok_or_else(|| {
                format!(
                    "entity `{}` (id {}) has no character component, so it has no eyes to see \
                     through; use view third_person, or give it a character",
                    e.name, e.id.0
                )
            })
        }
        CameraRequest::ThirdPerson {
            entity: id,
            distance_m,
        } => Ok(Camera::third_person(lookup(*id)?, *distance_m)),
        CameraRequest::Configured {
            settings,
            entity,
            eye,
        } => match (settings.mode, entity) {
            (CameraMode::FirstPerson, Some(entity)) => camera_for(
                world,
                heights,
                &CameraRequest::FirstPerson {
                    entity: *entity,
                    eye: *eye,
                },
                aspect,
            ),
            (CameraMode::ThirdPerson, Some(entity)) => {
                Ok(Camera::third_person(lookup(*entity)?, 6.0))
            }
            _ => Ok(Camera::framing(world, heights, aspect)),
        },
        CameraRequest::Stored { entity: id } => {
            let e = lookup(*id)?;
            Camera::of_entity(e).ok_or_else(|| {
                format!(
                    "entity `{}` (id {}) has no camera component to take a picture from; add \
                     one with entity.set_component, or give the camera as position and target",
                    e.name, e.id.0
                )
            })
        }
    }
}

/// How far the picture of `request` rolls: the view of a body that lies rolls with it
/// (`docs/design/death.md`, *The picture*) when the picture is taken through its eyes; every
/// other picture is level.
fn roll_of(request: &CameraRequest) -> f64 {
    let eye = match request {
        CameraRequest::FirstPerson { eye, .. } => eye.as_ref(),
        CameraRequest::Configured { eye, settings, .. }
            if settings.mode == CameraMode::FirstPerson =>
        {
            eye.as_ref()
        }
        _ => None,
    };
    eye.map_or(0.0, |eye| {
        if eye.roll_deg.is_finite() {
            eye.roll_deg
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{camera_for, map_frame, raised_view_of};
    use gamecraft_automation::{CameraRequest, MapRequest};
    use gamecraft_world::Camera as CameraComponent;
    use gamecraft_world::attachments::Attachment;
    use gamecraft_world::{Component, Container, EntityDraft, Item, Model, Slot, World};

    #[test]
    fn a_map_sheet_font_works_when_the_first_attachment_has_no_view() {
        let mut world = World::new("sheet", 0);
        let id = world.add_entity(EntityDraft::default()).unwrap();
        let mut model = Model::of("models/character.glb");
        model
            .attachments
            .push(Attachment::new("hands", "models/item.glb"));
        world
            .entity_mut(id)
            .unwrap()
            .set_component(Component::Model(model));
        let sheet = serde_json::from_value(serde_json::json!({
            "name": "sheet", "image": "maps/sheet.png",
            "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [200, 0]},
            "grid": {"origin_m": [0, 0], "square_m": 200, "figures": 6},
            "font": {"image": "ui/digits.png", "chars": "0123456789"}
        }))
        .unwrap();
        let mut request = MapRequest {
            sheet,
            centre_m: None,
            zoom: None,
            cursor_px: Some([240.0, 180.0]),
            notes: gamecraft_project::MapNotes::new(),
            ruler_m: None,
            protractor_m: None,
            entity: Some(id),
            compass_at_m: None,
        };
        let draw = |request: &MapRequest| {
            let frame = map_frame(request, &world).unwrap();
            gamecraft_render::map_quads(&frame, [480.0, 360.0], &mut |image| match image {
                "maps/sheet.png" => Some((200, 150)),
                "ui/digits.png" => Some((100, 10)),
                _ => None,
            })
            .0
        };
        assert!(draw(&request).iter().any(|q| q.image == "ui/digits.png"));
        request.sheet.font = None;
        assert!(!draw(&request).iter().any(|q| q.image == "ui/digits.png"));
    }

    /// A picture raised into what the character carries looks through the first mount alone, as
    /// the window raises it: a view declared on a second mount is not looked through, wherever
    /// it is mounted.
    #[test]
    fn a_raised_picture_looks_through_the_first_mount_alone_as_the_window_raises_it() {
        let mut world = World::new("raised", 0);
        let scout = world.add_entity(EntityDraft::default()).unwrap();
        let mut model = Model::of("models/soldier.glb");
        model
            .attachments
            .push(Attachment::new("hands", "models/torch.glb"));
        model.attachments.push(Attachment {
            held_view: Some(serde_json::from_value(serde_json::json!({"fov_deg": 8.0})).unwrap()),
            ..Attachment::new("hands", "models/binoculars.glb")
        });
        world
            .entity_mut(scout)
            .unwrap()
            .set_component(Component::Model(model));
        assert!(
            raised_view_of(&world, world.entity(scout).unwrap()).is_none(),
            "a view on the second mount is not raised"
        );
        // The same view on the first mount: looked through.
        let mut model = world.entity(scout).unwrap().model().unwrap().clone();
        model.attachments.swap(0, 1);
        world
            .entity_mut(scout)
            .unwrap()
            .set_component(Component::Model(model));
        let view = raised_view_of(&world, world.entity(scout).unwrap()).unwrap();
        assert_eq!(view.field_of_view_deg(70.0), 8.0);
    }

    /// An item taken in the hand from a weapon slot is looked through by a picture when it
    /// declares the view itself (`item.held_view`), as the window raises it; a view on a model
    /// mounted on the item alone is not.
    #[test]
    fn a_picture_looks_through_the_item_in_the_hand_by_its_own_view() {
        let mut world = World::new("kit", 0);
        let scout = world
            .add_entity(EntityDraft {
                components: vec![
                    Component::Character(Default::default()),
                    Component::Model(Model::of("models/soldier.glb")),
                    Component::Container(Container {
                        held: Some("hands".into()),
                        slots: vec![Slot {
                            weapon_key: Some(1),
                            max_count: Some(1),
                            ..Slot::named("hands")
                        }],
                        ..Container::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(raised_view_of(&world, world.entity(scout).unwrap()).is_none());
        let item = Item {
            held_view: Some(serde_json::from_value(serde_json::json!({"fov_deg": 5.0})).unwrap()),
            ..Item::default()
        };
        let binoculars = world
            .add_entity(EntityDraft {
                components: vec![
                    Component::Item(item),
                    Component::Model(Model {
                        attachments: vec![Attachment {
                            held_view: Some(
                                serde_json::from_value(serde_json::json!({"fov_deg": 3.0}))
                                    .unwrap(),
                            ),
                            ..Attachment::new("top", "models/sight.glb")
                        }],
                        ..Model::of("models/binoculars.glb")
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        // Lying on the ground it is not in the hands.
        assert!(
            raised_view_of(&world, world.entity(scout).unwrap()).is_none(),
            "not held"
        );
        world.stow(binoculars, scout, "hands").unwrap();
        let view = raised_view_of(&world, world.entity(scout).unwrap()).unwrap();
        assert_eq!(
            view.field_of_view_deg(70.0),
            5.0,
            "the item's own, not the sight's"
        );
        // Empty hands again.
        world
            .entity_mut(scout)
            .unwrap()
            .container_mut()
            .unwrap()
            .held = None;
        assert!(raised_view_of(&world, world.entity(scout).unwrap()).is_none());
    }

    /// A stored camera gives the same view as the same camera given as `position`, `target`
    /// and `fov_y_deg`: number for number, so the picture is the same.
    #[test]
    fn a_stored_camera_renders_as_the_same_camera_given_by_numbers() {
        let mut world = World::new("cams", 0);
        let mut given = Vec::new();
        for (position, yaw, camera) in [
            ([3.0, 2.0, -7.0], 0.0, CameraComponent::default()),
            (
                [-40.5, 12.25, 300.0],
                212.0,
                CameraComponent {
                    fov_y_deg: 45.0,
                    pitch_deg: -20.0,
                    exposure: Some(0.5),
                },
            ),
            (
                [0.0, 1.65, 0.0],
                90.0,
                CameraComponent {
                    fov_y_deg: 110.0,
                    pitch_deg: 35.0,
                    exposure: None,
                },
            ),
        ] {
            let id = world
                .add_entity(EntityDraft {
                    name: "Cam".into(),
                    position,
                    rotation_y_deg: yaw,
                    components: vec![Component::Camera(camera.clone())],
                    ..EntityDraft::default()
                })
                .unwrap();
            // What a caller sends to get this view by numbers: read back from the world.
            let stored = camera_for(
                &world,
                None,
                &CameraRequest::Stored { entity: id },
                16.0 / 9.0,
            )
            .unwrap();
            given.push((stored, id));
        }
        for (stored, id) in given {
            let by_numbers = CameraRequest::LookAt {
                position: stored.position,
                target: stored.target,
                fov_y_deg: stored.fov_y_deg,
            };
            let same = camera_for(&world, None, &by_numbers, 16.0 / 9.0).unwrap();
            assert_eq!(stored, same, "entity {}", id.0);
            stored.validate().unwrap();
            same.validate().unwrap();
        }
    }

    #[test]
    fn a_stored_camera_needs_its_component_and_its_entity() {
        let mut world = World::new("cams", 0);
        let bare = world.add_entity(EntityDraft::default()).unwrap();
        let e = camera_for(&world, None, &CameraRequest::Stored { entity: bare }, 1.0).unwrap_err();
        assert!(e.contains("no camera component"), "{e}");
        world
            .entity_mut(bare)
            .unwrap()
            .set_component(Component::Camera(CameraComponent::default()));
        camera_for(&world, None, &CameraRequest::Stored { entity: bare }, 1.0).unwrap();
        let e = camera_for(
            &world,
            None,
            &CameraRequest::Stored {
                entity: gamecraft_world::EntityId(99),
            },
            1.0,
        )
        .unwrap_err();
        assert!(e.contains("99"), "{e}");
    }
}
