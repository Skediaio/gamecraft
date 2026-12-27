//! The host's controls: its action map ([`ActionMap`]), the `input.*` commands that read and
//! change it, the layer a pack's `controls.json` adds when a project or a world file with a
//! pack is opened, and where the user's own overrides are kept (`docs/design/controls.md`).
//!
//! The map is the host's, not the document's: it says how a person at this host plays, so it is
//! never written into a world, never hashed and never in a journal. A window reads it every
//! frame and keeps the user's layer in the config folder (natively; the browser keeps it in its
//! local storage) whenever it changes.

use crate::commands::{host_spec, strip_owner};
use crate::fields::Fields;
use crate::host::Host;
use gamecraft_engine::ParamType as T;
use gamecraft_engine::controls::{Action, ActionMap, Binding, Change, Conflict, Listed, Rule};
use serde_json::{Value, json};
use std::path::PathBuf;

// The browser has no files: no packs read from folders, and no user's file (the page keeps
// the user's layer in its local storage).
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_engine::controls::{CONTROLS_FILE, Layer, MAX_CONTROLS_BYTES};
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_project::PackSource;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

/// The folder the user's overrides are kept in, below the config folder.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const USER_DIR: &str = "gamecraft";

/// The specs of the host's `input.*` commands, in the shape of the engine's.
pub(crate) fn specs() -> Vec<gamecraft_engine::CommandSpec> {
    vec![
        host_spec(
            "input.actions",
            "Input Actions",
            "Lists every action of the controls with its bindings and where each comes from: \
             the engine's defaults, a pack's controls.json or the user's own overrides \
             (input.bind, input.unbind, input.reset). An action is a button (`jump`, `fire`) or \
             an axis (`move_forward`, `look_x`), has a label and a group, and feeds `sim.input` \
             or the window; a binding is a device input with optional modifiers, a trigger and, \
             for an axis, a scale. For each action the top layer that has it gives its whole \
             list. `owner` is `engine` for the engine's actions and `pack` for the ones a \
             controls file declares under `actions` (their name is never an engine action's \
             id): those reach `sim.input` as `actions.{name}`, for the simulation and triggers.",
            vec![],
            "{revision, hold_ms, actions: [{id, label, group, kind: \"button\" | \"axis\" | \
             \"relative\", output: \"input\" | \"window\", owner: \"engine\" | \"pack\", \
             source: \"default\" | \"pack\" | \
             \"user\", bindings: [{input, modifiers: [names], trigger, scale, source}], \
             gave_way: [{input, to: [actions]}]}]}; `gave_way` are its bindings that do \
             nothing now, the user having chosen their key for the actions of `to`; \
             `hold_ms` is how long a button must be held for a `hold` (and past which a press \
             is no `click`): the top layer that says it, else 200",
            json!({}),
        ),
        host_spec(
            "input.bind",
            "Bind Input",
            "Binds a device input to an action in the user's own overrides, as it is written: \
             added to the action's bindings, or with `replace` true the action's only binding, \
             on every device (a binding that names no trigger is a plain press, as in a file). \
             `replace` \"device\" is a pick, what the controls list sends for a chosen key: the \
             binding is the action's only one of its kind on its own device (the keyboard and \
             the mouse together, or the pad), the other devices' bindings stand, and a binding \
             that names no trigger keeps the way the action had there (the trigger of its \
             binding on the same device, else of its first one; on the wheel, where a hold or a \
             long press can never act, a press, or a toggle where the action has a way that \
             stays on); one that names no scale takes the axis's \"on\" side (+1). On an axis a \
             key replaces the keys of its side and a stick the stick of its device; a key of the \
             other side picked swaps with them. The list starts \
             as a copy of what the layers below give the first time the action is touched, so \
             one binding moves nothing else; a binding that is already there changes nothing. \
             One that names a trigger, a \
             `press` included, gets it. A key does \
             what the user chose: a pack's or the engine's binding of the same input and \
             modifiers to another action gives way (`took_from` names the actions, \
             input.actions lists it under `gave_way`) and comes back when this one is reset; \
             with `shared: true` in the binding both keep it. Keys of driving and of the game \
             master's mode do not give way to those of playing on foot, nor the other way \
             round. What two actions still share is a conflict, reported in the answer and by \
             input.conflicts.",
            vec![
                param_action("The action's id (input.actions lists them).", true),
                gamecraft_engine::param(
                    "binding",
                    T::Any,
                    "`KeyW`, `ctrl+WheelUp` (the last item is the input, the ones before it are \
                     modifiers: ctrl, shift, alt), or an object {input, modifiers: [names], \
                     trigger: press | release | hold | click | toggle | double_tap | \
                     long_press, scale, shared}: a trigger is for a button (click: a short press flips \
                     the action on its release, a longer one is a hold's), a scale (1, -1, 0.5) \
                     for an axis. One that names no trigger is a plain press, as in a file, \
                     unless `replace` is \"device\": a pick.",
                )
                .required(),
                gamecraft_engine::param(
                    "replace",
                    T::Any,
                    "Left out or false: added beside the action's bindings. True: the action's \
                     only binding, on every device, as written. \"device\": a pick, what the \
                     controls list sends: the only one of the picked key's kind on its device \
                     (the keyboard and the mouse together, or the pad), the other devices' \
                     bindings standing; a binding that names no trigger keeps the way the action \
                     had there (the trigger of its binding on the same device, else of its first \
                     one, else a press; on the wheel a hold or a long press becomes a press, or \
                     a toggle where the action has a way that stays on) and one that names no \
                     scale takes the axis's \"on\" side; a trigger or a scale the binding names \
                     wins. On an axis a key replaces the keys of its own side (W picked away \
                     leaves S) and a key of the other side picked swaps with them (S picked \
                     walks forward, W backward); a stick or the mouse's motion, which give both \
                     sides, stand beside a picked key, and a stick picked replaces the stick.",
                )
                .default(json!(false)),
            ],
            "{action, changed, source, bindings: [{input, modifiers, trigger, scale, source}], \
             gave_way: [{input, to: [actions]}], took_from: [actions], \
             conflicts: [{input, modifiers, actions: [{action, source}]}]}",
            json!({"action": "reload", "binding": "KeyR"}),
        ),
        host_spec(
            "input.unbind",
            "Unbind Input",
            "Takes a binding off an action in the user's own overrides: those of the same input \
             and modifiers, or every binding of the action when `binding` is left out. A \
             binding the action does not have is an error naming the ones it has.",
            vec![
                param_action("The action's id (input.actions lists them).", true),
                gamecraft_engine::param(
                    "binding",
                    T::Any,
                    "The binding to take off, as input.bind takes it; only its input and its \
                     modifiers count. Left out: every binding of the action.",
                ),
            ],
            "{action, changed, source, bindings: [{input, modifiers, trigger, scale, source}], \
             gave_way: [{input, to: [actions]}], took_from: [actions], \
             conflicts: [{input, modifiers, actions: [{action, source}]}]}",
            json!({"action": "interact", "binding": "KeyE"}),
        ),
        host_spec(
            "input.reset",
            "Reset Input",
            "Forgets the user's own overrides of `action`, or of every action when it is left \
             out: the pack's or the default bindings give them again.",
            vec![param_action(
                "The action's id; left out, every action.",
                false,
            )],
            "{reset: [ids], actions: [{action, source, bindings: [{input, modifiers, trigger, \
             scale, source}], gave_way, took_from, conflicts}]}",
            json!({"action": "interact"}),
        ),
        host_spec(
            "input.conflicts",
            "Input Conflicts",
            "Lists every device input, with its modifiers, that two actions are bound to: both \
             act when it is pressed. input.bind and input.unbind report the conflicts of their \
             action.",
            vec![],
            "{conflicts: [{input, modifiers, actions: [{action, source}]}]}",
            json!({}),
        ),
    ]
}

/// The `action` parameter of the `input.*` commands.
fn param_action(doc: &str, required: bool) -> gamecraft_engine::ParamSpec {
    let param = gamecraft_engine::param("action", T::String, doc);
    if required { param.required() } else { param }
}

/// Runs one of them; `spec.check` and [`Fields::new`] have run.
pub(crate) fn run(host: &mut Host, command: &str, p: &Fields) -> Result<Value, String> {
    match command {
        "input.actions" => Ok(json!({
            "revision": host.controls().revision(),
            "hold_ms": host.controls().hold_ms(),
            "actions": host
                .controls()
                .listed()
                .iter()
                .map(Listed::to_json)
                .collect::<Vec<_>>(),
            "rules": host
                .controls()
                .rules()
                .iter()
                .map(Rule::to_json)
                .collect::<Vec<_>>(),
        })),
        "input.conflicts" => Ok(json!({
            "conflicts": host
                .controls()
                .conflicts()
                .iter()
                .map(Conflict::to_json)
                .collect::<Vec<_>>(),
        })),
        "input.bind" => {
            let action = action_param(host, p)?;
            let replace = replace_param(p).map_err(strip_owner)?;
            let binding = binding_param(&action, p, true)?.ok_or_else(|| p.missing("binding"))?;
            // What `replace` says is what is done. `true` is `bind`'s own: the action's only
            // binding on every device, as written. `"device"` is the list's pick
            // (`ActionMap::pick`): the only one of its device; a trigger or a scale the
            // binding names wins, one it does not name is kept from the action.
            let written = p.get("binding").cloned().unwrap_or(Value::Null);
            let map = host.controls_mut();
            let change = match replace {
                Replace::Device => map.pick(&action.id, binding, &written),
                Replace::All => map.bind(&action.id, binding, true),
                Replace::Add => map.bind(&action.id, binding, false),
            };
            change.map(|change| change.to_json())
        }
        "input.unbind" => {
            let action = action_param(host, p)?;
            let binding = binding_param(&action, p, false)?;
            host.controls_mut()
                .unbind(&action.id, binding.as_ref())
                .map(|change| change.to_json())
        }
        "input.reset" => {
            let action = p.str("action").map_err(strip_owner)?;
            let changes = host.controls_mut().reset(action)?;
            Ok(json!({
                "reset": changes
                    .iter()
                    .map(|c: &Change| c.action.id.to_string())
                    .collect::<Vec<_>>(),
                "actions": changes.iter().map(Change::to_json).collect::<Vec<_>>(),
            }))
        }
        other => Err(format!("`{other}` is not a host command (a bug)")),
    }
}

/// The action `p` names in the host's map (the engine's or one a pack declares), or the
/// error with the nearest id.
#[cfg(not(target_arch = "wasm32"))]
fn action_param(host: &Host, p: &Fields) -> Result<Action, String> {
    let id = p.required_str("action").map_err(strip_owner)?;
    host.controls()
        .action(id)
        .ok_or_else(|| gamecraft_engine::controls::unknown_action(id))
}

#[cfg(target_arch = "wasm32")]
fn action_param(_host: &Host, _p: &Fields) -> Result<Action, String> {
    // The browser has no control lines and no menu yet: nothing reaches this; the map is read
    // through input.actions when something does.
    Err("no action was named".to_string())
}

/// What `input.bind`'s `replace` asks: added beside the action's bindings; the action's only
/// binding, on every device (`true`); or the only one of the picked key's device, the other
/// devices' bindings standing (`"device"`, what the controls list sends for a picked key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replace {
    /// Added.
    Add,
    /// The only binding, on every device.
    All,
    /// The only binding of its own device.
    Device,
}

/// Reads `replace`: `true`, `false`, `"device"`, or left out; any other value is an error that
/// names the parameter and what it takes.
fn replace_param(p: &Fields) -> Result<Replace, String> {
    match p.get("replace") {
        None | Some(Value::Bool(false)) => Ok(Replace::Add),
        Some(Value::Bool(true)) => Ok(Replace::All),
        Some(Value::String(text)) if text == "device" => Ok(Replace::Device),
        Some(other) => Err(p.wrong("replace", "true, false or \"device\"", other)),
    }
}

/// The `binding` parameter for `action`: the short form or the object, checked against the
/// action. `None` when it is left out, an error when `required`.
#[cfg(not(target_arch = "wasm32"))]
fn binding_param(action: &Action, p: &Fields, required: bool) -> Result<Option<Binding>, String> {
    let Some(value) = p.get("binding") else {
        return if required {
            Err(p.missing("binding"))
        } else {
            Ok(None)
        };
    };
    Binding::parse(&action.id, action.kind, value)
        .map(Some)
        .map_err(|why| format!("`binding`: {why}"))
}

#[cfg(target_arch = "wasm32")]
fn binding_param(
    _action: &Action,
    _p: &Fields,
    _required: bool,
) -> Result<Option<Binding>, String> {
    Ok(None)
}

impl Host {
    /// The host's action map: every action with its bindings, layered.
    pub fn controls(&self) -> &ActionMap {
        &self.controls
    }

    /// The action map, to change.
    pub fn controls_mut(&mut self) -> &mut ActionMap {
        &mut self.controls
    }

    /// The user's own overrides as the text of a controls file ([`ActionMap::user`]).
    pub fn user_controls_text(&self) -> String {
        self.controls.user().to_text()
    }

    /// Natively, the user's overrides from their file in the config folder
    /// ([`config_dir`]): a warning when the file is there and cannot be used (nothing is taken
    /// from a file with an error) or cannot be read, `None` when all is well or there is none.
    /// In the browser there is no file: the page keeps them in its local storage.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_user_controls(&mut self) -> Option<String> {
        let path = config_dir().map(|dir| user_controls_file(&dir))?;
        self.read_user_controls(&path)
    }

    /// The user's overrides from the file `path`, as [`Host::load_user_controls`] reads them.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_user_controls(&mut self, path: &Path) -> Option<String> {
        match read_small(path) {
            Err(why) => Some(why),
            Ok(None) => None,
            Ok(Some(text)) => {
                // The user's file may rebind an action a pack declares: the merged pack
                // layer's declarations say of a name what it is.
                let declared = |name: &str| self.controls.pack().declared(name).map(|d| d.kind);
                match Layer::parse_knowing(&text, &declared) {
                    Ok(layer) => {
                        self.controls.set_user(layer);
                        None
                    }
                    Err(why) => Some(format!(
                        "the controls file {} is not used, and the defaults are: {why}",
                        path.display()
                    )),
                }
            }
        }
    }

    /// Natively, writes the user's own overrides to their file in the config folder
    /// ([`config_dir`]) through a temporary file and a rename: the path written, or `None` where
    /// there is no config folder to keep them (and in the browser). An empty layer removes the
    /// file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_user_controls(&self) -> Result<Option<PathBuf>, String> {
        let Some(path) = config_dir().map(|dir| user_controls_file(&dir)) else {
            return Ok(None);
        };
        self.write_user_controls(&path)?;
        Ok(Some(path))
    }

    /// Writes the user's own overrides to `path`, as [`Host::save_user_controls`] does.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_user_controls(&self, path: &Path) -> Result<(), String> {
        if self.controls.user().is_empty() {
            if path.exists() {
                return std::fs::remove_file(path).map_err(|e| {
                    format!(
                        "the controls file {} cannot be removed: {e}",
                        path.display()
                    )
                });
            }
            return Ok(());
        }
        let parent = path
            .parent()
            .ok_or_else(|| format!("the controls file {} has no folder", path.display()))?;
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "the folder {} for the controls cannot be made: {e}",
                parent.display()
            )
        })?;
        crate::files::write_whole(path, self.user_controls_text().as_bytes()).map_err(|e| {
            format!(
                "the controls file {} cannot be written: {e}",
                path.display()
            )
        })
    }

    /// In the browser there is no file to read: the page hands the user's layer over itself.
    #[cfg(target_arch = "wasm32")]
    pub fn load_user_controls(&mut self) -> Option<String> {
        None
    }

    /// In the browser there is no file to write: the page keeps the user's layer in its local
    /// storage.
    #[cfg(target_arch = "wasm32")]
    pub fn save_user_controls(&self) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }

    /// The pack layer becomes what the `controls.json` files of `packs` say (a later pack's
    /// list of an action replaces an earlier one's); the warnings name the files not used.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_pack_controls(
        &mut self,
        packs: &BTreeMap<String, PackSource>,
    ) -> Vec<String> {
        let (layer, warnings) = of_packs(packs);
        self.controls.set_pack(layer);
        warnings
    }

    /// Forgets the pack layer (a world without a pack is opened).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_pack_controls(&mut self) {
        self.controls.set_pack(Layer::new());
    }
}

/// The `controls.json` of every pack in `packs` (as the project's reader read them), merged
/// into one layer: a later pack's list of an action replaces an earlier one's. A file that is
/// not a valid controls file adds nothing and is a warning naming its pack.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn of_packs(packs: &BTreeMap<String, PackSource>) -> (Layer, Vec<String>) {
    let mut merged = Layer::new();
    let mut warnings = Vec::new();
    for (id, source) in packs {
        let Some(text) = source.files.get(CONTROLS_FILE) else {
            continue;
        };
        // A later pack may bind an action an earlier one declares, and its declaration of a
        // name starts that action over.
        let declared = |name: &str| merged.declared(name).map(|d| d.kind);
        match Layer::parse_knowing(text, &declared) {
            Ok(layer) => {
                for (action, bindings) in layer.iter() {
                    merged.set(action, bindings.to_vec());
                }
                for decl in layer.declares() {
                    let bindings = layer.get(&decl.name).unwrap_or(&[]).to_vec();
                    merged.declare(decl.clone(), bindings);
                }
                // The hold's time of a later pack replaces an earlier one's, as its lists do.
                if layer.hold_ms().is_some() {
                    merged.set_hold_ms(layer.hold_ms());
                }
                // The rules of every pack, in the packs' order: the map reads a layer's rules
                // in order, so a later pack's rule for the same state and action replaces an
                // earlier one's, and one without a `means` takes it away.
                if !layer.rules().is_empty() {
                    let mut rules = merged.rules().to_vec();
                    rules.extend_from_slice(layer.rules());
                    merged.set_rules(rules);
                }
            }
            Err(why) => warnings.push(format!(
                "the pack `{id}` has a {CONTROLS_FILE} that is not used, and the defaults are \
                 for it: {why}"
            )),
        }
    }
    (merged, warnings)
}

/// The user's config folder: `XDG_CONFIG_HOME` when it names an absolute path, else
/// `$HOME/.config` (Windows: `%APPDATA%`); `None` when neither is set.
#[cfg(all(not(target_arch = "wasm32"), not(windows)))]
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        let path = PathBuf::from(dir);
        if path.is_absolute() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config"))
}

/// The user's config folder on Windows: `%APPDATA%`; `None` when it is not set or relative.
#[cfg(all(not(target_arch = "wasm32"), windows))]
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The user's controls file inside the config folder: `gamecraft/controls.json`.
#[cfg(not(target_arch = "wasm32"))]
pub fn user_controls_file(config_dir: &Path) -> PathBuf {
    config_dir.join(USER_DIR).join(CONTROLS_FILE)
}

/// The text of a small file: `None` when there is none; an error when it cannot be read or is
/// larger than [`MAX_CONTROLS_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
fn read_small(path: &Path) -> Result<Option<String>, String> {
    let unreadable =
        |e: std::io::Error| format!("the controls file {} cannot be read: {e}", path.display());
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(None);
    };
    let size = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    if size > MAX_CONTROLS_BYTES {
        return Err(format!(
            "the controls file {} is {size} bytes, over the {MAX_CONTROLS_BYTES} read",
            path.display()
        ));
    }
    std::fs::read_to_string(path).map(Some).map_err(unreadable)
}
