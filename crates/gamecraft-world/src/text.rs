//! The document's text in pieces, one per entity written on its own.
//!
//! [`World::to_json_unchecked`] writes the whole document. A simulation takes the hash of that
//! text of the running world after every World command of the game master, and writing a
//! large world again for each costs the world each time (`gamecraft_sim::Sim::replace_world`).
//! A [`Text`] is the same text, cut where the entities are: what comes before them, one piece
//! per entity, and what comes after. [`Text::update`] keeps every piece of the entities a
//! change did not touch and writes the others, so a change to a few entities costs those few.
//!
//! The text is what the one writer of the format gives, byte for byte: the pieces are cut
//! from what it wrote, and a piece written again is its entity's file at the indent of the
//! array's items (the lines of the pretty format after the first, four spaces in).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::instance::{Lookup, Written};
use crate::limits::MAX_HIERARCHY_DEPTH;
use crate::world::Seen;
use crate::{Changes, Entity, EntityId, World, WorldError};

/// How an entity is read where a text is written of it: as the world holds it
/// ([`as_is`]), or as a caller sees it. A simulation hashes its characters at rest, wherever
/// they stand.
pub type Still<'a> = &'a (dyn for<'e> Fn(&'e Entity) -> Cow<'e, Entity> + 'a);

/// The entity as the world holds it.
pub fn as_is(e: &Entity) -> Cow<'_, Entity> {
    Cow::Borrowed(e)
}

/// The document's text as [`World::to_json_unchecked`] writes it, in pieces (the module).
#[derive(Clone, Debug)]
pub struct Text {
    text: String,
    /// The piece of every entity written on its own, in id order.
    pieces: Vec<Piece>,
    /// Which entities are written inside their instance and what each instance says of its
    /// children (`instance.rs`).
    plan: Written,
    /// How many pieces the last making or [`Text::update`] wrote.
    written: usize,
    /// Whether the environment is written without the wetness of the ground:
    /// [`Text::of_without_wetness`].
    without_wetness: bool,
}

thread_local! {
    /// Bytes of text written on this thread ([`text_bytes_written`]).
    static BYTES_WRITTEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many bytes of a document's text in pieces were written on this thread since it
/// started: the pieces and the frame a [`Text`] was made of or brought up to date with, and
/// the text put together in one piece. A measure for tests that assert a change costs the
/// text of what changed and not of the world (AGENTS.md rule 18); it is not part of any
/// state.
pub fn text_bytes_written() -> u64 {
    BYTES_WRITTEN.with(std::cell::Cell::get)
}

/// Counts `n` bytes of text written.
fn wrote(n: usize) {
    BYTES_WRITTEN.with(|bytes| bytes.set(bytes.get().saturating_add(n as u64)));
}

/// Where an entity's piece is in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    id: EntityId,
    start: usize,
    end: usize,
}

/// What the line that opens the `entities` array in the document's text starts with.
const OPEN: &str = "  \"entities\": ";
/// The indent of the array's items: a piece starts right after it, at the entity's opening
/// brace.
const ITEM_INDENT: &str = "    ";

/// Where the entities are in a document's text: the byte after the `[` of the array, the
/// bytes of every piece, and the byte of the `]` that closes it (with no entity in it, the
/// same as the first).
#[derive(Debug, PartialEq, Eq)]
struct Cut {
    items: usize,
    pieces: Vec<(usize, usize)>,
    close: usize,
}

/// The text is not as the writer of the format writes it.
fn not_written() -> WorldError {
    WorldError::Serialize {
        message: "the document's text does not hold its `entities` array as it was \
                  written"
            .to_string(),
    }
}

/// Cuts the document's text `text` where its entities are. A piece starts after the line
/// `    {` (the entity's opening brace at the indent of the array's items) and ends after
/// its line `    }`: the lines of the pretty format are structural, since a string never
/// holds a line break.
fn cut(text: &str) -> Result<Cut, WorldError> {
    let (mut items, mut close) = (None, None);
    let mut pieces = Vec::new();
    let mut open = None;
    let mut start: usize = 0;
    for line in text.split('\n') {
        let at: usize = start;
        start = start.saturating_add(line.len().saturating_add(1));
        match (items, close) {
            (None, _) => {
                // With entities the array opens and the first follows on the next line; with
                // none it closes on the same line (`[]`, and a comma when more follows).
                if let Some(rest) = line.strip_prefix(OPEN)
                    && (rest.starts_with('['))
                {
                    items = Some(at.saturating_add(OPEN.len().saturating_add(1)));
                    if rest.starts_with("[]") {
                        close = items;
                    }
                }
            }
            (Some(_), None) => match line {
                "    {" => open = Some(at.saturating_add(ITEM_INDENT.len())),
                "    }" | "    }," => {
                    let from = open.take().ok_or_else(not_written)?;
                    pieces.push((from, at.saturating_add("    }".len())));
                }
                "  ]" | "  ]," => close = Some(at.saturating_add("  ]".len())),
                _ => {}
            },
            (Some(_), Some(_)) => break,
        }
    }
    if open.is_some() {
        return Err(not_written());
    }
    Ok(Cut {
        items: items.ok_or_else(not_written)?,
        pieces,
        close: close.ok_or_else(not_written)?,
    })
}

/// The piece of `e` (as `view` sees it): its file as serde_json writes it, at the indent of
/// the array's items.
fn piece(
    world: &World,
    lookup: &Lookup<'_>,
    plan: &Written,
    view: Seen<'_, '_>,
    e: &Entity,
) -> Result<String, WorldError> {
    let file = world.entity_file(lookup, plan, view, e);
    let own = serde_json::to_string_pretty(&file).map_err(|e| WorldError::Serialize {
        message: e.to_string(),
    })?;
    let mut out = String::with_capacity(own.len().saturating_add(own.len() / 8));
    for (i, line) in own.split('\n').enumerate() {
        if i > 0 {
            out.push_str("\n    ");
        }
        out.push_str(line);
    }
    Ok(out)
}

/// The entities of `world` as `still` sees them.
fn seen<'w>(
    world: &'w World,
    still: &'w (dyn for<'e> Fn(&'e Entity) -> Cow<'e, Entity> + 'w),
) -> impl Fn(EntityId) -> Option<Cow<'w, Entity>> + 'w {
    move |id| world.entity(id).map(still)
}

impl World {
    /// The document's text in pieces ([`Text`]), as [`World::to_json_unchecked`] writes it.
    /// For the same world seen another way, [`Text::of`].
    pub fn text(&self) -> Result<Text, WorldError> {
        Text::of(self, &as_is)
    }
}

impl Text {
    /// The text of `world`, its entities as `still` sees them, in pieces ([`World::text`]
    /// for the world as it is).
    pub fn of(world: &World, still: Still<'_>) -> Result<Text, WorldError> {
        Text::made(world, still, false)
    }

    /// [`Text::of`] with the environment written without the wetness of the ground
    /// ([`crate::Environment::wetness`]): the text a simulation takes its static hash of. The
    /// wetness is state the ticks write, hashed apart, each tick, only while the ground is
    /// not as wet as it rains; in this text a world that says it and one that says nothing
    /// of it are the same, and so are two worlds whose ground has become as wet as the rain
    /// from different starts. Everything else is as [`Text::of`] writes it.
    pub fn of_without_wetness(world: &World, still: Still<'_>) -> Result<Text, WorldError> {
        Text::made(world, still, true)
    }

    /// [`Text::of`] and [`Text::of_without_wetness`].
    fn made(world: &World, still: Still<'_>, without_wetness: bool) -> Result<Text, WorldError> {
        let (lookup, plan) = world.instances()?;
        let text = world.write_as(&seen(world, still), &lookup, &plan, without_wetness)?;
        let cut = cut(&text)?;
        // The pieces are the entities written on their own, in id order.
        let on_their_own = world.entities().filter(|e| !plan.absorbed.contains(&e.id));
        if on_their_own.count() != cut.pieces.len() {
            return Err(not_written());
        }
        let pieces: Vec<Piece> = world
            .entities()
            .filter(|e| !plan.absorbed.contains(&e.id))
            .zip(cut.pieces)
            .map(|(e, (start, end))| Piece {
                id: e.id,
                start,
                end,
            })
            .collect();
        let written = pieces.len();
        wrote(text.len());
        Ok(Text {
            text,
            pieces,
            plan,
            written,
            without_wetness,
        })
    }

    /// Brings the text from the world it is as (`before`: the world it was made for by
    /// [`Text::of`] or the last update) to `world`, which differs from it by `changes`
    /// ([`World::changes_since`] of the two; a change it cannot list is not allowed here:
    /// make the text again with [`Text::of`]). The pieces of the entities the change did not
    /// touch are kept, the others are written again, and what is not an entity is written
    /// again. The result is the text [`Text::of`] gives for `world`.
    ///
    /// `before` is the world the text is as, not any earlier or later version of it: a piece
    /// is kept because its entity is the very same in `before` and in `world`.
    ///
    /// A change reaches further than the entities it touched: an instance writes what differs
    /// in its children, so the instances above a touched entity (in either world) are written
    /// again too, and their children are told again from those the prefab places: one that
    /// came to stand on its own is written, one that came to be written inside its instance
    /// loses its piece.
    pub fn update(
        &mut self,
        before: &World,
        world: &World,
        changes: &Changes,
        still: Still<'_>,
    ) -> Result<(), WorldError> {
        let lookup = Lookup::new(&world.prefabs)?;
        let touched = changes.touched();
        let mut affected: BTreeSet<EntityId> = touched.iter().copied().collect();
        for id in &touched {
            for w in [before, world] {
                let mut above = w.entity(*id).and_then(|e| e.parent);
                for _ in 0..=MAX_HIERARCHY_DEPTH {
                    let Some(parent) = above else {
                        break;
                    };
                    affected.insert(parent);
                    above = w.entity(parent).and_then(|e| e.parent);
                }
            }
        }
        // The instances among them claim their children again. Their children are found by
        // one walk over the entities, which reads their `parent` only: a world of plain
        // entities has none to find and is not walked.
        let instances: Vec<EntityId> = affected
            .iter()
            .copied()
            .filter(|&id| {
                self.plan.has(id)
                    || world
                        .entity(id)
                        .is_some_and(|e| lookup.of(e).is_some_and(|p| !p.children.is_empty()))
            })
            .collect();
        let (alone, inside) = if instances.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
            for e in world.entities() {
                if let Some(parent) = e.parent
                    && instances.binary_search(&parent).is_ok()
                {
                    children.entry(parent).or_default().push(e.id);
                }
            }
            self.plan.reclaim(
                &lookup,
                &world.entities,
                instances.iter().map(|&id| {
                    (
                        id,
                        world.entity(id),
                        children.remove(&id).unwrap_or_default(),
                    )
                }),
            )
        };
        // Written again: what the change touched and what came to stand on its own. Gone:
        // what was removed and what came to be written inside its instance.
        let rewrite: BTreeSet<EntityId> = affected.iter().copied().chain(alone).collect();
        let gone: BTreeSet<EntityId> = changes.removed.iter().copied().chain(inside).collect();
        let view = seen(world, still);
        let mut fresh = Vec::new();
        for &id in &rewrite {
            if self.plan.absorbed.contains(&id) {
                continue;
            }
            let Some(e) = world.entity(id) else {
                continue;
            };
            fresh.push((id, piece(world, &lookup, &self.plan, &view, &still(e))?));
        }
        let written = fresh.len();
        // What is not an entity is the world's own: written again (as this text writes the
        // environment: with the wetness of the ground, or without).
        let frame = world.frame_as(self.plan.derived, self.without_wetness)?;
        let frame_at = cut(&frame)?;
        let head = frame.get(..frame_at.items).ok_or_else(not_written)?;
        let tail = frame.get(frame_at.close..).ok_or_else(not_written)?;
        let mut text = String::with_capacity(
            self.text
                .len()
                .saturating_add(fresh.iter().map(|(_, s)| s.len()).sum::<usize>()),
        );
        text.push_str(head);
        let kept: Vec<Piece> = self
            .pieces
            .iter()
            .copied()
            .filter(|p| !rewrite.contains(&p.id) && !gone.contains(&p.id))
            .collect();
        let mut kept = kept.into_iter().peekable();
        let mut fresh = fresh.into_iter().peekable();
        let mut pieces = Vec::with_capacity(kept.len().saturating_add(fresh.len()));
        loop {
            // The next piece is whichever comes first by id.
            let next = match (kept.peek().map(|p| p.id), fresh.peek().map(|(id, _)| *id)) {
                (None, None) => break,
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
            };
            if !pieces.is_empty() {
                text.push(',');
            }
            text.push_str("\n    ");
            let start = text.len();
            // A kept piece is its span of the old text; the others are new.
            let pushed = if kept.peek().is_some_and(|p| p.id == next) {
                kept.next()
                    .and_then(|p| self.text.get(p.start..p.end))
                    .map(|span| text.push_str(span))
            } else {
                fresh.next().map(|(_, s)| text.push_str(&s))
            };
            if pushed.is_none() {
                return Err(not_written());
            }
            pieces.push(Piece {
                id: next,
                start,
                end: text.len(),
            });
        }
        if !pieces.is_empty() {
            text.push_str("\n  ");
        }
        text.push_str(tail);
        wrote(text.len());
        self.text = text;
        self.pieces = pieces;
        self.written = written;
        Ok(())
    }

    /// The whole text, as [`World::to_json_unchecked`] gives it for the world (seen as the
    /// text was made).
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The text's length in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Whether the text is empty (it never is: a document has its format version).
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// How many pieces the last making or [`Text::update`] wrote: the work, for a caller
    /// that counts it (AGENTS.md rule 18).
    pub fn written(&self) -> usize {
        self.written
    }

    /// How many entities are written on their own.
    pub fn pieces(&self) -> usize {
        self.pieces.len()
    }
}
