//! A peer's script: the records of the characters it plays, by the tick each is given
//! before (`docs/design/rollback.md`, *As built: the page as a peer*). An agent playing a
//! peer, a test of the rollback and the command line's `join --script` give a peer's input as
//! data: a JSON list of `{tick, input}`, `input` being the parameters of `sim.input` for the
//! tick `tick` steps (`entity` left out: the host adds the character the peer plays). A tick
//! with no record is given none: the other peers predict the tick before, as they do for any
//! peer that sends nothing ([`Script::records_for`]). The page reads one from `?script=<url>`.

use serde_json::Value;

use crate::error::NetError;

/// A peer's script: its records in tick order, and how many were given.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    records: Vec<(u64, Value)>,
    /// The records given so far, in order: the next one is `records[given]`.
    given: usize,
}

impl Script {
    /// Reads a script out of the JSON a file or a page holds: a list of `{tick, input}`, in
    /// any tick order. The error names what is wrong with it, as the command line does.
    pub fn from_json(value: &Value) -> Result<Script, NetError> {
        let list = value.as_array().ok_or_else(|| {
            NetError::Script("the script is not a JSON list of {tick, input}".to_string())
        })?;
        let mut records = Vec::with_capacity(list.len());
        for item in list {
            let tick = item.get("tick").and_then(Value::as_u64).ok_or_else(|| {
                NetError::Script("a record of the script has no `tick`".to_string())
            })?;
            let input = item
                .get("input")
                .filter(|input| input.is_object())
                .ok_or_else(|| {
                    NetError::Script(format!("the record of tick {tick} has no `input` object"))
                })?
                .clone();
            records.push((tick, input));
        }
        records.sort_by_key(|(tick, _)| *tick);
        Ok(Script { records, given: 0 })
    }

    /// The records given before tick `tick` steps, in the file's order. The records of ticks
    /// that went by are dropped, not given: a peer that joined late stands ahead of the
    /// script's start and gives nothing for ticks that were confirmed.
    pub fn records_for(&mut self, tick: u64) -> Vec<Value> {
        while self
            .records
            .get(self.given)
            .is_some_and(|(at, _)| *at < tick)
        {
            self.given = self.given.saturating_add(1);
        }
        let mut out = Vec::new();
        while let Some((at, input)) = self.records.get(self.given) {
            if *at > tick {
                break;
            }
            out.push(input.clone());
            self.given = self.given.saturating_add(1);
        }
        out
    }

    /// Forgets the records of the ticks before `tick`: where a script stands once the peer
    /// it belongs to stands at `tick`.
    pub fn seek(&mut self, tick: u64) {
        while self
            .records
            .get(self.given)
            .is_some_and(|(at, _)| *at < tick)
        {
            self.given = self.given.saturating_add(1);
        }
    }

    /// Whether every record was given.
    pub fn done(&self) -> bool {
        self.given >= self.records.len()
    }

    /// The last tick the script gives a record before, `None` for an empty script.
    pub fn last_tick(&self) -> Option<u64> {
        self.records.last().map(|(tick, _)| *tick)
    }

    /// Where the script stands, for a page or a tool: `{records, given, next_tick, done}`.
    pub fn state_json(&self) -> Value {
        serde_json::json!({
            "records": self.records.len(),
            "given": self.given,
            "next_tick": self.records.get(self.given).map(|(tick, _)| *tick),
            "last_tick": self.last_tick(),
            "done": self.done(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A script is read in any tick order, keeps only whole ticks and input objects, and
    /// says what is wrong otherwise.
    #[test]
    fn a_script_is_read_in_tick_order_and_a_bad_one_names_what_is_wrong() {
        let script = Script::from_json(&json!([
            {"tick": 30, "input": {"forward": 1, "jump": true}},
            {"tick": 1, "input": {"forward": 1}},
            {"tick": 1, "input": {"run": true}}
        ]))
        .unwrap();
        assert_eq!(script.last_tick(), Some(30));
        assert_eq!(
            script.records.len(),
            3,
            "every record is kept, in file order by tick"
        );
        assert_eq!(script.records[0].0, 1);
        assert_eq!(
            script.records[1].0, 1,
            "two records of one tick keep their order"
        );
        assert!(!script.done());
        assert_eq!(script.state_json()["records"], 3);
        assert_eq!(script.state_json()["next_tick"], 1);
        for (bad, said) in [
            (json!({"tick": 1}), "not a JSON list of {tick, input}"),
            (
                json!([{"input": {}}]),
                "a record of the script has no `tick`",
            ),
            (
                json!([{"tick": 1}]),
                "the record of tick 1 has no `input` object",
            ),
            (
                json!([{"tick": 1, "input": 3}]),
                "the record of tick 1 has no `input` object",
            ),
            (
                json!([{"tick": -1, "input": {}}]),
                "a record of the script has no `tick`",
            ),
        ] {
            let e = Script::from_json(&bad).unwrap_err();
            assert!(e.to_string().contains(said), "{bad}: {e}");
        }
    }

    /// The records of a tick come out once, those of the ticks before it are dropped, and a
    /// tick without one gives none.
    #[test]
    fn the_records_of_a_tick_come_out_once_and_the_earlier_ones_are_dropped() {
        let mut script = Script::from_json(&json!([
            {"tick": 1, "input": {"forward": 1}},
            {"tick": 3, "input": {"forward": 0.5}},
            {"tick": 3, "input": {"right": 1}},
            {"tick": 5, "input": {"jump": true}}
        ]))
        .unwrap();
        assert_eq!(script.records_for(1), vec![json!({"forward": 1})]);
        assert_eq!(
            script.records_for(2),
            Vec::<Value>::new(),
            "a tick without a record"
        );
        assert_eq!(
            script.records_for(3),
            vec![json!({"forward": 0.5}), json!({"right": 1})]
        );
        assert_eq!(script.records_for(3), Vec::<Value>::new(), "given once");
        // A late joiner stands at tick 9 when it first gives: everything before is dropped,
        // and a record of a tick that went by is never given.
        let mut late = Script::from_json(&script_json()).unwrap();
        assert_eq!(
            late.records_for(9),
            Vec::<Value>::new(),
            "the records of ticks 1 to 5 are dropped"
        );
        assert!(late.done());
        let mut late = Script::from_json(&script_json()).unwrap();
        late.seek(4);
        assert_eq!(late.records_for(5), vec![json!({"jump": true})]);
        assert!(late.done());
        assert_eq!(script.records_for(4), Vec::<Value>::new());
        assert_eq!(script.records_for(5), vec![json!({"jump": true})]);
        assert!(script.done());
        assert_eq!(script.state_json()["given"], 4);
        assert_eq!(script.state_json()["next_tick"], serde_json::Value::Null);
        let empty = Script::from_json(&json!([])).unwrap();
        assert!(empty.done());
        assert_eq!(empty.last_tick(), None);
        let mut empty = empty;
        assert_eq!(empty.records_for(1), Vec::<Value>::new());
    }

    fn script_json() -> Value {
        json!([
            {"tick": 1, "input": {"forward": 1}},
            {"tick": 3, "input": {"forward": 0.5}},
            {"tick": 5, "input": {"jump": true}}
        ])
    }
}
