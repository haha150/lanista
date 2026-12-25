//! Exercise files, answers and scores, without any input or output.

use crate::range_config::text;
use anyhow::{Context, bail, ensure};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// A hint may cost points.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hint {
    #[serde(deserialize_with = "text")]
    pub text: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub cost: i64,
}

/// One thing to find or do. Any of the answers solves it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Objective {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub title: String,
    #[serde(deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    pub category: String,
    pub points: i64,
    #[serde(deserialize_with = "texts")]
    pub answers: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub case_sensitive: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<Hint>,
}

/// The exercise file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Definition {
    #[serde(deserialize_with = "text")]
    pub title: String,
    #[serde(deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub objectives: Vec<Objective>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde wants it so
fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn texts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    struct Text(#[serde(deserialize_with = "text")] String);
    Ok(Vec::<Text>::deserialize(d)?
        .into_iter()
        .map(|t| t.0)
        .collect())
}

/// Names of exercises and objectives.
pub fn is_id(id: &str) -> bool {
    let ok = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    (1..=40).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(ok)
}

/// Reads and checks an exercise file.
pub fn parse(yaml: &str) -> anyhow::Result<Definition> {
    // This one refuses a key that is there twice
    serde_yaml::from_str::<serde_yaml::Value>(yaml)?;
    let mut exercise: Definition = crate::range_config::from_yaml(yaml.as_bytes())?;
    keep_answers_as_written(yaml, &mut exercise);
    ensure!(
        !exercise.title.trim().is_empty() && !exercise.objectives.is_empty(),
        "an exercise needs a title and at least one objective"
    );
    let mut seen = HashSet::new();
    for (i, o) in exercise.objectives.iter().enumerate() {
        ensure!(
            is_id(&o.id),
            "objective {}: id must be lowercase letters, digits and dashes",
            i + 1
        );
        ensure!(seen.insert(&o.id), "objective id {:?} is used twice", o.id);
        check(o).with_context(|| format!("objective {}", o.id))?;
    }
    Ok(exercise)
}

fn check(o: &Objective) -> anyhow::Result<()> {
    ensure!(!o.title.trim().is_empty(), "title is missing");
    ensure!((0..=100_000).contains(&o.points), "points must be 0-100000");
    ensure!(!o.answers.is_empty(), "at least one answer is needed");
    if o.answers.iter().any(|a| a.trim().is_empty()) {
        bail!("empty answer");
    }
    let mut cost: i64 = 0;
    for h in &o.hints {
        ensure!(
            !h.text.trim().is_empty() && h.cost >= 0,
            "hints need a text and a cost of 0 or more"
        );
        cost = cost.saturating_add(h.cost);
    }
    ensure!(
        cost <= o.points,
        "its hints cost more ({cost}) than it is worth ({})",
        o.points
    );
    Ok(())
}

/// An answer without quotes counts as it is written: `yes` is not `true`, and `1.10` is not `1.1`.
fn keep_answers_as_written(yaml: &str, exercise: &mut Definition) {
    #[derive(Deserialize)]
    struct File {
        objectives: Vec<Answers>,
    }
    #[derive(Deserialize)]
    struct Answers {
        answers: Vec<String>,
    }
    let Ok(file) = serde_yaml::from_str::<File>(yaml) else {
        return; // something is missing, and the checks say what
    };
    for (objective, written) in exercise.objectives.iter_mut().zip(file.objectives) {
        if objective.answers.len() == written.answers.len() {
            objective.answers = written.answers;
        }
    }
}

impl Objective {
    /// Compares hashes, so that the time says nothing about the answer.
    pub fn is_solved_by(&self, answer: &str) -> bool {
        let hash = |text: &str| {
            let text = text.trim();
            if self.case_sensitive {
                Sha256::digest(text)
            } else {
                Sha256::digest(text.to_lowercase())
            }
        };
        let got = hash(answer);
        self.answers
            .iter()
            .fold(false, |solved, a| solved | (hash(a) == got))
    }
}

impl Definition {
    pub fn objective(&self, id: &str) -> Option<&Objective> {
        self.objectives.iter().find(|o| o.id == id)
    }
}

/// An objective was solved, or a hint bought.
#[derive(Clone, Debug, Default)]
pub struct Event {
    pub range: String,
    pub objective: String,
    /// `solve` or `hint-1`.
    pub kind: String,
    pub user: String,
    pub at: DateTime<Utc>,
}

/// A line of the scoreboard.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub rank: usize,
    #[serde(rename = "rangeID")]
    pub range_id: String,
    pub points: i64,
    pub solved: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_solve: Option<String>,
}

/// Sorts ranges by points; of two with the same, the one that was there first wins. A hint costs only when the objective
/// is solved, so it never leaves a team below zero.
pub fn score(exercise: &Definition, ranges: &[String], events: &[Event]) -> Vec<Score> {
    let mut lines: Vec<(Option<DateTime<Utc>>, Score)> = ranges
        .iter()
        .map(|range| {
            let mine = || events.iter().filter(|e| e.range == *range);
            // Objectives that are not in the exercise any more do not count
            let solved: HashMap<&str, (&Objective, DateTime<Utc>)> = mine()
                .filter(|e| e.kind == "solve")
                .filter_map(|e| Some((&*e.objective, (exercise.objective(&e.objective)?, e.at))))
                .collect();
            let costs = mine().filter_map(|e| {
                let n: usize = e.kind.strip_prefix("hint-")?.parse().ok()?;
                let (objective, _) = solved.get(&*e.objective)?;
                Some(objective.hints.get(n.checked_sub(1)?)?.cost)
            });
            let last = solved.values().map(|(_, at)| *at).max();
            let line = Score {
                rank: 0,
                range_id: range.clone(),
                points: solved.values().map(|(o, _)| o.points).sum::<i64>() - costs.sum::<i64>(),
                solved: solved.len(),
                last_solve: last.map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true)),
            };
            (last, line)
        })
        .collect();
    lines.sort_by(|(a_last, a), (b_last, b)| {
        let key =
            |last: &Option<DateTime<Utc>>, s: &Score| (Reverse(s.points), last.is_none(), *last);
        (key(a_last, a), &a.range_id).cmp(&(key(b_last, b), &b.range_id))
    });
    let ranked = lines.into_iter().enumerate();
    ranked
        .map(|(i, (_, line))| Score {
            rank: i + 1,
            ..line
        })
        .collect()
}

/// The objectives for CTFd (Admin > Config > Backup > Import CSV > Challenges).
pub fn ctfd_csv(exercise: &Definition) -> String {
    let mut out = String::from("name,category,description,value,type,state,flags,hints\n");
    for o in &exercise.objectives {
        let flags: Vec<_> = o
            .answers
            .iter()
            .map(|a| {
                let mut flag = json!({"content": a.trim(), "type": "static"});
                if !o.case_sensitive {
                    flag["data"] = "case_insensitive".into();
                }
                flag
            })
            .collect();
        let hints: Vec<_> = o
            .hints
            .iter()
            .map(|h| json!({"content": h.text, "cost": h.cost}))
            .collect();
        let category = if o.category.is_empty() {
            &exercise.title
        } else {
            &o.category
        };
        let fields = [
            o.title.clone(),
            category.clone(),
            o.description.clone(),
            o.points.to_string(),
            "standard".into(),
            "visible".into(),
            json!(flags).to_string(),
            if hints.is_empty() {
                String::new()
            } else {
                json!(hints).to_string()
            },
        ];
        out += &fields.each_ref().map(|f| csv_field(f)).join(",");
        out.push('\n');
    }
    out
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) || text.starts_with([' ', '\t']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::EXERCISE;
    use super::*;

    #[test]
    fn mistakes_are_refused() {
        parse(EXERCISE).unwrap();
        for (what, from, to) in [
            ("typo", "points: 100", "poinst: 100"),
            ("duplicate id", "domain-admin", "foothold"),
            ("no answer", r#"answers: ["FLAG{first}"]"#, "answers: []"),
            ("blank answer", "FLAG{first}", "  "),
            ("hint cost", "cost: 20", "cost: 101"),
            (
                "huge cost",
                "cost: 20",
                "cost: 9223372036854775807}, {text: a, cost: 5",
            ),
            ("key twice", "points: 100", "points: 100\n    points: 200"),
            ("wrong id", "id: foothold", "id: Foot_hold"),
            ("wrong points", "points: 100", "points: 100001"),
        ] {
            assert!(EXERCISE.contains(from), "{what}");
            assert!(
                parse(&EXERCISE.replacen(from, to, 1)).is_err(),
                "{what} accepted"
            );
        }
        for bad in ["title: x", "", "- a"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn answers_count_as_they_are_written() {
        let text = "title: 2026\nobjectives:\n  - id: a\n    title: T\n    points: 1\n    hints:\n    case_sensitive: yes\n    \
                    answers: [yes, 1.10, 0445, 445, 'quoted', a b]\n";
        let exercise = parse(text).unwrap();
        let o = &exercise.objectives[0];
        assert_eq!(exercise.title, "2026");
        assert_eq!(o.answers, ["yes", "1.10", "0445", "445", "quoted", "a b"]);
        assert!(o.case_sensitive);
        assert!(o.is_solved_by(" yes ") && !o.is_solved_by("Yes") && !o.is_solved_by("true"));
        let stored = serde_json::to_value(&exercise).unwrap();
        let again: Definition = serde_json::from_value(stored).unwrap();
        assert_eq!(again.objectives[0].answers, o.answers);
    }

    #[test]
    fn scores() {
        let exercise = parse(EXERCISE).unwrap();
        let event = |range: &str, objective: &str, kind: &str, minute: i64| Event {
            range: range.into(),
            objective: objective.into(),
            kind: kind.into(),
            at: DateTime::UNIX_EPOCH + chrono::TimeDelta::minutes(minute),
            ..Event::default()
        };
        let events = [
            event("A", "domain-admin", "solve", 30),
            event("B", "domain-admin", "solve", 20), // the same points, but earlier
            event("C", "foothold", "solve", 5),
            event("C", "foothold", "hint-1", 4),
            event("C", "foothold", "hint-0", 4),
            event("C", "removed", "solve", 50),
            event("D", "foothold", "hint-1", 1), // costs nothing without a solution
        ];
        let ranges = ["E", "A", "B", "C", "D"].map(String::from);
        let lines = score(&exercise, &ranges, &events);
        let got: Vec<_> = lines
            .iter()
            .map(|s| (s.rank, s.range_id.as_str(), s.points, s.solved))
            .collect();
        assert_eq!(
            got,
            [
                (1, "B", 300, 1),
                (2, "A", 300, 1),
                (3, "C", 80, 1),
                (4, "D", 0, 0),
                (5, "E", 0, 0)
            ]
        );
        assert_eq!(lines[2].last_solve.as_deref(), Some("1970-01-01T00:05:00Z"));
    }

    #[test]
    fn csv_for_ctfd() {
        let csv = ctfd_csv(&parse(EXERCISE).unwrap());
        let rows: Vec<_> = csv.lines().collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[1],
            r#"Get a foothold,Corp breach,,100,standard,visible,"[{""content"":""FLAG{first}"",""data"":""case_insensitive"",""type"":""static""}]","[{""content"":""Look at the web server"",""cost"":20}]""#
        );
        // JSON survives the comma, where the plain format of CTFd would split
        assert_eq!(
            rows[2],
            r#"Become domain admin,Corp breach,,300,standard,visible,"[{""content"":""S3cret, really"",""type"":""static""},{""content"":""other"",""type"":""static""}]","#
        );
        assert_eq!(csv_field(" a"), "\" a\"");
    }
}
