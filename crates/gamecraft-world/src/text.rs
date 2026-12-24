//! The document's text in pieces, one per entity written on its own.
//!
//! [`World::to_json_unchecked`] writes the whole document. A simulation takes the hash of that
//! text of the running world after every World command of the game master, and writing a
//! large world again for each costs the world each time (`gamecraft_sim::Sim::replace_world`).
//! A [`Text`] is the same text, cut where the entities are: what comes before them, one piece
//! per entity, and what comes after. [`Text::update`] keeps every piece of the entities a
//! change did not touch and writes the others, so a change to a few entities costs those few:
//! the text is kept in those pieces, which the copies of a text share, and is put together
//! in one piece only for who asks for it ([`Text::as_str`]).
//!
//! The text is what the one writer of the format gives, byte for byte: the pieces are cut
//! from what it wrote, and a piece written again is its entity's file at the indent of the
//! array's items (the lines of the pretty format after the first, four spaces in).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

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
///
/// It is kept as what comes before the entities, one piece an entity and what comes after:
/// a copy shares them all, and [`Text::update`] writes what changed and leaves the rest
/// where it is, so neither costs the text. The text in one piece ([`Text::as_str`]) is put
/// together when somebody asks for it; who reads it once, to hash it, reads the pieces
/// ([`Text::for_each_chunk`]).
#[derive(Clone, Debug)]
pub struct Text {
    /// What comes before the entities, up to the `[` of their array, with it, in the three
    /// parts it is written again in: what comes before the prefabs, the prefabs (nothing
    /// when there are none), and from the field after them on.
    head: [Arc<str>; 3],
    /// What comes after them: from the `]` of their array.
    tail: Arc<str>,
    /// Whether the head and the tail say that an instance has children from its prefab.
    frame_derived: bool,
    /// The piece of every entity written on its own, in id order.
    pieces: Pieces,
    /// The bytes of the pieces together.
    bytes: usize,
    /// The length of the whole text, bytes.
    len: usize,
    /// Which entities are written inside their instance and what each instance says of its
    /// children (`instance.rs`).
    plan: Arc<Written>,
    /// How many pieces the last making or [`Text::update`] wrote.
    written: usize,
    /// Whether the environment is written without the wetness of the ground:
    /// [`Text::of_without_wetness`].
    without_wetness: bool,
    /// The text in one piece, once somebody asked for it.
    whole: OnceLock<String>,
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

/// How many pieces a run holds when the pieces are cut into runs.
const RUN: usize = 64;

/// A run of pieces, in id order: each with the entity it is the text of.
type Run = Vec<(EntityId, Arc<str>)>;

/// The pieces of the entities written on their own, in id order, in runs of about [`RUN`]
/// that a copy shares: a copy costs a reference count a run, and a change copies the run it
/// is in.
#[derive(Clone, Debug, Default)]
struct Pieces {
    runs: Vec<Arc<Run>>,
    count: usize,
}

impl Pieces {
    /// The pieces `sorted`, which are in id order.
    fn of(sorted: Vec<(EntityId, Arc<str>)>) -> Pieces {
        let count = sorted.len();
        let mut runs = Vec::with_capacity((count / RUN).saturating_add(1));
        let mut run = Vec::with_capacity(RUN.min(count));
        for piece in sorted {
            run.push(piece);
            if run.len() >= RUN {
                runs.push(Arc::new(std::mem::replace(
                    &mut run,
                    Vec::with_capacity(RUN),
                )));
            }
        }
        if !run.is_empty() {
            runs.push(Arc::new(run));
        }
        Pieces { runs, count }
    }

    /// Every piece, in id order.
    fn iter(&self) -> impl Iterator<Item = &(EntityId, Arc<str>)> {
        self.runs.iter().flat_map(|run| run.iter())
    }

    /// The run `id` is in, or would be in: the last one that starts at or before it, the
    /// first when none does.
    fn run_of(&self, id: EntityId) -> usize {
        self.runs
            .partition_point(|run| run.first().is_some_and(|(first, _)| *first <= id))
            .saturating_sub(1)
    }

    /// Puts `piece` where the piece of `id` is or belongs, and gives the one that was there.
    fn put(&mut self, id: EntityId, piece: Arc<str>) -> Option<Arc<str>> {
        let at = self.run_of(id);
        let Some(run) = self.runs.get_mut(at) else {
            self.runs.push(Arc::new(vec![(id, piece)]));
            self.count = self.count.saturating_add(1);
            return None;
        };
        let run = Arc::make_mut(run);
        match run.binary_search_by_key(&id, |(there, _)| *there) {
            Ok(i) => run
                .get_mut(i)
                .map(|(_, there)| std::mem::replace(there, piece)),
            Err(i) => {
                run.insert(i, (id, piece));
                self.count = self.count.saturating_add(1);
                if run.len() > RUN.saturating_mul(2) {
                    let rest = run.split_off(RUN);
                    self.runs.insert(at.saturating_add(1), Arc::new(rest));
                }
                None
            }
        }
    }

    /// Takes the piece of `id` out, when there is one.
    fn take(&mut self, id: EntityId) -> Option<Arc<str>> {
        let at = self.run_of(id);
        let run = self.runs.get_mut(at)?;
        let i = run.binary_search_by_key(&id, |(there, _)| *there).ok()?;
        let run = Arc::make_mut(run);
        let (_, piece) = run.remove(i);
        if run.is_empty() {
            self.runs.remove(at);
        }
        self.count = self.count.saturating_sub(1);
        Some(piece)
    }
}

/// What stands before every piece (after the comma that parts it from the one before) and
/// what stands after the last: the line breaks and indents of the pretty format.
const BEFORE_PIECE: &str = "\n    ";
const AFTER_PIECES: &str = "\n  ";

/// The line the field after the prefabs starts with: every document writes it, at the
/// indent of the document's own fields, where no line of a nested value starts.
const AFTER_PREFABS: &str = "\n  \"next_entity_id\": ";
/// The line the prefabs start with, when a document has any.
const PREFABS: &str = "\n  \"prefabs\": ";

/// A head (the document's text up to the `[` of its entities) in its three parts: before
/// the prefabs, the prefabs, and from the field after them on.
fn head_parts(head: &str) -> Result<[&str; 3], WorldError> {
    // The line break before a field is the end of the line before it.
    let after = head
        .find(AFTER_PREFABS)
        .map(|at| at.saturating_add(1))
        .ok_or_else(not_written)?;
    let prefabs = head
        .get(..after)
        .and_then(|before| before.find(PREFABS))
        .map_or(after, |at| at.saturating_add(1));
    Ok([
        head.get(..prefabs).ok_or_else(not_written)?,
        head.get(prefabs..after).ok_or_else(not_written)?,
        head.get(after..).ok_or_else(not_written)?,
    ])
}

/// The three parts of a head as shared strings.
fn shared(parts: [&str; 3]) -> [Arc<str>; 3] {
    parts.map(Arc::from)
}

/// How long the text of `pieces` pieces of `bytes` bytes together is, around a head and a
/// tail of `frame` bytes: every piece after its line break and indent, a comma between two,
/// and the line break before the array closes when it holds any.
fn length(frame: usize, pieces: usize, bytes: usize) -> usize {
    let around = match pieces {
        0 => 0,
        n => n
            .saturating_mul(BEFORE_PIECE.len())
            .saturating_add(n.saturating_sub(1))
            .saturating_add(AFTER_PIECES.len()),
    };
    frame.saturating_add(bytes).saturating_add(around)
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
        // Where the array closes: with no entity in it the cut names its `]`, else the byte
        // after it.
        let close = if cut.pieces.is_empty() {
            cut.close
        } else {
            cut.close.saturating_sub(1)
        };
        let head = text.get(..cut.items).ok_or_else(not_written)?;
        let tail = text.get(close..).ok_or_else(not_written)?;
        let mut pieces = Vec::with_capacity(cut.pieces.len());
        let mut bytes: usize = 0;
        for (e, (start, end)) in world
            .entities()
            .filter(|e| !plan.absorbed.contains(&e.id))
            .zip(cut.pieces)
        {
            let span = text.get(start..end).ok_or_else(not_written)?;
            bytes = bytes.saturating_add(span.len());
            pieces.push((e.id, Arc::from(span)));
        }
        // The pieces with what stands between them are the text the writer gave, to the
        // byte: its length says so here, and every test of this module compares the two.
        let len = length(head.len().saturating_add(tail.len()), pieces.len(), bytes);
        if len != text.len() || !tail.starts_with(']') {
            return Err(not_written());
        }
        wrote(len);
        let written = pieces.len();
        Ok(Text {
            head: shared(head_parts(head)?),
            tail: Arc::from(tail),
            frame_derived: plan.derived,
            pieces: Pieces::of(pieces),
            bytes,
            len,
            plan: Arc::new(plan),
            written,
            without_wetness,
            whole: OnceLock::new(),
        })
    }

    /// Brings the text from the world it is as (`before`: the world it was made for by
    /// [`Text::of`] or the last update) to `world`, which differs from it by `changes`
    /// ([`World::changes_since`] of the two; a change it cannot list is not allowed here:
    /// make the text again with [`Text::of`]). The pieces of the entities the change did not
    /// touch are kept where they are, the others are written again; of what is not an
    /// entity, what comes after the entities is written again, the prefabs when they are
    /// another list and the rest of what comes before the entities when any of it may be
    /// another (`World::same_head`). The result is the text
    /// [`Text::of`] gives for `world`, and it costs what was written: a change of no entity
    /// looks at none and at no prefab.
    ///
    /// `before` is the world the text is as, not any earlier or later version of it: a piece
    /// is kept because its entity is the very same in `before` and in `world`, and the
    /// head because nothing of it differs between the two.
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
        let touched = changes.touched();
        let mut written = 0;
        if !touched.is_empty() {
            written = self.update_pieces(before, world, changes, &touched, still)?;
        }
        // What is not an entity is the world's own. Of what comes before the entities, the
        // prefabs are written again when they are another list than before (a world and its
        // copies share the list until one changes a prefab), and the rest (the terrain, the
        // environment, the view) when any of it may differ, as this text writes the
        // environment: with the wetness of the ground, or without.
        let mut reheaded = false;
        if self.frame_derived != self.plan.derived || !world.same_head(before) {
            let frame = world.frame_head_as(self.plan.derived, self.without_wetness)?;
            let head = frame.get(..cut(&frame)?.items).ok_or_else(not_written)?;
            let [first, _, last] = shared(head_parts(head)?);
            wrote(head.len());
            let [was_first, _, was_last] = &mut self.head;
            *was_first = first;
            *was_last = last;
            self.frame_derived = self.plan.derived;
            reheaded = true;
        }
        if world.prefabs != before.prefabs {
            let frame = world.frame_prefabs()?;
            let head = frame.get(..cut(&frame)?.items).ok_or_else(not_written)?;
            let [_, prefabs, _] = shared(head_parts(head)?);
            wrote(prefabs.len());
            let [_, was, _] = &mut self.head;
            *was = prefabs;
            reheaded = true;
        }
        // What comes after them (the variables, the triggers, the materials) is written
        // every time: it is small, and nothing has to tell whether it changed.
        let frame = world.frame_tail()?;
        let tail = frame.get(cut(&frame)?.close..).ok_or_else(not_written)?;
        wrote(tail.len());
        let retailed = *tail != *self.tail;
        if retailed {
            self.tail = Arc::from(tail);
        }
        if reheaded || retailed || !touched.is_empty() {
            self.len = length(self.frame_len(), self.pieces.count, self.bytes);
            self.whole = OnceLock::new();
        }
        self.written = written;
        Ok(())
    }

    /// The bytes of what is not an entity: the head's parts and the tail.
    fn frame_len(&self) -> usize {
        self.head
            .iter()
            .map(|part| part.len())
            .fold(self.tail.len(), usize::saturating_add)
    }

    /// The pieces' part of [`Text::update`], for a change that touched `touched`: how many
    /// pieces it wrote.
    fn update_pieces(
        &mut self,
        before: &World,
        world: &World,
        changes: &Changes,
        touched: &[EntityId],
        still: Still<'_>,
    ) -> Result<usize, WorldError> {
        let lookup = Lookup::new(&world.prefabs)?;
        let mut affected: BTreeSet<EntityId> = touched.iter().copied().collect();
        for id in touched {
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
            Arc::make_mut(&mut self.plan).reclaim(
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
        // Out go the pieces written again and the ones that are gone; in come the new ones,
        // each where its id belongs.
        for id in rewrite.iter().chain(&gone) {
            if let Some(old) = self.pieces.take(*id) {
                self.bytes = self.bytes.saturating_sub(old.len());
            }
        }
        for (id, new) in fresh {
            wrote(new.len());
            self.bytes = self.bytes.saturating_add(new.len());
            if let Some(old) = self.pieces.put(id, Arc::from(new)) {
                self.bytes = self.bytes.saturating_sub(old.len());
            }
        }
        Ok(written)
    }

    /// The text in the order it reads, a part at a time: what comes before the entities,
    /// every piece with what parts it from the one before, and what comes after. For who
    /// reads the text once from its start to its end, as a hash does: nothing is put
    /// together for it.
    pub fn for_each_chunk(&self, mut read: impl FnMut(&str)) {
        for part in &self.head {
            read(part);
        }
        let mut first = true;
        for (_, piece) in self.pieces.iter() {
            if !first {
                read(",");
            }
            first = false;
            read(BEFORE_PIECE);
            read(piece);
        }
        if !first {
            read(AFTER_PIECES);
        }
        read(&self.tail);
    }

    /// The whole text, as [`World::to_json_unchecked`] gives it for the world (seen as the
    /// text was made): put together from the pieces the first time it is asked for after a
    /// change.
    pub fn as_str(&self) -> &str {
        self.whole.get_or_init(|| {
            let mut whole = String::with_capacity(self.len);
            self.for_each_chunk(|part| whole.push_str(part));
            wrote(whole.len());
            whole
        })
    }

    /// The text's length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the text is empty (it never is: a document has its format version).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many pieces the last making or [`Text::update`] wrote: the work, for a caller
    /// that counts it (AGENTS.md rule 18).
    pub fn written(&self) -> usize {
        self.written
    }

    /// How many entities are written on their own.
    pub fn pieces(&self) -> usize {
        self.pieces.count
    }
}
