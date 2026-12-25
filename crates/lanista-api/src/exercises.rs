//! Exercises: objectives and scores on top of ranges.
//!
//! A range is a team: everybody with access to it shares its progress. Players never get the answers, and the text of a
//! hint only after they bought it.

mod rules;

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, Response, fail, json, ok};
use crate::models::{Exercise, ExerciseSubmission, Range, Table, User};
use chrono::{DateTime, TimeDelta, Utc};
use http::StatusCode;
use lanista_core::record::format_time;
use lanista_core::{Db, DbResult};
use rules::{Definition, Event, is_id, score};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

const MAX_WRONG_ANSWERS_PER_MINUTE: i64 = 10;

fn definition(exercise: &Exercise) -> Definition {
    exercise.get_json("definition").unwrap_or_default()
}

fn ranges(app: &App, exercise: &Exercise) -> DbResult<Vec<Range>> {
    Range::related(&app.db, exercise, "ranges")
}

fn range_ids(app: &App, exercise: &Exercise) -> DbResult<Vec<String>> {
    let ranges = ranges(app, exercise)?;
    Ok(ranges.iter().map(|r| r.range_id().to_owned()).collect())
}

/// What was solved and which hints were bought, in this order.
fn events(app: &App, exercise: &Exercise) -> DbResult<Vec<Event>> {
    let all = ExerciseSubmission::select(
        &app.db,
        "exercise = ? AND kind != 'wrong' ORDER BY created",
        &[&exercise.id()],
    )?;
    let ranges: HashMap<String, String> = Range::all(&app.db)?
        .iter()
        .map(|r| (r.id().to_owned(), r.range_id().to_owned()))
        .collect();
    let users: HashMap<String, String> = User::all(&app.db)?
        .iter()
        .map(|u| (u.id().to_owned(), u.user_id().to_owned()))
        .collect();
    Ok(all
        .iter()
        .map(|s| Event {
            range: ranges.get(s.range()).cloned().unwrap_or_default(),
            objective: s.objective().into(),
            kind: s.kind().into(),
            user: users.get(s.user()).cloned().unwrap_or_default(),
            at: s.created().unwrap_or_default(),
        })
        .collect())
}

fn not_found() -> ApiError {
    fail(StatusCode::NOT_FOUND, "exercise not found")
}

fn bad(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

fn admin_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "only admins can manage exercises",
    ))
}

/// The exercise in the address.
fn find(ctx: &Ctx) -> Result<Exercise, ApiError> {
    Exercise::find(&ctx.app.db, "name", ctx.param("name"))?.ok_or_else(not_found)
}

/// Admins, and users with access to a range that plays it.
fn can_see(ctx: &Ctx, exercise: &Exercise) -> Result<bool, ApiError> {
    Ok(ctx.caller_is_admin()
        || ranges(&ctx.app, exercise)?
            .iter()
            .any(|r| ctx.has_range_access(r.range_number())))
}

fn find_visible(ctx: &Ctx) -> Result<Exercise, ApiError> {
    let exercise = find(ctx)?;
    if can_see(ctx, &exercise)? {
        Ok(exercise)
    } else {
        Err(not_found())
    }
}

/// The exercise in the address and the range of the request, which must play it.
fn playing(ctx: &Ctx) -> Result<(Exercise, Range), ApiError> {
    let exercise = find_visible(ctx)?;
    let range = ctx.range()?;
    if !exercise.ranges().iter().any(|id| id == range.id()) {
        let message = format!("range {} does not play this exercise", range.range_id());
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok((exercise, range))
}

pub fn list_exercises(ctx: &Ctx) -> Answer {
    let mut list = Vec::new();
    for exercise in Exercise::select(&ctx.app.db, "1 ORDER BY name", &[])? {
        if !can_see(ctx, &exercise)? {
            continue;
        }
        let d = definition(&exercise);
        list.push(json!({
            "name": exercise.name(), "title": d.title, "description": d.description, "objectives": d.objectives.len(),
            "points": d.objectives.iter().map(|o| o.points).sum::<i64>(), "ranges": range_ids(&ctx.app, &exercise)?,
        }));
    }
    json(StatusCode::OK, &list)
}

/// Makes or replaces an exercise from its file.
pub fn put_exercise(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        definition: String,
    }
    admin_only(ctx)?;
    let name = ctx.param("name");
    if !is_id(name) {
        return Err(bad(
            "the exercise name must be lowercase letters, digits and dashes",
        ));
    }
    let request: Request = ctx.valid_json()?;
    let definition =
        rules::parse(&request.definition).map_err(|e| bad(format!("Exercise error: {e:#}")))?;
    let db = &ctx.app.db;
    let mut exercise = Exercise::find(db, "name", name)?.unwrap_or_else(Exercise::create);
    exercise
        .set("name", name)
        .set_json("definition", &definition);
    db.save(&mut exercise).map_err(|e| bad(e.to_string()))?;
    ok(format!(
        "Exercise {name} saved with {} objective(s)",
        definition.objectives.len()
    ))
}

pub fn delete_exercise(ctx: &Ctx) -> Answer {
    admin_only(ctx)?;
    ctx.app.db.delete(&*find(ctx)?)?;
    ok("exercise deleted, including its scores")
}

/// Sets which ranges play an exercise.
pub fn set_exercise_ranges(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        #[serde(rename = "rangeIDs")]
        range_ids: Vec<String>,
    }
    admin_only(ctx)?;
    let mut exercise = find(ctx)?;
    let request: Request = ctx.valid_json()?;
    let ids = crate::tailnets::range_records(&ctx.app, &request.range_ids)?;
    let count = ids.len();
    exercise.set("ranges", ids);
    ctx.app
        .db
        .save(&mut exercise)
        .map_err(|e| bad(e.to_string()))?;
    ok(format!("{count} range(s) now play this exercise"))
}

/// The objectives and the progress of the range.
pub fn get_exercise(ctx: &Ctx) -> Answer {
    // Only what a player may see: a field that is added to the file does not appear here by itself
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Shown<'a> {
        id: &'a str,
        title: &'a str,
        #[serde(skip_serializing_if = "str::is_empty")]
        description: &'a str,
        #[serde(skip_serializing_if = "str::is_empty")]
        category: &'a str,
        points: i64,
        hints: Vec<Value>,
        solved: bool,
        #[serde(skip_serializing_if = "str::is_empty")]
        solved_by: &'a str,
    }
    let (exercise, range) = playing(ctx)?;
    let d = definition(&exercise);
    let mut events = events(&ctx.app, &exercise)?;
    events.retain(|e| e.range == range.range_id());
    let show = |o| -> Shown {
        let o: &rules::Objective = o;
        let event = |kind: &str| {
            events
                .iter()
                .find(|e| e.objective == o.id && e.kind == kind)
        };
        let hint = |(i, h): (usize, &rules::Hint)| match event(&format!("hint-{}", i + 1)) {
            Some(_) => json!({"cost": h.cost, "text": h.text}),
            None => json!({"cost": h.cost}),
        };
        let solve = event("solve");
        Shown {
            id: &o.id,
            title: &o.title,
            description: &o.description,
            category: &o.category,
            points: o.points,
            hints: o.hints.iter().enumerate().map(hint).collect(),
            solved: solve.is_some(),
            solved_by: solve.map_or("", |e| &e.user),
        }
    };
    let objectives: Vec<_> = d.objectives.iter().map(show).collect();
    let score = &score(&d, &[range.range_id().into()], &events)[0];
    json(
        StatusCode::OK,
        &json!({"name": exercise.name(), "title": d.title, "description": d.description, "rangeID": range.range_id(),
            "points": score.points, "solved": score.solved, "objectives": objectives}),
    )
}

/// One range at one objective.
struct Attempt<'a> {
    exercise: &'a Exercise,
    range: &'a Range,
    user: &'a User,
    objective: &'a str,
}

impl Attempt<'_> {
    fn save(&self, db: &Db, kind: &str) -> DbResult<()> {
        let mut submission = ExerciseSubmission::create();
        submission
            .set("exercise", self.exercise.id())
            .set("range", self.range.id());
        submission
            .set("user", self.user.id())
            .set("objective", self.objective)
            .set("kind", kind);
        db.save(&mut submission)
    }

    fn count(&self, db: &Db, kind: &str, since: DateTime<Utc>) -> DbResult<i64> {
        db.count(
            "exercise_submissions",
            "exercise = ? AND `range` = ? AND objective = ? AND kind = ? AND created >= ?",
            &[
                &self.exercise.id(),
                &self.range.id(),
                &self.objective,
                &kind,
                &format_time(since),
            ],
        )
    }

    fn has(&self, db: &Db, kind: &str) -> DbResult<bool> {
        Ok(self.count(db, kind, DateTime::UNIX_EPOCH)? > 0)
    }
}

pub fn submit_exercise(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        objective: String,
        answer: String,
    }
    let (exercise, range) = playing(ctx)?;
    let request: Request = ctx.valid_json()?;
    let d = definition(&exercise);
    let o = d
        .objective(&request.objective)
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "no such objective"))?;
    let attempt = Attempt {
        exercise: &exercise,
        range: &range,
        user: ctx.user()?,
        objective: &o.id,
    };
    let answer = |correct: bool, result: String| {
        json(
            StatusCode::OK,
            &json!({"correct": correct, "result": result}),
        )
    };
    // One after the other: many answers at the same time must not get around the limit
    ctx.app.db.transaction(|db| {
        if attempt.has(db, "solve")? {
            return answer(true, "already solved".into());
        }
        let minute_ago = Utc::now() - TimeDelta::minutes(1);
        if attempt.count(db, "wrong", minute_ago)? >= MAX_WRONG_ANSWERS_PER_MINUTE {
            return Err(fail(
                StatusCode::TOO_MANY_REQUESTS,
                "too many wrong answers: wait a minute",
            ));
        }
        if !o.is_solved_by(&request.answer) {
            attempt.save(db, "wrong")?;
            return answer(false, "wrong answer".into());
        }
        attempt.save(db, "solve")?;
        answer(true, format!("correct: {} ({} points)", o.title, o.points))
    })
}

/// Shows a hint. Its cost is taken from the points for the objective, once.
pub fn reveal_exercise_hint(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        objective: String,
        /// The first one is 1.
        hint: usize,
    }
    let (exercise, range) = playing(ctx)?;
    let request: Request = ctx.valid_json()?;
    let d = definition(&exercise);
    let find = || {
        let o = d.objective(&request.objective)?;
        Some((o, o.hints.get(request.hint.checked_sub(1)?)?))
    };
    let (o, hint) = find().ok_or_else(|| fail(StatusCode::NOT_FOUND, "no such hint"))?;
    let attempt = Attempt {
        exercise: &exercise,
        range: &range,
        user: ctx.user()?,
        objective: &o.id,
    };
    let kind = format!("hint-{}", request.hint);
    ctx.app.db.transaction(|db| {
        if !attempt.has(db, &kind)? {
            attempt.save(db, &kind)?;
        }
        Ok::<_, ApiError>(())
    })?;
    json(StatusCode::OK, hint)
}

pub fn exercise_scoreboard(ctx: &Ctx) -> Answer {
    let exercise = find_visible(ctx)?;
    let events = events(&ctx.app, &exercise)?;
    let ranges = range_ids(&ctx.app, &exercise)?;
    json(
        StatusCode::OK,
        &score(&definition(&exercise), &ranges, &events),
    )
}

/// The objectives with their answers, for the importer of CTFd.
pub fn export_exercise_ctfd(ctx: &Ctx) -> Answer {
    admin_only(ctx)?;
    let csv = rules::ctfd_csv(&definition(&find(ctx)?));
    Ok(Response::bytes(StatusCode::OK, "text/csv", csv))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    pub const EXERCISE: &str = r#"
title: Corp breach
objectives:
  - id: foothold
    title: Get a foothold
    points: 100
    answers: ["FLAG{first}"]
    hints: [{text: "Look at the web server", cost: 20}]
  - {id: domain-admin, title: Become domain admin, points: 300, answers: ["S3cret, really", "other"], case_sensitive: true}
"#;

    #[test]
    fn a_team_plays() {
        let t = testing::app("");
        let (_, admin) = t.user("ADM", 4, true);
        let (alice_user, alice) = t.user("RA", 2, false);
        let (_, bob) = t.user("RB", 3, false);
        let ask = |method: &str, path: &str, key: &str, body: Value| {
            let (status, body) = t.call(method, &format!("/exercises{path}"), key, body);
            (status.as_u16(), body)
        };
        let file = json!({"definition": EXERCISE});
        assert_eq!(ask("PUT", "/corp", &alice, file.clone()).0, 403);
        assert_eq!(ask("PUT", "/Corp_1", &admin, file.clone()).0, 400);
        let (code, m) = ask("PUT", "/corp", &admin, json!({"definition": "title: x"}));
        let error = m["error"].as_str().unwrap();
        assert!(code == 400 && error.starts_with("Exercise error: "), "{m}");
        assert_eq!(
            ask("PUT", "/corp", &admin, file.clone()),
            (
                200,
                json!({"result": "Exercise corp saved with 2 objective(s)"})
            )
        );
        assert_eq!(ask("GET", "/corp", &alice, Value::Null).0, 404);
        assert_eq!(ask("GET", "", &alice, Value::Null).1, json!([]));
        let play = json!({"rangeIDs": ["RA"]});
        assert_eq!(ask("POST", "/corp/ranges", &alice, play.clone()).0, 403);
        assert_eq!(
            ask("POST", "/corp/ranges", &admin, json!({"rangeIDs": ["X"]})).0,
            404
        );
        assert_eq!(ask("POST", "/corp/ranges", &admin, play).0, 200);

        // Bob does not play
        let hint = json!({"objective": "foothold", "hint": 1});
        for (method, path) in [
            ("GET", "/corp"),
            ("POST", "/corp/submit"),
            ("POST", "/corp/hint"),
            ("GET", "/corp/scoreboard"),
        ] {
            assert_eq!(ask(method, path, &bob, hint.clone()).0, 404, "{path}");
        }
        assert_eq!(ask("GET", "/corp/ctfd", &alice, Value::Null).0, 403);
        assert_eq!(ask("GET", "/corp/ctfd", &admin, Value::Null).0, 200);
        assert_eq!(
            ask("GET", "/corp", &admin, Value::Null).0,
            403,
            "ADM does not play"
        );

        let (code, m) = ask("GET", "/corp", &alice, Value::Null);
        assert_eq!(code, 200);
        assert_eq!(m["objectives"][0]["hints"], json!([{"cost": 20}]));
        let (_, list) = ask("GET", "", &alice, Value::Null);
        assert_eq!(
            (&list[0]["objectives"], &list[0]["points"]),
            (&json!(2), &json!(400))
        );
        for secret in ["FLAG", "S3cret", "Look at", "answers"] {
            assert!(!m.to_string().contains(secret), "{m}");
            assert!(!list.to_string().contains(secret), "{list}");
        }

        for _ in 0..2 {
            // The second time must not cost again
            let (_, m) = ask("POST", "/corp/hint", &alice, hint.clone());
            assert_eq!(m, json!({"text": "Look at the web server", "cost": 20}));
        }
        for n in [0, 2] {
            let body = json!({"objective": "foothold", "hint": n});
            assert_eq!(ask("POST", "/corp/hint", &alice, body).0, 404);
        }
        let submit = |objective: &str, answer: &str| {
            let body = json!({"objective": objective, "answer": answer});
            ask("POST", "/corp/submit", &alice, body)
        };
        assert_eq!(submit("nothing", "x").0, 404);
        assert_eq!(submit("foothold", "nope").1["correct"], false);
        assert_eq!(
            submit("foothold", " flag{FIRST} ").1,
            json!({"correct": true, "result": "correct: Get a foothold (100 points)"})
        );
        for answer in ["x", "FLAG{first}"] {
            assert_eq!(submit("foothold", answer).1["result"], "already solved");
        }
        let (_, m) = ask("GET", "/corp", &alice, Value::Null);
        assert_eq!((&m["points"], &m["solved"]), (&json!(80), &json!(1)));
        assert_eq!(m["objectives"][0]["solvedBy"], "RA");
        assert_eq!(
            m["objectives"][0]["hints"][0]["text"],
            "Look at the web server"
        );

        assert_eq!(submit("domain-admin", "s3cret, REALLY").1["correct"], false);
        let tries = MAX_WRONG_ANSWERS_PER_MINUTE + 3;
        let refused = (0..tries).filter(|_| submit("domain-admin", "guess").0 == 429);
        assert_eq!(refused.count(), 4, "one was wrong already");
        assert_eq!(
            submit("domain-admin", "other").0,
            429,
            "the right one has to wait too"
        );
        let (_, board) = ask("GET", "/corp/scoreboard", &alice, Value::Null);
        assert_eq!(
            (&board[0]["rangeID"], &board[0]["points"]),
            (&json!("RA"), &json!(80))
        );

        // The database refuses a second solution too
        let exercise = Exercise::find(&t.db, "name", "corp").unwrap().unwrap();
        let range = Range::find(&t.db, "rangeID", "RA").unwrap().unwrap();
        let attempt = Attempt {
            exercise: &exercise,
            range: &range,
            user: &alice_user,
            objective: "foothold",
        };
        assert!(attempt.save(&t.db, "solve").is_err());

        // A new version keeps the ranges and scores
        assert_eq!(ask("PUT", "/corp", &admin, file).0, 200);
        assert_eq!(ask("GET", "/corp", &alice, Value::Null).1["solved"], 1);
        assert_eq!(ask("DELETE", "/corp", &alice, Value::Null).0, 403);
        assert_eq!(ask("DELETE", "/corp", &admin, Value::Null).0, 200);
        assert_eq!(t.db.count("exercise_submissions", "1", &[]).unwrap(), 0);
    }
}
