use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Matches};
use crate::root::{Ctx, Exit};
use crate::table::Table;
use crate::utils::{decode, escape, print_result, read_file};
use crate::{log, out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("exercise", "Objectives and scoring for ranges")
            .aliases(&["exercises"])
            .long(
                "An exercise is a list of objectives with answers and points. Admins create it from a YAML file and\n\
                 choose the ranges that play it; everybody with access to a range plays as one team.",
            )
            .sub(Command::new("list", "List the exercises you can see").args(Args::None).run(list))
            .sub(
                Command::new("show <name>", "Show the objectives and your range's progress")
                    .args(Args::Exact(1))
                    .run(|ctx, m| {
                        out!("{}", render(&decode(&ctx.get(&path(m, ""))?)?));
                        Ok(())
                    }),
            )
            .sub(
                Command::new("submit <name> <objective> <answer>", "Submit an answer").args(Args::Exact(3)).run(submit),
            )
            .sub(
                Command::new(
                    "hint <name> <objective> <number>",
                    "Reveal a hint; its cost is deducted from the objective",
                )
                .args(Args::Exact(3))
                .run(hint),
            )
            .sub(Command::new("scoreboard <name>", "Show the ranking").args(Args::Exact(1)).run(scoreboard))
            .sub(
                Command::new("set <name> <file.yml>", "Create or replace an exercise (admin)")
                    .args(Args::Exact(2))
                    .run(set),
            )
            .sub(
                Command::new(
                    "assign <name> [rangeID...]",
                    "Set the ranges that play an exercise (admin; replaces the list)",
                )
                .args(Args::AtLeast(1))
                .run(|ctx, m| print_result(&ctx.post(&path(m, "/ranges"), &json!({"rangeIDs": m.args[1..]}))?)),
            )
            .sub(
                Command::new(
                    "export <name>",
                    "Print the challenges as CSV for CTFd's importer (admin; contains the answers)",
                )
                .args(Args::Exact(1))
                .run(|ctx, m| {
                    log::stdout(&ctx.get(&path(m, "/ctfd"))?);
                    Ok(())
                }),
            )
            .sub(
                Command::new("rm <name>", "Delete an exercise and its scores (admin)")
                    .args(Args::Exact(1))
                    .run(|ctx, m| print_result(&ctx.delete(&path(m, ""))?)),
            ),
    );
}

fn path(m: &Matches, rest: &str) -> String {
    format!("/exercises/{}{rest}", escape(&m.args[0]))
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Exercise {
        name: String,
        title: String,
        objectives: i64,
        points: i64,
        ranges: Vec<String>,
    }
    let exercises: Vec<Exercise> = decode(&ctx.get("/exercises")?)?;
    let mut table = Table::new(["Name", "Title", "Objectives", "Points", "Ranges"]).no_wrap();
    for x in exercises {
        table.row([
            x.name,
            x.title,
            x.objectives.to_string(),
            x.points.to_string(),
            x.ranges.join(", "),
        ]);
    }
    table.print();
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Exercise {
    title: String,
    description: String,
    #[serde(rename = "rangeID")]
    range_id: String,
    points: i64,
    solved: i64,
    objectives: Vec<Objective>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Objective {
    id: String,
    title: String,
    description: String,
    points: i64,
    solved: bool,
    hints: Vec<Hint>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Hint {
    cost: i64,
    /// Empty until somebody paid for it.
    text: String,
}

fn render(x: &Exercise) -> String {
    let (total, range) = (x.objectives.len(), &x.range_id);
    let mut out = format!(
        "{} (range {range}: {} points, {} of {total} solved)\n",
        x.title, x.points, x.solved
    );
    if !x.description.is_empty() {
        out += &format!("{}\n", x.description);
    }
    for objective in &x.objectives {
        let mark = if objective.solved { "x" } else { " " };
        out += &format!(
            "\n[{mark}] {}: {} ({} points)\n",
            objective.id, objective.title, objective.points
        );
        if !objective.description.is_empty() {
            out += &format!("    {}\n", objective.description);
        }
        for (number, hint) in (1..).zip(&objective.hints) {
            out += &match hint.text.as_str() {
                "" => format!("    Hint {number}: costs {} points\n", hint.cost),
                text => format!("    Hint {number}: {text}\n"),
            };
        }
    }
    out
}

fn submit(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Verdict {
        correct: bool,
        result: String,
    }
    let body = json!({"objective": m.args[1], "answer": m.args[2]});
    let verdict: Verdict = decode(&ctx.post(&path(m, "/submit"), &body)?)?;
    outln!("{}", verdict.result);
    if verdict.correct {
        Ok(())
    } else {
        Err(Exit(1).into())
    }
}

fn hint(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let number: i64 = m.args[2]
        .parse()
        .ok()
        .context("the hint must be a number")?;
    let body = json!({"objective": m.args[1], "hint": number});
    outln!(
        "{}",
        decode::<Hint>(&ctx.post(&path(m, "/hint"), &body)?)?.text
    );
    Ok(())
}

fn scoreboard(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Team {
        rank: i64,
        #[serde(rename = "rangeID")]
        range_id: String,
        points: i64,
        solved: i64,
        #[serde(rename = "lastSolve")]
        last_solve: String,
    }
    let teams: Vec<Team> = decode(&ctx.get(&path(m, "/scoreboard"))?)?;
    let mut table = Table::new(["Rank", "Range", "Points", "Solved", "Last solve"]).no_wrap();
    for team in teams {
        let [rank, points, solved] = [team.rank, team.points, team.solved].map(|n| n.to_string());
        table.row([rank, team.range_id, points, solved, team.last_solve]);
    }
    table.print();
    Ok(())
}

fn set(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let definition = String::from_utf8_lossy(&read_file(&m.args[1])?).into_owned();
    print_result(&ctx.put(&path(m, ""), &json!({"definition": definition}))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders() {
        let exercise = decode(
            br#"{"title":"Corp","rangeID":"RA","points":80,"solved":1,"objectives":[
                {"id":"foothold","title":"Get in","points":100,"solved":true,"hints":[{"cost":20,"text":"web"},{"cost":5}]},
                {"id":"da","title":"DA","points":300}]}"#,
        );
        let want = "Corp (range RA: 80 points, 1 of 2 solved)\n\n\
                    [x] foothold: Get in (100 points)\n    Hint 1: web\n    Hint 2: costs 5 points\n\n\
                    [ ] da: DA (300 points)\n";
        assert_eq!(render(&exercise.unwrap()), want);
    }
}
