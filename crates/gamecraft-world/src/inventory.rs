//! Items and containers (`docs/design/inventory.md`): the `item`, `magazine` and `container`
//! components.
//!
//! An item definition is a prefab with an `item` component: its mass, its volume, its tags (what
//! accept rules match) and how it stacks. A `magazine` keeps its ordered rounds. A `container` has
//! named slots with capacities and accept rules; each slot holds the ordered list of the item
//! ids in it, which is the one source of truth for where an item is (an item's `inside` is
//! derived from it, [`crate::World::inside`]). Nothing here names a weapon, an army or a kit: the
//! engine matches strings and adds numbers, the pack says what they mean.

use crate::ammo::AmmoRun;
use crate::burst::Fuze;
use crate::error::{Ctx, WorldError};
use crate::held_view::HeldView;
use crate::limits::{MAGAZINE_MAX, MAX_TEXT_CHARS};
use crate::{EntityId, is_asset_path};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most an item's own mass may be, kilograms.
pub const ITEM_MASS_MAX_KG: f64 = 10_000.0;
/// The most an item's volume may be, litres.
pub const ITEM_VOLUME_MAX_L: f64 = 10_000.0;
/// Most tags an item has, and most tags in one list of an accept rule.
pub const ITEM_TAGS_MAX: usize = 32;
/// Most characters in a tag or a slot name.
pub const TAG_CHARS_MAX: usize = 64;
/// The most units a stack holds.
pub const STACK_MAX: u32 = 100_000;
/// Most slots in one container.
pub const SLOTS_MAX: usize = 64;
/// The most a slot may be limited to hold, in count.
pub const SLOT_COUNT_MAX: u32 = 100_000;
/// The most a slot's volume or mass limit may be, litres or kilograms.
pub const SLOT_CAPACITY_MAX: f64 = 1_000_000.0;
/// The most seconds it takes to put in or take out one item.
pub const ACCESS_MAX_S: f64 = 3600.0;
/// The most seconds an item takes to draw or to put away.
pub const HOLD_MAX_S: f64 = 30.0;
/// The default seconds to draw or to put away an item.
pub const HOLD_DEFAULT_S: f64 = 0.5;
/// The most containers deep the chain from a root container to an item may be: the root counts
/// as the first.
pub const NESTING_MAX: usize = 4;
/// The default capacity of a magazine, rounds.
pub const MAGAZINE_DEFAULT_CAPACITY: u32 = 30;

/// Whether `tag` is a tag: 1 to [`TAG_CHARS_MAX`] of `a-z`, `0-9`, `.`, `_` and `-`.
pub fn is_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= TAG_CHARS_MAX
        && tag.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn tag_error(ctx: Ctx, field: String, tag: &str) -> WorldError {
    let shown: String = tag.chars().take(TAG_CHARS_MAX + 8).collect();
    let nearest: String = shown
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(TAG_CHARS_MAX)
        .collect();
    let nearest = if nearest.is_empty() {
        "tag".to_owned()
    } else {
        nearest
    };
    ctx.invalid(
        field,
        format!("{shown:?}"),
        format!(
            "a tag is 1 to {TAG_CHARS_MAX} characters of a-z, 0-9, `.`, `_` and `-`, such as \
             {nearest:?}"
        ),
    )
}

pub(crate) fn check_tags(ctx: Ctx, field: &str, tags: &[String]) -> Result<(), WorldError> {
    if tags.len() > ITEM_TAGS_MAX {
        return Err(ctx.invalid(
            field.to_owned(),
            format!("{} tags", tags.len()),
            format!("at most {ITEM_TAGS_MAX} tags"),
        ));
    }
    for (i, tag) in tags.iter().enumerate() {
        if !is_tag(tag) {
            return Err(tag_error(ctx, format!("{field}[{i}]"), tag));
        }
        if tags.iter().take(i).any(|t| t == tag) {
            return Err(ctx.invalid(
                format!("{field}[{i}]"),
                format!("{tag:?}"),
                "a tag is listed more than once; list each tag once",
            ));
        }
    }
    Ok(())
}

fn is_zero_f(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// How long an item takes to bring to the hands and to put away (only for items a weapon slot
/// holds).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ItemHold {
    /// Seconds to bring it to the hands, 0 to 30. Default 0.5.
    pub draw_s: f64,
    /// Seconds to put it away, 0 to 30. Default 0.5.
    pub holster_s: f64,
}

impl Default for ItemHold {
    fn default() -> Self {
        ItemHold {
            draw_s: HOLD_DEFAULT_S,
            holster_s: HOLD_DEFAULT_S,
        }
    }
}

/// What a thing is as something to carry: its mass and volume, its tags and how it stacks. An
/// item definition is a prefab with this component; an instance differs from it by overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    /// The item's own mass per unit, kilograms, 0 to 10000. Its contents are added.
    pub mass_kg: f64,
    /// The space one unit takes in a slot, litres, 0 to 10000; fixed, also when it holds things.
    pub volume_l: f64,
    /// Free labels that accept rules match: at most 32, each 1 to 64 of `a-z 0-9 . _ -`.
    pub tags: Vec<String>,
    /// 1 for a single item; more for what stacks (loose rounds, bandages), at most 100000.
    pub stack_max: u32,
    /// How many units this instance is, 1 to `stack_max`. Mass and volume are per unit.
    pub count: u32,
    /// A pack image for a HUD or a screen, a relative path; null for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// How long it takes to draw and to put away, for items a weapon slot holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<ItemHold>,
    /// The prompt of the item lying on the ground: what a character that reaches it may
    /// `interact` with (`pick up`); left out or empty: the item is no interactable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pickup_prompt: Option<String>,
    /// Whether the inventory screen starts with this item's slots folded: one row with its name
    /// and a count of what it holds, until a press unfolds it. For an item that is also a
    /// container and sits inside one. `true`: folded until unfolded; `false`: its slots show
    /// from the start, and a press folds it. Left out: `true`, the engine's default. How a
    /// person looks at it, so the fold itself is the window's state, never the world's
    /// (`docs/design/ui.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starts_folded: Option<bool>,
    /// What goes off a time after the item left a hand ([`Fuze`], `docs/design/burst.md`); left
    /// out, nothing does. Only for a single item: `stack_max` 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuze: Option<Box<Fuze>>,
    /// A view of its own to look through while the item is in the hands, the data an
    /// attachment declares as `held_view` ([`crate::held_view`]; binoculars, a compass): the
    /// same type, the same checks, named `item.held_view.*` in an error. Taken in the hand
    /// from a weapon slot, the item is raised by `raise_held` and its compass lies on the map,
    /// as a mount's view is (`docs/design/held-weapon.md`, *Held view*). `None`: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_view: Option<HeldView>,
}

impl Default for Item {
    /// Weightless, without volume and tags, a single unit.
    fn default() -> Self {
        Item {
            mass_kg: 0.0,
            volume_l: 0.0,
            tags: Vec::new(),
            stack_max: 1,
            count: 1,
            icon: None,
            hold: None,
            pickup_prompt: None,
            starts_folded: None,
            fuze: None,
            held_view: None,
        }
    }
}

impl Item {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "item.mass_kg",
            self.mass_kg,
            0.0,
            ITEM_MASS_MAX_KG,
            " kilograms",
        )?;
        ctx.range(
            "item.volume_l",
            self.volume_l,
            0.0,
            ITEM_VOLUME_MAX_L,
            " litres",
        )?;
        check_tags(ctx, "item.tags", &self.tags)?;
        if !(1..=STACK_MAX).contains(&self.stack_max) {
            return Err(ctx.invalid(
                "item.stack_max",
                self.stack_max,
                format!("it must be a whole number from 1 to {STACK_MAX}"),
            ));
        }
        if self.count < 1 || self.count > self.stack_max {
            return Err(ctx.invalid(
                "item.count",
                self.count,
                format!(
                    "it must be a whole number from 1 to the stack_max, {}",
                    self.stack_max
                ),
            ));
        }
        if let Some(icon) = &self.icon
            && !is_asset_path(icon)
        {
            return Err(ctx.invalid(
                "item.icon",
                format!("{icon:?}"),
                "a relative pack path such as \"ui/icons/item.png\", or null for none",
            ));
        }
        if let Some(prompt) = &self.pickup_prompt {
            ctx.text("item.pickup_prompt", prompt, MAX_TEXT_CHARS)?;
        }
        if let Some(hold) = &self.hold {
            ctx.range("item.hold.draw_s", hold.draw_s, 0.0, HOLD_MAX_S, " seconds")?;
            ctx.range(
                "item.hold.holster_s",
                hold.holster_s,
                0.0,
                HOLD_MAX_S,
                " seconds",
            )?;
        }
        if let Some(fuze) = &self.fuze {
            if self.stack_max != 1 {
                return Err(ctx.invalid(
                    "item.stack_max",
                    self.stack_max,
                    "it must be 1 for an item with a `fuze`: each runs down on its own",
                ));
            }
            fuze.check(ctx, "item.fuze")?;
        }
        if let Some(view) = &self.held_view {
            view.validate(ctx, "item")?;
        }
        Ok(())
    }

    /// Whether the item has `tag`.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    /// Whether the inventory screen starts with this item's slots folded: what `starts_folded`
    /// says, else the engine's default, folded.
    pub fn folds_at_start(&self) -> bool {
        self.starts_folded.unwrap_or(true)
    }
}

/// The least side of the box an item is as a rigid body, metres: an item without a volume
/// falls and lands as a small cube, never as nothing.
pub const ITEM_BOX_MIN_M: f64 = 0.01;
/// The most side of the box an item is as a rigid body, metres: an item of a huge volume
/// falls as a crate-sized box.
pub const ITEM_BOX_MAX_M: f64 = 2.0;

/// The collider of an item without a `shape` and without a `model`, as a rigid body takes it
/// (`docs/design/inventory.md`, *A dropped item falls*): a cube of the item's volume
/// ([`Item::volume_l`], per unit), its side from [`ITEM_BOX_MIN_M`] to [`ITEM_BOX_MAX_M`],
/// sized by the entity's `scale` and standing on the entity's base, in metres in the entity's
/// frame. One place for what the simulation builds the body from and for the volume the
/// document checks a body's default mass against.
pub fn item_collider(item: &Item, scale: crate::Scale) -> (crate::ShapeCollider, [f64; 3]) {
    use gamecraft_math::Portable;
    let litres = if item.volume_l.is_finite() && item.volume_l > 0.0 {
        item.volume_l
    } else {
        0.0
    };
    let side = (litres / 1000.0)
        .pcbrt()
        .clamp(ITEM_BOX_MIN_M, ITEM_BOX_MAX_M);
    let [sx, sy, sz] = scale.times([side; 3]);
    let half = [sx / 2.0, sy / 2.0, sz / 2.0];
    (crate::ShapeCollider::Cuboid { half }, [0.0, half[1], 0.0])
}

/// How a magazine feeds its rounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// A box magazine. The default.
    #[default]
    Magazine,
    /// A belt.
    Belt,
}

impl Feed {
    fn is_magazine(&self) -> bool {
        matches!(self, Feed::Magazine)
    }
}

/// The ordered rounds of a magazine or a belt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Magazine {
    /// How many rounds it holds when full, 1 to 100000. Default 30.
    pub capacity: u32,
    /// The firing order as a run-length list: the first entry fires first; the sum of the `n`
    /// never exceeds `capacity`; an empty magazine has `[]`. Left out: the magazine is filled
    /// from `pattern` when there is one (what a spawn writes into the instance), else empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<Vec<AmmoRun>>,
    /// `magazine` or `belt`. Default `magazine`.
    #[serde(skip_serializing_if = "Feed::is_magazine")]
    pub feed: Feed,
    /// A pattern repeated to fill `capacity`, expanded into `rounds` at spawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Vec<AmmoRun>>,
}

impl Default for Magazine {
    fn default() -> Self {
        Magazine {
            capacity: MAGAZINE_DEFAULT_CAPACITY,
            rounds: None,
            feed: Feed::Magazine,
            pattern: None,
        }
    }
}

/// The sum of the `n` of `runs`, `None` when it does not fit a `u64`.
fn total(runs: &[AmmoRun]) -> Option<u64> {
    runs.iter()
        .try_fold(0u64, |sum, run| sum.checked_add(u64::from(run.n)))
}

fn check_runs(
    ctx: Ctx,
    field: &str,
    runs: &[AmmoRun],
    capacity: u32,
    must_fill: bool,
) -> Result<(), WorldError> {
    if must_fill && runs.is_empty() {
        return Err(ctx.invalid(
            field.to_owned(),
            "empty",
            "a pattern lists at least one run, such as [{\"ammo\": \"ball\", \"n\": 1}]",
        ));
    }
    if runs.len() > capacity as usize {
        return Err(ctx.invalid(
            field.to_owned(),
            format!("{} runs", runs.len()),
            format!("at most {capacity} runs, one per round of the capacity"),
        ));
    }
    for (i, run) in runs.iter().enumerate() {
        ctx.id(format!("{field}[{i}].ammo"), &run.ammo)?;
        if run.n < 1 || run.n > capacity {
            return Err(ctx.invalid(
                format!("{field}[{i}].n"),
                run.n,
                format!("a whole number from 1 to the capacity, {capacity}"),
            ));
        }
    }
    if !must_fill && total(runs).is_none_or(|sum| sum > u64::from(capacity)) {
        return Err(ctx.invalid(
            field.to_owned(),
            format!(
                "{} rounds",
                total(runs).map_or("too many".to_owned(), |s| s.to_string())
            ),
            format!("the rounds may not exceed the capacity, {capacity}"),
        ));
    }
    Ok(())
}

impl Magazine {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !(1..=MAGAZINE_MAX).contains(&self.capacity) {
            return Err(ctx.invalid(
                "magazine.capacity",
                self.capacity,
                format!("a whole number of rounds from 1 to {MAGAZINE_MAX}"),
            ));
        }
        if let Some(rounds) = &self.rounds {
            check_runs(ctx, "magazine.rounds", rounds, self.capacity, false)?;
        }
        if let Some(pattern) = &self.pattern {
            check_runs(ctx, "magazine.pattern", pattern, self.capacity, true)?;
        }
        Ok(())
    }

    /// The rounds in firing order, as written: `rounds` when given; else the pattern repeated
    /// to the capacity; else none. Adjacent runs of one ammunition are one run.
    pub fn effective_rounds(&self) -> Vec<AmmoRun> {
        match (&self.rounds, &self.pattern) {
            (Some(rounds), _) => rounds.clone(),
            (None, Some(pattern)) => expand_pattern(pattern, self.capacity),
            (None, None) => Vec::new(),
        }
    }

    /// How many rounds it holds.
    pub fn round_count(&self) -> u64 {
        self.effective_rounds().iter().map(|r| u64::from(r.n)).sum()
    }

    /// [`Magazine::round_top`] by reference, for a caller that keeps the magazine borrowed.
    pub fn round_top_str(&self) -> Option<&str> {
        match (&self.rounds, &self.pattern) {
            (Some(rounds), _) => rounds.first().map(|r| r.ammo.as_str()),
            (None, Some(pattern)) => pattern.first().map(|r| r.ammo.as_str()),
            (None, None) => None,
        }
    }

    /// The ammunition of the round that fires first; `None` when empty.
    pub fn round_top(&self) -> Option<String> {
        match (&self.rounds, &self.pattern) {
            (Some(rounds), _) => rounds.first().map(|r| r.ammo.clone()),
            (None, Some(pattern)) => pattern.first().map(|r| r.ammo.clone()),
            (None, None) => None,
        }
    }
}

/// `pattern` repeated until `capacity` rounds are listed (the last repeat cut short), with
/// adjacent runs of one ammunition joined.
pub fn expand_pattern(pattern: &[AmmoRun], capacity: u32) -> Vec<AmmoRun> {
    let mut out: Vec<AmmoRun> = Vec::new();
    let mut left = u64::from(capacity);
    'fill: while left > 0 {
        let before = left;
        for run in pattern {
            let take = u64::from(run.n).min(left);
            if take == 0 {
                continue;
            }
            let n = u32::try_from(take).unwrap_or(u32::MAX);
            match out.last_mut() {
                Some(last) if last.ammo == run.ammo => last.n = last.n.saturating_add(n),
                _ => out.push(AmmoRun {
                    ammo: run.ammo.clone(),
                    n,
                }),
            }
            left -= take;
            if left == 0 {
                break 'fill;
            }
        }
        // A pattern of nothing would never fill: stop.
        if left == before {
            break;
        }
    }
    out
}

/// Which items a slot accepts, by tag: every tag of `all`, at least one of `any` (when it
/// lists any) and none of `none`. `{}` accepts everything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AcceptRule {
    /// The item must have every one of these tags.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<String>,
    /// The item must have at least one of these tags (no check when the list is empty).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<String>,
    /// The item must have none of these tags.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub none: Vec<String>,
}

impl AcceptRule {
    /// Whether an item with `tags` matches.
    pub fn accepts(&self, tags: &[String]) -> bool {
        let has = |t: &String| tags.contains(t);
        self.all.iter().all(has)
            && (self.any.is_empty() || self.any.iter().any(has))
            && !self.none.iter().any(has)
    }

    /// The rule as a short sentence for an error: `all [a, b], any [c], none [d]`; `anything`
    /// for `{}`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        for (name, tags) in [("all", &self.all), ("any", &self.any), ("none", &self.none)] {
            if !tags.is_empty() {
                parts.push(format!("{name} [{}]", tags.join(", ")));
            }
        }
        if parts.is_empty() {
            "anything".to_owned()
        } else {
            parts.join(", ")
        }
    }

    fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        check_tags(ctx, &format!("{field}.all"), &self.all)?;
        check_tags(ctx, &format!("{field}.any"), &self.any)?;
        check_tags(ctx, &format!("{field}.none"), &self.none)
    }
}

/// Who may take things out of a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lootable {
    /// Nobody else.
    Never,
    /// Others, while the owner's health is down (the default of a character).
    Down,
    /// Always (a crate, a vehicle's boot).
    Always,
}

/// Whether a container's stock runs out ([`Container::stock`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stock {
    /// Taking an item out moves it: there is what there is. The default.
    #[default]
    Limited,
    /// Taking an item out lands a copy of it and of everything it holds, and the original
    /// stays in its slot: a supply crate, a shop (`docs/design/inventory.md`, *Endless
    /// stock*).
    Endless,
}

impl Stock {
    fn is_limited(&self) -> bool {
        matches!(self, Stock::Limited)
    }

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Stock::Limited => "limited",
            Stock::Endless => "endless",
        }
    }
}

/// One named place in a container.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// Unique in the container, a tag: 1 to 64 of `a-z 0-9 . _ -`.
    pub name: String,
    /// Which items it accepts. Default `{}`: everything.
    #[serde(default, skip_serializing_if = "is_open")]
    pub accepts: AcceptRule,
    /// Most units (a stack counts `count`) it holds; left out: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_count: Option<u32>,
    /// Most litres it holds, the items' own volumes added; left out: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_volume_l: Option<f64>,
    /// Most kilograms it holds, the items' carried masses (contents included) added; left out:
    /// no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_mass_kg: Option<f64>,
    /// Seconds a character needs to put in or take out one item. Default 0.
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub access_s: f64,
    /// Whether the item in it is worn. Default false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub worn: bool,
    /// 1 to 8: a weapon slot bound to the input `weapon_slot_<n>`. Left out: not one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_key: Option<u8>,
    /// Whether a screen leaves it out (a magazine well, a chamber). Default false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Whether another character may take the item of this worn slot off a body, or put one
    /// on it (`lootable` allowing): left out, one loots the pouches and not the vest. Only
    /// worn slots read it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub lootable_slot: bool,
    /// The ids of the items in it, in order: where an item is. Instance data; left out when
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EntityId>,
}

fn is_open(rule: &AcceptRule) -> bool {
    *rule == AcceptRule::default()
}

impl Slot {
    /// An empty slot named `name` that accepts everything, without limits.
    pub fn named(name: &str) -> Slot {
        Slot {
            name: name.to_owned(),
            accepts: AcceptRule::default(),
            max_count: None,
            max_volume_l: None,
            max_mass_kg: None,
            access_s: 0.0,
            worn: false,
            weapon_key: None,
            hidden: false,
            lootable_slot: false,
            items: Vec::new(),
        }
    }
}

/// Named slots that hold items: a worn vest, a backpack, a crate, a character's body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Container {
    /// The slots, at most 64, names unique. Default none.
    pub slots: Vec<Slot>,
    /// Who may take things out: `never`, `down` or `always`. Left out: `never` (the default of
    /// a character is `down`, which the transfer commands of a later slice read).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lootable: Option<Lootable>,
    /// Whether its stock runs out ([`Stock`]): `limited` (the default: taking an item out
    /// moves it) or `endless` (taking one out lands a copy of it and of everything it holds,
    /// and the original stays in its slot; `docs/design/inventory.md`, *Endless stock*).
    /// Written only when it is not `limited`, so a world without it keeps its text and its
    /// hash.
    #[serde(skip_serializing_if = "Stock::is_limited")]
    pub stock: Stock,
    /// The weapon slot whose item is in the hands, by name: held is a state, not a place, the
    /// item stays in its slot. Left out: empty hands. The simulation moves it when a switch
    /// ends. Names a slot with a `weapon_key`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// The slots a reload takes a magazine from, searched in this order (a vest's magazine
    /// pouches, never the assault pack): each is a slot name, looked up in this container and
    /// then in the containers of the items in its slots (a worn vest). Default none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reload_from: Vec<String>,
    /// What a reload does with the magazine it took out when it is empty: `drop` (to the
    /// ground, the default) or `keep` (back into a slot like any other). Written only when
    /// it is not `drop`.
    #[serde(skip_serializing_if = "ReloadEmpty::is_drop")]
    pub reload_empty: ReloadEmpty,
    /// The prompt of a down character whose container is lootable, or of a lootable container
    /// lying about: what a character that reaches it may `interact` with (`search`); left out
    /// or empty: it is no interactable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loot_prompt: Option<String>,
    /// The slots a pick up without a target slot tries, in order; left out: every slot in
    /// the order the container lists them. Each name is a slot of this container or of a
    /// container worn in its slots (a pack's `main`), found by
    /// [`World::slots_named_in_tree`]; a name whose slot is not worn now is skipped, so a pack
    /// taken off simply drops out and the next name is tried.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pickup_order: Vec<String>,
}

/// What a reload does with an empty magazine ([`Container::reload_empty`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReloadEmpty {
    /// It falls to the ground. The default.
    #[default]
    Drop,
    /// It goes back into a slot, like a magazine with rounds left.
    Keep,
}

impl ReloadEmpty {
    fn is_drop(&self) -> bool {
        matches!(self, ReloadEmpty::Drop)
    }

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ReloadEmpty::Drop => "drop",
            ReloadEmpty::Keep => "keep",
        }
    }
}

impl Container {
    /// Whether any slot is a weapon slot (has a `weapon_key`).
    pub fn has_weapon_slots(&self) -> bool {
        self.slots.iter().any(|s| s.weapon_key.is_some())
    }

    /// The weapon slots in key order: each slot with a `weapon_key`, by that key.
    pub fn weapon_slots(&self) -> Vec<&Slot> {
        let mut slots: Vec<&Slot> = self
            .slots
            .iter()
            .filter(|s| s.weapon_key.is_some())
            .collect();
        slots.sort_by_key(|s| s.weapon_key);
        slots
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.slots.len() > SLOTS_MAX {
            return Err(ctx.invalid(
                "container.slots",
                format!("{} slots", self.slots.len()),
                format!("a container has at most {SLOTS_MAX} slots"),
            ));
        }
        if let Some(prompt) = &self.loot_prompt {
            ctx.text("container.loot_prompt", prompt, MAX_TEXT_CHARS)?;
        }
        if self.pickup_order.len() > SLOTS_MAX {
            return Err(ctx.invalid(
                "container.pickup_order",
                format!("{} names", self.pickup_order.len()),
                format!("at most {SLOTS_MAX} slot names"),
            ));
        }
        // Whether a name is a slot (of this container, of one worn in its slots, or of another
        // container of the world) is checked where the world is known (`World::check_pickup_order`).
        for (i, name) in self.pickup_order.iter().enumerate() {
            if !is_tag(name) {
                return Err(tag_error(ctx, format!("container.pickup_order[{i}]"), name));
            }
            if self.pickup_order.iter().take(i).any(|n| n == name) {
                return Err(ctx.invalid(
                    format!("container.pickup_order[{i}]"),
                    format!("{name:?}"),
                    "a slot is listed more than once; list each slot once",
                ));
            }
        }
        let mut names: BTreeSet<&str> = BTreeSet::new();
        let mut keys: BTreeSet<u8> = BTreeSet::new();
        let mut listed: BTreeSet<EntityId> = BTreeSet::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let at = format!("container.slots[{i}]");
            if !is_tag(&slot.name) {
                return Err(tag_error(ctx, format!("{at}.name"), &slot.name));
            }
            if !names.insert(slot.name.as_str()) {
                return Err(ctx.invalid(
                    format!("{at}.name"),
                    format!("{:?}", slot.name),
                    "a slot name is used by more than one slot of the container; give each \
                     slot its own name",
                ));
            }
            slot.accepts.validate(ctx, &format!("{at}.accepts"))?;
            if let Some(n) = slot.max_count
                && !(1..=SLOT_COUNT_MAX).contains(&n)
            {
                return Err(ctx.invalid(
                    format!("{at}.max_count"),
                    n,
                    format!("a whole number from 1 to {SLOT_COUNT_MAX}, or null for no limit"),
                ));
            }
            for (field, limit, unit) in [
                ("max_volume_l", slot.max_volume_l, " litres"),
                ("max_mass_kg", slot.max_mass_kg, " kilograms"),
            ] {
                if let Some(v) = limit {
                    ctx.range(format!("{at}.{field}"), v, 0.0, SLOT_CAPACITY_MAX, unit)?;
                }
            }
            ctx.range(
                format!("{at}.access_s"),
                slot.access_s,
                0.0,
                ACCESS_MAX_S,
                " seconds",
            )?;
            if let Some(key) = slot.weapon_key {
                if !(1..=8).contains(&key) {
                    return Err(ctx.invalid(
                        format!("{at}.weapon_key"),
                        key,
                        "a whole number from 1 to 8, or null for a slot that is no weapon slot",
                    ));
                }
                if !keys.insert(key) {
                    return Err(ctx.invalid(
                        format!("{at}.weapon_key"),
                        key,
                        "another slot of the container has this weapon key; give each weapon \
                         slot its own",
                    ));
                }
            }
            for (j, item) in slot.items.iter().enumerate() {
                if !listed.insert(*item) {
                    return Err(ctx.invalid(
                        format!("{at}.items[{j}]"),
                        item,
                        "the item is listed more than once in the container; an item is in one \
                         place at a time",
                    ));
                }
            }
            if slot.items.len() > SLOT_COUNT_MAX as usize {
                return Err(ctx.invalid(
                    format!("{at}.items"),
                    format!("{} items", slot.items.len()),
                    format!("a slot lists at most {SLOT_COUNT_MAX} items"),
                ));
            }
        }
        if let Some(held) = &self.held
            && !self
                .slot(held)
                .is_some_and(|slot| slot.weapon_key.is_some())
        {
            return Err(ctx.invalid(
                "container.held",
                format!("{held:?}"),
                "the name of a weapon slot of the container (a slot with a `weapon_key`), or \
                 null for empty hands",
            ));
        }
        if self.reload_from.len() > SLOTS_MAX {
            return Err(ctx.invalid(
                "container.reload_from",
                format!("{} slots", self.reload_from.len()),
                format!("at most {SLOTS_MAX} slot names"),
            ));
        }
        for (i, name) in self.reload_from.iter().enumerate() {
            if !is_tag(name) {
                return Err(tag_error(ctx, format!("container.reload_from[{i}]"), name));
            }
            if self.reload_from.iter().take(i).any(|before| before == name) {
                return Err(ctx.invalid(
                    format!("container.reload_from[{i}]"),
                    format!("{name:?}"),
                    "a slot is named once; remove the repeat",
                ));
            }
        }
        Ok(())
    }

    /// The slot named `name`.
    pub fn slot(&self, name: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.name == name)
    }

    /// Every item id in the container, in slot order then index.
    pub fn items(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.slots.iter().flat_map(|s| s.items.iter().copied())
    }
}
