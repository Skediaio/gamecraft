//! Teams that act together: the `team` component (`docs/design/ai.md`, *Teams*).
//!
//! **The recipe** is a leader, its members and a spacing: `{"type": "team", "leader": 3,
//! "members": [3, 4, 5, 6], "spacing_m": 4}` is a squad whose leader is entity 3; out of
//! contact the others keep 4, 8 and 12 m behind it, in a file (`gamecraft_sim::teams`);
//! `formation` names the shape they keep out of contact, a `file` (the default), a `wedge` or
//! a `line` abreast. The
//! behaviour's `team` is a character's *side* (red, blue): a `team` component is a squad of
//! one side that acts together. `share_delay_s` and `share_loss` say what one member's
//! knowledge of an enemy is worth to the others and when; `bound_s` is the step of the
//! bounding overwatch they fall into in contact.
//!
//! **Nothing else is stored.** The leader that leads is derived ([`Team::leader_now`]): the
//! one named, while it is a member that is there and standing; else the next member by id,
//! round the file. A member that was removed or is down is no member for as long as it is:
//! nothing is looked up through an id without the lookup ([`Team::live`]), so no id dangles.
//!
//! A team is data for the simulation only: it collides with nothing and is drawn nowhere.
//! Its entity is the team itself, named so a command can name it (`team.add`).

use crate::error::Ctx;
use crate::limits::{
    BEHAVIOUR_TIME_MAX_S, TEAM_BOUND_DEFAULT_S, TEAM_BOUND_MIN_S, TEAM_MEMBERS_MAX,
    TEAM_REPORT_DEFAULT_DOWN, TEAM_REPORT_EVERY_DEFAULT_S, TEAM_REPORT_EVERY_MIN_S,
    TEAM_REPORT_MOVED_DEFAULT_M, TEAM_REPORT_MOVED_MAX_M, TEAM_REPORT_MOVED_MIN_M,
    TEAM_SHARE_DELAY_DEFAULT_S, TEAM_SHARE_LOSS_DEFAULT, TEAM_SPACING_DEFAULT_M,
    TEAM_SPACING_MAX_M, TEAM_SPACING_MIN_M,
};
use crate::{EntityId, World, WorldError};
use serde::{Deserialize, Serialize};

/// The default of [`Team::spacing_m`], metres.
fn default_spacing() -> f64 {
    TEAM_SPACING_DEFAULT_M
}

/// The default of [`Team::share_delay_s`], seconds.
fn default_share_delay() -> f64 {
    TEAM_SHARE_DELAY_DEFAULT_S
}

/// The default of [`Team::share_loss`].
fn default_share_loss() -> f64 {
    TEAM_SHARE_LOSS_DEFAULT
}

/// The default of [`Team::bound_s`], seconds.
fn default_bound() -> f64 {
    TEAM_BOUND_DEFAULT_S
}

/// Bit equality: only the exact default is left out, so a world that sets it keeps its text.
fn is(v: &f64, default: f64) -> bool {
    v.to_bits() == default.to_bits()
}

fn is_default_spacing(v: &f64) -> bool {
    is(v, TEAM_SPACING_DEFAULT_M)
}

fn is_default_share_delay(v: &f64) -> bool {
    is(v, TEAM_SHARE_DELAY_DEFAULT_S)
}

fn is_default_share_loss(v: &f64) -> bool {
    is(v, TEAM_SHARE_LOSS_DEFAULT)
}

fn is_default_bound(v: &f64) -> bool {
    is(v, TEAM_BOUND_DEFAULT_S)
}

/// The default of [`Team::report_moved_m`], metres.
fn default_report_moved() -> f64 {
    TEAM_REPORT_MOVED_DEFAULT_M
}

/// The default of [`Team::report_every_s`], seconds.
fn default_report_every() -> f64 {
    TEAM_REPORT_EVERY_DEFAULT_S
}

fn is_default_report_moved(v: &f64) -> bool {
    is(v, TEAM_REPORT_MOVED_DEFAULT_M)
}

fn is_default_report_every(v: &f64) -> bool {
    is(v, TEAM_REPORT_EVERY_DEFAULT_S)
}

/// The default of [`Team::report_down`]: on.
fn default_report_down() -> bool {
    TEAM_REPORT_DEFAULT_DOWN
}

/// Whether a flag is on (`Team::report_down` is written only when it is off).
fn is_on(v: &bool) -> bool {
    *v
}

/// The shape the members of a [`Team`] keep out of contact (`docs/design/ai.md`, *Teams*,
/// *Formations*; the places themselves are `gamecraft_sim::teams`): named by `team.add` and
/// `team.set` with `formation`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Formation {
    /// A file: the leader first, each follower `spacing_m` behind the one in front of it.
    #[default]
    File,
    /// A wedge: the followers in pairs behind the leader, the first pair one `spacing_m`
    /// back and one `spacing_m` out to either side of it, each next pair one `spacing_m`
    /// farther back and out; the follower with the lower id of a pair on the leader's right.
    Wedge,
    /// A line abreast: the followers beside the leader on its line, each pair one
    /// `spacing_m` farther out to either side of it, the lower id of a pair on its right.
    Line,
}

impl Formation {
    /// Every formation, as in JSON.
    pub const NAMES: [&'static str; 3] = ["file", "wedge", "line"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Formation::File => "file",
            Formation::Wedge => "wedge",
            Formation::Line => "line",
        }
    }

    /// The formation of a name as in JSON; `None` for any other.
    pub fn from_name(name: &str) -> Option<Formation> {
        match name {
            "file" => Some(Formation::File),
            "wedge" => Some(Formation::Wedge),
            "line" => Some(Formation::Line),
            _ => None,
        }
    }

    /// Whether it is the default, the file (serde's `skip_serializing_if` passes the value).
    fn is_file(&self) -> bool {
        *self == Formation::File
    }
}

/// A squad that acts together: a leader, its members and a spacing (the module docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    /// Who leads: a member's id. While it is a member that is there and standing it leads;
    /// else the next member by id does, round the file. Left out or null: the first member
    /// by id leads, and the next after it when that one cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<EntityId>,
    /// The members, by entity id, 1 to [`TEAM_MEMBERS_MAX`], none twice. In the order given;
    /// the simulation ranks them by id.
    pub members: Vec<EntityId>,
    /// How far each follower keeps behind the one in front of it, metres, 1 to 100. Default
    /// [`TEAM_SPACING_DEFAULT_M`].
    #[serde(
        default = "default_spacing",
        skip_serializing_if = "is_default_spacing"
    )]
    pub spacing_m: f64,
    /// Seconds after a member first knew an enemy before what it knows is worth anything to
    /// the others, 0 to 3600. Default [`TEAM_SHARE_DELAY_DEFAULT_S`].
    #[serde(
        default = "default_share_delay",
        skip_serializing_if = "is_default_share_delay"
    )]
    pub share_delay_s: f64,
    /// What a told knowledge loses against the member that knows it, 0 to 1 (0.2: told at
    /// 80 %; 1: nothing gets through). Default [`TEAM_SHARE_LOSS_DEFAULT`].
    #[serde(
        default = "default_share_loss",
        skip_serializing_if = "is_default_share_loss"
    )]
    pub share_loss: f64,
    /// The step of the bounding overwatch, seconds: how long one half moves while the other
    /// holds, before they swap, 1 to 3600. Default [`TEAM_BOUND_DEFAULT_S`].
    #[serde(default = "default_bound", skip_serializing_if = "is_default_bound")]
    pub bound_s: f64,
    /// The shape the members keep out of contact: `file` (each follower behind the one in
    /// front of it), `wedge` or `line` abreast ([`Formation`]). Default [`Formation::File`];
    /// written only when it is not the file.
    #[serde(default, skip_serializing_if = "Formation::is_file")]
    pub formation: Formation,
    /// How far from where it was reported an enemy must stand for a member to report it
    /// again, metres, 1 to 1000 (`docs/design/ai.md`, *Teams*, *Reporting what was seen*):
    /// a move of at least this is news, said at most every `report_every_s`. Default
    /// [`TEAM_REPORT_MOVED_DEFAULT_M`].
    #[serde(
        default = "default_report_moved",
        skip_serializing_if = "is_default_report_moved"
    )]
    pub report_moved_m: f64,
    /// The least time between two reports of the team, seconds, 0.1 to 3600: a move, a
    /// changed count or an enemy down is said when the time is up, once, and only what still
    /// holds then; a new enemy does not wait. Default [`TEAM_REPORT_EVERY_DEFAULT_S`].
    #[serde(
        default = "default_report_every",
        skip_serializing_if = "is_default_report_every"
    )]
    pub report_every_s: f64,
    /// Whether a member reports that an enemy the team reported went down. Default true;
    /// written only when it is off.
    #[serde(default = "default_report_down", skip_serializing_if = "is_on")]
    pub report_down: bool,
}

impl Team {
    /// A team of `members` led by its first member, the rest as by default.
    pub fn of(members: Vec<EntityId>) -> Team {
        let leader = members.first().copied();
        Team {
            leader,
            members,
            spacing_m: TEAM_SPACING_DEFAULT_M,
            share_delay_s: TEAM_SHARE_DELAY_DEFAULT_S,
            share_loss: TEAM_SHARE_LOSS_DEFAULT,
            bound_s: TEAM_BOUND_DEFAULT_S,
            formation: Formation::File,
            report_moved_m: TEAM_REPORT_MOVED_DEFAULT_M,
            report_every_s: TEAM_REPORT_EVERY_DEFAULT_S,
            report_down: TEAM_REPORT_DEFAULT_DOWN,
        }
    }

    /// How the team reports its contact again ([`Team::report_moved_m`],
    /// [`Team::report_every_s`], [`Team::report_down`]): the numbers of its component, as
    /// the simulation reads them each tick (the tick rate is the simulation's).
    pub fn report_rule(&self) -> ReportRule {
        ReportRule {
            moved_m: self.report_moved_m,
            every_s: self.report_every_s,
            down: self.report_down,
        }
    }

    /// The members by id, lowest first (the order the simulation ranks them in).
    pub fn sorted(&self) -> Vec<EntityId> {
        let mut ids = self.members.clone();
        ids.sort_unstable();
        ids
    }

    /// The members that are there and can act: characters with a behaviour that are not down,
    /// by id, and the leader named while it is a character that is not down, with a
    /// behaviour or without (a player leads by its own input; 2026-12-06). Every other
    /// member (removed, not a character, down) is left out, so nothing goes through an id
    /// that is not.
    pub fn live(&self, world: &World) -> Vec<EntityId> {
        self.sorted()
            .into_iter()
            .filter(|&id| self.acting(world, id))
            .collect()
    }

    /// Whether `id` can act for this team: a character that is not down, with a behaviour,
    /// or the leader named without one.
    pub fn acting(&self, world: &World, id: EntityId) -> bool {
        world.entity(id).is_some_and(|e| {
            e.character().is_some()
                && !e.is_down()
                && (e.behaviour().is_some() || self.leader == Some(id))
        })
    }

    /// Who leads among `live` (the members that can act, by id): the leader named while it
    /// is among them; else the first of them with a higher id, round the file; with no
    /// leader named, the first of them. `None` without a member that can act.
    pub fn leader_now(&self, live: &[EntityId]) -> Option<EntityId> {
        let &first = live.first()?;
        let Some(named) = self.leader else {
            return Some(first);
        };
        if live.contains(&named) {
            return Some(named);
        }
        let next = live.partition_point(|&m| m <= named);
        Some(live.get(next % live.len()).copied().unwrap_or(first))
    }

    /// The place of `id` in the file behind the leader: 0 for the leader, 1 for the first
    /// follower by id, and so on; `None` for one that is no member.
    pub fn rank(&self, live: &[EntityId], id: EntityId) -> Option<usize> {
        if self.leader_now(live)? == id {
            return Some(0);
        }
        let leader = self.leader_now(live)?;
        live.iter()
            .filter(|&&m| m != leader)
            .position(|&m| m == id)
            .map(|at| at + 1)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.members.is_empty() {
            return Err(ctx.invalid(
                "team.members",
                "[]",
                "a team has at least one member: give the ids of its characters, its leader \
                 first",
            ));
        }
        if self.members.len() > TEAM_MEMBERS_MAX {
            return Err(ctx.invalid(
                "team.members",
                format!("{} ids", self.members.len()),
                format!(
                    "at most {TEAM_MEMBERS_MAX} members: a squad that acts together, not an \
                         army"
                ),
            ));
        }
        let mut seen = Vec::with_capacity(self.members.len());
        for &id in &self.members {
            if id.0 == 0 {
                return Err(ctx.invalid(
                    "team.members",
                    "0",
                    "an entity's id is a whole number from 1",
                ));
            }
            if seen.contains(&id) {
                return Err(ctx.invalid(
                    "team.members",
                    id.to_string(),
                    format!(
                        "each member once: entity {id} is listed {} times",
                        self.members.iter().filter(|&&m| m == id).count()
                    ),
                ));
            }
            seen.push(id);
        }
        if let Some(leader) = self.leader
            && !self.members.contains(&leader)
        {
            return Err(ctx.invalid(
                "team.leader",
                leader.to_string(),
                format!(
                    "the leader is a member: give one of team.members ({}) or leave it out, \
                     and the first member leads",
                    ids_text(&self.members)
                ),
            ));
        }
        ctx.range(
            "team.spacing_m",
            self.spacing_m,
            TEAM_SPACING_MIN_M,
            TEAM_SPACING_MAX_M,
            " metres",
        )?;
        ctx.range(
            "team.share_delay_s",
            self.share_delay_s,
            0.0,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?;
        ctx.range("team.share_loss", self.share_loss, 0.0, 1.0, "")?;
        ctx.range(
            "team.bound_s",
            self.bound_s,
            TEAM_BOUND_MIN_S,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?;
        ctx.range(
            "team.report_moved_m",
            self.report_moved_m,
            TEAM_REPORT_MOVED_MIN_M,
            TEAM_REPORT_MOVED_MAX_M,
            " metres",
        )?;
        ctx.range(
            "team.report_every_s",
            self.report_every_s,
            TEAM_REPORT_EVERY_MIN_S,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?;
        Ok(())
    }
}

/// How a `team` reports its contact again: the numbers of its component, as the simulation
/// reads them each tick ([`Team::report_rule`]), or the engine's defaults for a behaviour on
/// its own ([`ReportRule::DEFAULT`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReportRule {
    /// How far from where it was reported an enemy must stand to be reported again, metres.
    pub moved_m: f64,
    /// The least time between two reports of the team, seconds.
    pub every_s: f64,
    /// Whether an enemy that went down is reported.
    pub down: bool,
}

impl ReportRule {
    /// The engine's defaults: a move of [`TEAM_REPORT_MOVED_DEFAULT_M`], a report every
    /// [`TEAM_REPORT_EVERY_DEFAULT_S`] and a down said.
    pub const DEFAULT: ReportRule = ReportRule {
        moved_m: TEAM_REPORT_MOVED_DEFAULT_M,
        every_s: TEAM_REPORT_EVERY_DEFAULT_S,
        down: TEAM_REPORT_DEFAULT_DOWN,
    };
}

/// The ids of `members` as a sentence lists them: `3, 4 and 5`.
fn ids_text(members: &[EntityId]) -> String {
    let mut text = String::new();
    for (at, id) in members.iter().enumerate() {
        if at > 0 {
            text.push_str(if at + 1 == members.len() {
                " and "
            } else {
                ", "
            });
        }
        text.push_str(&id.to_string());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_leader_named_leads_and_otherwise_the_next_by_id() {
        let team = Team {
            leader: Some(EntityId(5)),
            members: vec![EntityId(9), EntityId(5), EntityId(3)],
            ..Team::of(vec![])
        };
        assert_eq!(team.sorted(), [EntityId(3), EntityId(5), EntityId(9)]);
        let all = team.sorted();
        assert_eq!(team.leader_now(&all), Some(EntityId(5)));
        // The leader gone: the next by id, 9; 9 gone too: round the file to 3.
        assert_eq!(
            team.leader_now(&[EntityId(3), EntityId(9)]),
            Some(EntityId(9))
        );
        assert_eq!(team.leader_now(&[EntityId(3)]), Some(EntityId(3)));
        assert_eq!(team.leader_now(&[]), None);
        // The leader was the highest: round the file.
        let team = Team {
            leader: Some(EntityId(9)),
            ..team
        };
        assert_eq!(
            team.leader_now(&[EntityId(3), EntityId(5)]),
            Some(EntityId(3))
        );
        // None named: the first by id.
        let team = Team {
            leader: None,
            members: vec![EntityId(7), EntityId(2)],
            ..Team::of(vec![])
        };
        assert_eq!(
            team.leader_now(&[EntityId(2), EntityId(7)]),
            Some(EntityId(2))
        );
        // Ranks: the leader 0, then the others by id.
        assert_eq!(team.rank(&[EntityId(2), EntityId(7)], EntityId(2)), Some(0));
        assert_eq!(team.rank(&[EntityId(2), EntityId(7)], EntityId(7)), Some(1));
        assert_eq!(team.rank(&[EntityId(2), EntityId(7)], EntityId(3)), None);
        assert_eq!(ids_text(&[EntityId(3)]), "3");
        assert_eq!(ids_text(&[EntityId(3), EntityId(4)]), "3 and 4");
        assert_eq!(ids_text(&[]), "");
        assert_eq!(
            ids_text(&[EntityId(3), EntityId(4), EntityId(9)]),
            "3, 4 and 9"
        );
    }

    #[test]
    fn the_defaults_are_left_out_of_the_file_and_read_back() {
        let team = Team::of(vec![EntityId(3), EntityId(4)]);
        let v = serde_json::to_value(&team).unwrap();
        assert_eq!(v, serde_json::json!({"leader": 3, "members": [3, 4]}));
        let back: Team = serde_json::from_value(v).unwrap();
        assert_eq!(back, team);
        let bare: Team = serde_json::from_value(serde_json::json!({"members": [4]})).unwrap();
        assert_eq!(bare.leader, None);
        assert_eq!(bare.spacing_m, TEAM_SPACING_DEFAULT_M);
        assert_eq!(bare.formation, Formation::File);
    }

    #[test]
    fn the_formation_is_written_only_when_it_is_not_the_file_and_reads_back() {
        assert_eq!(Formation::NAMES, ["file", "wedge", "line"]);
        for name in Formation::NAMES {
            assert_eq!(Formation::from_name(name).map(Formation::name), Some(name));
        }
        assert_eq!(Formation::from_name("column"), None);
        for (name, formation) in [
            ("wedge", Formation::Wedge),
            ("line", Formation::Line),
            ("file", Formation::File),
        ] {
            let team = Team {
                formation,
                ..Team::of(vec![EntityId(3), EntityId(4), EntityId(5)])
            };
            let v = serde_json::to_value(&team).unwrap();
            let written = v.get("formation").and_then(|f| f.as_str());
            assert_eq!(
                written,
                if formation == Formation::File {
                    None
                } else {
                    Some(name)
                }
            );
            let back: Team = serde_json::from_value(v).unwrap();
            assert_eq!(back, team, "{name} reads back");
        }
        assert!(
            serde_json::from_value::<Team>(
                serde_json::json!({"members": [4], "formation": "square"})
            )
            .is_err()
        );
    }
}
