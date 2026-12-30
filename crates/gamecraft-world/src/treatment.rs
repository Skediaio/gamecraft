//! Treatments as data (`docs/design/ballistics.md`, *Treatment and healing*): the `treatment`
//! component of an item a pack declares.
//!
//! A dressing, a tourniquet, a splint, a medic's bag and what brings a downed character back
//! are items: an entity with an `item` component and a `treatment` component that says what
//! treating with it does. The engine matches and adds; the pack says what the numbers mean.
//! Nothing here names a game: the kinds are the mechanisms the simulation has
//! (`gamecraft_sim::treat`), the sites are those of a body's zones (`crate::HitZone`) and the
//! seconds and shares are the pack's.

use crate::error::{Ctx, WorldError};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Most seconds a treatment's application takes (`duration_s`): ten minutes, the longest step.
pub const TREATMENT_MAX_S: f64 = 600.0;
/// Most health a heal restores a second (`health_per_s`).
pub const TREATMENT_HEALTH_MAX_PER_S: f64 = 10_000.0;
/// Most blood a heal restores a second (`blood_ml_per_s`), millilitres.
pub const TREATMENT_BLOOD_MAX_ML_PER_S: f64 = 1_000.0;

/// What a treatment does to a body: the `kind` of an item's `treatment` component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreatmentKind {
    /// A band round a limb's zone, or a junction's: from the tick it is on, no more blood
    /// leaves that zone, and a later wound there opens no bleeding wound. It can be taken off
    /// again (`remove`).
    Tourniquet,
    /// A pressure or haemostatic dressing on a wound: it stops a share of what the zone's
    /// wounds bleed, where a tourniquet cannot reach (junctional and truncal zones too).
    Dressing,
    /// A splint on a limb: it raises the limb's function to a set share, a broken bone
    /// included (the bone is not mended: a later wound costs the limb again).
    Splint,
    /// Care that restores health and blood over time, a medic's or a field hospital's, up to a
    /// cap and never above the character's own maxima. It is for the whole body: no zone.
    Heal,
    /// What brings back a character that is down and alive (`crate::Incapacitation`): applied
    /// by another character, it stands the character up with a share of its `max` health. For
    /// the whole body: no zone. Nothing for a character that is up, or one that died.
    Revive,
}

impl fmt::Display for TreatmentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl TreatmentKind {
    /// Every kind there is, in the order the docs name them.
    pub const ALL: [TreatmentKind; 5] = [
        TreatmentKind::Tourniquet,
        TreatmentKind::Dressing,
        TreatmentKind::Splint,
        TreatmentKind::Heal,
        TreatmentKind::Revive,
    ];

    /// The kind's name, as `sim.input` takes it and the events write it.
    pub fn name(self) -> &'static str {
        match self {
            TreatmentKind::Tourniquet => "tourniquet",
            TreatmentKind::Dressing => "dressing",
            TreatmentKind::Splint => "splint",
            TreatmentKind::Heal => "heal",
            TreatmentKind::Revive => "revive",
        }
    }

    /// The kind of that name; `None` for any other text.
    pub fn parse(name: &str) -> Option<TreatmentKind> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Whether the kind is put on one zone of a body (it is not: a heal and a revive are for
    /// the whole body).
    pub fn is_zonal(self) -> bool {
        matches!(
            self,
            TreatmentKind::Tourniquet | TreatmentKind::Dressing | TreatmentKind::Splint
        )
    }

    /// What a zone is ranked by when this kind's zone is left out ([`TreatRank`]); `None` for
    /// a kind that takes no zone ([`Self::is_zonal`]), which ignores the rule.
    pub fn ranks_by(self) -> Option<TreatRank> {
        match self {
            TreatmentKind::Tourniquet | TreatmentKind::Dressing => Some(TreatRank::Bleeding),
            TreatmentKind::Splint => Some(TreatRank::Function),
            TreatmentKind::Heal | TreatmentKind::Revive => None,
        }
    }
}

/// Where a treatment can go: the sites of a body's zones. A zone with a `limb` is a limb's
/// zone; one without is truncal, unless a pack marks it `junctional` (the groin, the axilla,
/// the neck: where a limb meets the trunk and no limb's tourniquet reaches).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreatSite {
    /// A zone with a `limb`.
    Limb,
    /// A zone a pack marks `junctional`.
    Junctional,
    /// A zone without a `limb` that is not junctional (the thorax, the abdomen).
    Truncal,
}

impl TreatSite {
    /// Every site, in the order the docs name them.
    pub const ALL: [TreatSite; 3] = [TreatSite::Limb, TreatSite::Junctional, TreatSite::Truncal];

    /// The site's name, as JSON writes it.
    pub fn name(self) -> &'static str {
        match self {
            TreatSite::Limb => "limb",
            TreatSite::Junctional => "junctional",
            TreatSite::Truncal => "truncal",
        }
    }

    /// The site of that name; `None` for any other text.
    pub fn parse(name: &str) -> Option<TreatSite> {
        Self::ALL.into_iter().find(|site| site.name() == name)
    }
}

/// What a kind of treatment mends first when its zone is left out
/// (`gamecraft_sim::treat`, *A zone left out*): the measure its candidates are ranked by,
/// beside the sites it goes on (`applies_to`). Each kind by what it mends: a tourniquet and a
/// dressing by what leaves the zone now, a splint by the function of its limb. The simulation
/// keeps the numbers; this says which to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreatRank {
    /// What leaves the zone by its bleeding, the most first: a tourniquet's and a dressing's.
    Bleeding,
    /// The function of its limb by its wounds, the lowest first: a splint's.
    Function,
}

/// What treating with an item does: the `treatment` component of an item. Which fields it
/// takes depends on its `kind`: a tourniquet takes none but the seconds, a dressing its
/// `stop_share`, a splint its `function_share`, a heal its rates and its cap, and a revive its
/// `revive_health` or nothing; a field of another kind is refused, naming it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Treatment {
    /// What it does.
    pub kind: TreatmentKind,
    /// The zones it can go on, each site once: 1 to 3 of `limb`, `junctional` and `truncal`.
    /// Left out only for a heal or a revive (they are for the whole body). A tourniquet cannot
    /// name `truncal`
    /// (there is no limb to tie it to) and a splint names `limb` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applies_to: Option<Vec<TreatSite>>,
    /// How long the application takes, seconds, 0 to [`TREATMENT_MAX_S`]: whole ticks, rounded up.
    pub duration_s: f64,
    /// A dressing: the share of what the zone's wounds bleed when it is applied that it stops,
    /// above 0 and at most 1 (0.9: a tenth of the bleeding goes on). A wound opened later in
    /// the zone bleeds in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_share: Option<f64>,
    /// A splint: the share of its function the limb is raised to, above 0 and at most 1; a
    /// limb that works better already keeps what it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_share: Option<f64>,
    /// A heal: the health it restores a second, 0 to [`TREATMENT_HEALTH_MAX_PER_S`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_per_s: Option<f64>,
    /// A heal: the blood it restores a second, millilitres, 0 to
    /// [`TREATMENT_BLOOD_MAX_ML_PER_S`]; what the character bled is given back, never beyond
    /// its `blood_volume_ml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blood_ml_per_s: Option<f64>,
    /// A heal: the share of its `max` health it restores up to, above 0 and at most 1. Left
    /// out: 1, all of it. Never above the character's own maxima.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_to: Option<f64>,
    /// A revive: the share of its `max` health the character comes back with, above 0 and at
    /// most 1. Left out: the share its own `incapacitation` block names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revive_health: Option<f64>,
}

impl Treatment {
    /// The sites it can go on; empty for a heal.
    pub fn sites(&self) -> &[TreatSite] {
        self.applies_to.as_deref().unwrap_or(&[])
    }

    /// Whether it goes on the zone `zone`: the zone is of one of its sites
    /// ([`crate::HitZone::takes`]).
    pub fn goes_on(&self, zone: &crate::HitZone) -> bool {
        self.sites().iter().any(|site| zone.takes(*site))
    }

    /// The share of its `max` health a heal restores up to; 1 when it says none.
    pub fn up_to(&self) -> f64 {
        self.up_to.unwrap_or(1.0)
    }

    /// The share of its `max` health a revived character comes back with: the item's, or the
    /// one the character's own `incapacitation` block names (`fallback`).
    pub fn revive_health(&self, fallback: f64) -> f64 {
        self.revive_health.unwrap_or(fallback)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let kind = self.kind;
        ctx.range(
            "treatment.duration_s",
            self.duration_s,
            0.0,
            TREATMENT_MAX_S,
            " seconds",
        )?;
        match (&self.applies_to, kind) {
            (None, TreatmentKind::Heal | TreatmentKind::Revive) => {}
            (None, _) => {
                return Err(ctx.invalid(
                    "treatment.applies_to",
                    "left out",
                    format!(
                        "a {kind} goes on zones of a body: name them, a list among {}",
                        TreatSite::ALL
                            .iter()
                            .map(|s| s.name())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
            (Some(_), TreatmentKind::Heal | TreatmentKind::Revive) => {
                return Err(ctx.invalid(
                    "treatment.applies_to",
                    "given",
                    format!("a {kind} is for the whole body and names no zone: leave it out"),
                ));
            }
            (Some(sites), _) => {
                for (i, site) in sites.iter().enumerate() {
                    let field = format!("treatment.applies_to[{i}]");
                    if sites.iter().take(i).any(|s| s == site) {
                        return Err(ctx.invalid(
                            field,
                            site.name(),
                            "a site is listed more than once; list each site once",
                        ));
                    }
                    match (kind, site) {
                        (TreatmentKind::Tourniquet, TreatSite::Truncal) => {
                            return Err(ctx.invalid(
                                field,
                                "truncal",
                                "a tourniquet goes round a limb or a junction: a truncal zone \
                                 has no limb to tie it to",
                            ));
                        }
                        (TreatmentKind::Splint, site) if *site != TreatSite::Limb => {
                            return Err(ctx.invalid(
                                field,
                                site.name(),
                                "a splint goes on a limb's zone only (`limb`)",
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        let only = |field: &str, given: &Option<f64>, want: &str| -> Result<(), WorldError> {
            match given {
                None => Ok(()),
                Some(v) => Err(ctx.invalid(
                    format!("treatment.{field}"),
                    v,
                    format!("it is for a {want} only; a {kind} does not take it"),
                )),
            }
        };
        let share = |field: &str, v: f64| -> Result<(), WorldError> {
            if v.is_finite() && v > 0.0 && v <= 1.0 {
                Ok(())
            } else {
                Err(ctx.invalid(
                    format!("treatment.{field}"),
                    v,
                    "it must be above 0 and at most 1 (a share)",
                ))
            }
        };
        match kind {
            TreatmentKind::Tourniquet => {
                only("stop_share", &self.stop_share, "dressing")?;
                only("function_share", &self.function_share, "splint")?;
                only("health_per_s", &self.health_per_s, "heal")?;
                only("blood_ml_per_s", &self.blood_ml_per_s, "heal")?;
                only("up_to", &self.up_to, "heal")?;
                only("revive_health", &self.revive_health, "revive")?;
            }
            TreatmentKind::Dressing => {
                only("function_share", &self.function_share, "splint")?;
                only("health_per_s", &self.health_per_s, "heal")?;
                only("blood_ml_per_s", &self.blood_ml_per_s, "heal")?;
                only("up_to", &self.up_to, "heal")?;
                only("revive_health", &self.revive_health, "revive")?;
                let Some(stop) = self.stop_share else {
                    return Err(ctx.invalid(
                        "treatment.stop_share",
                        "left out",
                        "a dressing says how much of the bleeding it stops: the share, above 0 \
                         and at most 1",
                    ));
                };
                share("stop_share", stop)?;
            }
            TreatmentKind::Splint => {
                only("stop_share", &self.stop_share, "dressing")?;
                only("health_per_s", &self.health_per_s, "heal")?;
                only("blood_ml_per_s", &self.blood_ml_per_s, "heal")?;
                only("up_to", &self.up_to, "heal")?;
                only("revive_health", &self.revive_health, "revive")?;
                let Some(function) = self.function_share else {
                    return Err(ctx.invalid(
                        "treatment.function_share",
                        "left out",
                        "a splint says the share of its function it raises the limb to, above 0 \
                         and at most 1",
                    ));
                };
                share("function_share", function)?;
            }
            TreatmentKind::Heal => {
                only("stop_share", &self.stop_share, "dressing")?;
                only("function_share", &self.function_share, "splint")?;
                only("revive_health", &self.revive_health, "revive")?;
                ctx.range(
                    "treatment.health_per_s",
                    self.health_per_s.unwrap_or(0.0),
                    0.0,
                    TREATMENT_HEALTH_MAX_PER_S,
                    " health a second",
                )?;
                ctx.range(
                    "treatment.blood_ml_per_s",
                    self.blood_ml_per_s.unwrap_or(0.0),
                    0.0,
                    TREATMENT_BLOOD_MAX_ML_PER_S,
                    " millilitres a second",
                )?;
                if let Some(up_to) = self.up_to {
                    share("up_to", up_to)?;
                }
                if self.health_per_s.unwrap_or(0.0) <= 0.0
                    && self.blood_ml_per_s.unwrap_or(0.0) <= 0.0
                {
                    return Err(ctx.invalid(
                        "treatment.health_per_s",
                        self.health_per_s.unwrap_or(0.0),
                        "a heal restores something: `health_per_s` or `blood_ml_per_s` above 0",
                    ));
                }
            }
            TreatmentKind::Revive => {
                only("stop_share", &self.stop_share, "dressing")?;
                only("function_share", &self.function_share, "splint")?;
                only("health_per_s", &self.health_per_s, "heal")?;
                only("blood_ml_per_s", &self.blood_ml_per_s, "heal")?;
                only("up_to", &self.up_to, "heal")?;
                if let Some(given) = self.revive_health {
                    share("revive_health", given)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(value: serde_json::Value) -> Result<Treatment, String> {
        let treatment: Treatment = serde_json::from_value(value).map_err(|e| e.to_string())?;
        treatment
            .validate(Ctx::WORLD)
            .map_err(|e| e.to_string())
            .map(|()| treatment)
    }

    #[test]
    fn the_kinds_and_sites_are_named_as_json_writes_them() {
        for kind in TreatmentKind::ALL {
            assert_eq!(TreatmentKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(TreatmentKind::parse("bandage"), None);
        assert_eq!(TreatmentKind::Tourniquet.name(), "tourniquet");
        assert!(!TreatmentKind::Heal.is_zonal());
        assert!(!TreatmentKind::Revive.is_zonal());
        assert!(TreatmentKind::Dressing.is_zonal());
        // What a zone is ranked by when left out: by what the kind mends, and nothing for a
        // kind that takes no zone.
        assert_eq!(
            TreatmentKind::Tourniquet.ranks_by(),
            Some(TreatRank::Bleeding)
        );
        assert_eq!(
            TreatmentKind::Dressing.ranks_by(),
            Some(TreatRank::Bleeding)
        );
        assert_eq!(TreatmentKind::Splint.ranks_by(), Some(TreatRank::Function));
        assert_eq!(TreatmentKind::Heal.ranks_by(), None);
        assert_eq!(TreatmentKind::Revive.ranks_by(), None);
        assert_eq!(
            serde_json::to_value(TreatRank::Function).unwrap(),
            "function"
        );
        // Whether a treatment goes on a zone: by its sites.
        let thigh = crate::HitZone::defaults()
            .into_iter()
            .find(|z| z.name == "leg_right")
            .unwrap();
        let thorax = crate::HitZone::defaults()
            .into_iter()
            .find(|z| z.name == "thorax")
            .unwrap();
        let tourniquet = Treatment {
            kind: TreatmentKind::Tourniquet,
            applies_to: Some(vec![TreatSite::Limb]),
            duration_s: 10.0,
            stop_share: None,
            function_share: None,
            health_per_s: None,
            blood_ml_per_s: None,
            up_to: None,
            revive_health: None,
        };
        assert!(tourniquet.goes_on(&thigh));
        assert!(!tourniquet.goes_on(&thorax));
        let heal = Treatment {
            kind: TreatmentKind::Heal,
            applies_to: None,
            ..tourniquet
        };
        assert!(!heal.goes_on(&thigh), "a heal goes on no zone");
        assert_eq!(TreatmentKind::parse("revive"), Some(TreatmentKind::Revive));
        assert_eq!(TreatmentKind::Revive.name(), "revive");
        // The last kind: the ones before it keep the numbers the state hash writes.
        assert_eq!(TreatmentKind::Heal as u64, 3);
        assert_eq!(TreatmentKind::Revive as u64, 4);
        for site in TreatSite::ALL {
            assert_eq!(TreatSite::parse(site.name()), Some(site));
        }
        assert_eq!(
            serde_json::to_value(TreatmentKind::Splint).unwrap(),
            "splint"
        );
        assert_eq!(serde_json::to_value(TreatSite::Limb).unwrap(), "limb");
        assert_eq!(TREATMENT_MAX_S, 600.0);
    }

    #[test]
    fn a_treatment_writes_only_what_is_set_and_reads_the_text_back() {
        let dressing = check(json!({
            "kind": "dressing", "applies_to": ["limb", "junctional", "truncal"],
            "duration_s": 4, "stop_share": 0.9
        }))
        .unwrap();
        assert_eq!(
            dressing.sites(),
            [TreatSite::Limb, TreatSite::Junctional, TreatSite::Truncal]
        );
        let text = serde_json::to_value(&dressing).unwrap();
        assert_eq!(
            text,
            json!({"kind": "dressing", "applies_to": ["limb", "junctional", "truncal"],
                "duration_s": 4.0, "stop_share": 0.9})
        );
        let heal = check(json!({"kind": "heal", "duration_s": 30, "health_per_s": 10, "blood_ml_per_s": 5, "up_to": 0.75})).unwrap();
        assert!(heal.sites().is_empty());
        assert_eq!(heal.up_to(), 0.75);
        let plain = check(json!({"kind": "heal", "duration_s": 1, "health_per_s": 1})).unwrap();
        assert_eq!(plain.up_to(), 1.0);
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({"kind": "heal", "duration_s": 1.0, "health_per_s": 1.0})
        );
        let splint = check(json!({"kind": "splint", "applies_to": ["limb"], "duration_s": 8, "function_share": 0.5})).unwrap();
        assert_eq!(splint.function_share, Some(0.5));
        check(json!({"kind": "tourniquet", "applies_to": ["limb"], "duration_s": 0})).unwrap();
        // A revive: the seconds, and a share of its own or the character's.
        let plain = check(json!({"kind": "revive", "duration_s": 6})).unwrap();
        assert!(plain.sites().is_empty());
        assert_eq!(plain.revive_health(0.3), 0.3);
        let kit = check(json!({"kind": "revive", "duration_s": 6, "revive_health": 0.6})).unwrap();
        assert_eq!(kit.revive_health(0.3), 0.6);
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({"kind": "revive", "duration_s": 6.0})
        );
        // A field there is not is refused.
        assert!(
            serde_json::from_value::<Treatment>(
                json!({"kind": "heal", "duration_s": 1, "health_per_s": 1, "stop": 1})
            )
            .is_err()
        );
    }

    #[test]
    fn a_bad_value_names_its_field() {
        let refused = |value: serde_json::Value, needles: &[&str]| {
            let err = check(value).expect_err("should be refused");
            for n in needles {
                assert!(err.contains(n), "`{err}` does not contain `{n}`");
            }
        };
        // The seconds.
        refused(
            json!({"kind": "heal", "duration_s": 601, "health_per_s": 1}),
            &["treatment.duration_s", "601"],
        );
        refused(
            json!({"kind": "heal", "duration_s": -1, "health_per_s": 1}),
            &["treatment.duration_s"],
        );
        // Missing `duration_s` does not read at all.
        assert!(
            serde_json::from_value::<Treatment>(json!({"kind": "heal", "health_per_s": 1}))
                .is_err()
        );
        // Sites: left out where one is needed, given for a heal, twice, wrong for the kind.
        refused(
            json!({"kind": "dressing", "duration_s": 1, "stop_share": 1}),
            &["treatment.applies_to", "dressing"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 1, "applies_to": ["limb"]}),
            &["treatment.applies_to", "whole body"],
        );
        refused(
            json!({"kind": "revive", "duration_s": 1, "applies_to": ["limb"]}),
            &["treatment.applies_to", "revive", "whole body"],
        );
        refused(
            json!({"kind": "dressing", "duration_s": 1, "stop_share": 1, "applies_to": ["limb", "limb"]}),
            &["treatment.applies_to[1]", "limb", "once"],
        );
        refused(
            json!({"kind": "tourniquet", "duration_s": 1, "applies_to": ["truncal"]}),
            &["treatment.applies_to[0]", "truncal", "tourniquet"],
        );
        refused(
            json!({"kind": "splint", "duration_s": 1, "function_share": 1, "applies_to": ["junctional"]}),
            &["treatment.applies_to[0]", "junctional", "splint"],
        );
        // A field of another kind.
        refused(
            json!({"kind": "tourniquet", "duration_s": 1, "applies_to": ["limb"], "stop_share": 0.5}),
            &["treatment.stop_share", "dressing"],
        );
        refused(
            json!({"kind": "dressing", "duration_s": 1, "applies_to": ["limb"], "stop_share": 0.5, "function_share": 0.5}),
            &["treatment.function_share", "splint"],
        );
        refused(
            json!({"kind": "splint", "duration_s": 1, "applies_to": ["limb"], "function_share": 0.5, "blood_ml_per_s": 1}),
            &["treatment.blood_ml_per_s", "heal"],
        );
        // A revive's share belongs to a revive.
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 1, "revive_health": 0.5}),
            &["treatment.revive_health", "revive"],
        );
        refused(
            json!({"kind": "tourniquet", "duration_s": 1, "applies_to": ["limb"], "revive_health": 0.5}),
            &["treatment.revive_health", "revive"],
        );
        // A revive takes no heal's numbers, and its share is a share.
        refused(
            json!({"kind": "revive", "duration_s": 1, "health_per_s": 1}),
            &["treatment.health_per_s", "heal"],
        );
        refused(
            json!({"kind": "revive", "duration_s": 1, "revive_health": 1.5}),
            &["treatment.revive_health", "1.5", "share"],
        );
        refused(
            json!({"kind": "revive", "duration_s": 1, "revive_health": 0}),
            &["treatment.revive_health", "0", "share"],
        );
        // A share out of range, or left out.
        refused(
            json!({"kind": "dressing", "duration_s": 1, "applies_to": ["limb"], "stop_share": 1.5}),
            &["treatment.stop_share", "1.5", "share"],
        );
        refused(
            json!({"kind": "dressing", "duration_s": 1, "applies_to": ["limb"], "stop_share": 0}),
            &["treatment.stop_share", "0", "share"],
        );
        refused(
            json!({"kind": "dressing", "duration_s": 1, "applies_to": ["limb"]}),
            &["treatment.stop_share", "left out"],
        );
        refused(
            json!({"kind": "splint", "duration_s": 1, "applies_to": ["limb"]}),
            &["treatment.function_share", "left out"],
        );
        refused(
            json!({"kind": "splint", "duration_s": 1, "applies_to": ["limb"], "function_share": f64::NAN}),
            &["treatment.function_share"],
        );
        // A heal: the rates and the cap.
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 1e5}),
            &["treatment.health_per_s", "100000"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1, "blood_ml_per_s": -5}),
            &["treatment.blood_ml_per_s", "-5"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1}),
            &["treatment.health_per_s", "restores something"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 0, "blood_ml_per_s": 0}),
            &["restores something"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 1, "up_to": 0}),
            &["treatment.up_to", "0", "share"],
        );
        refused(
            json!({"kind": "heal", "duration_s": 1, "health_per_s": 1, "up_to": 1.01}),
            &["treatment.up_to", "1.01", "share"],
        );
        check(json!({"kind": "heal", "duration_s": 1, "blood_ml_per_s": 0.5})).unwrap();
        check(json!({"kind": "heal", "duration_s": 1, "health_per_s": 0, "blood_ml_per_s": 0.5}))
            .unwrap();
    }
}
