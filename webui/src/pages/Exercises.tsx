import { useState } from 'react';
import type { Exercise } from '../api/types';
import { Card, ErrorBox, Loading, Notice } from '../components';
import { useSession } from '../context';
import { useAction, useAsync, useInterval } from '../hooks';

export function ExercisesPage() {
  const action = useAction();
  const { client, user } = useSession();
  const list = useAsync(() => client.exercises(), [client]);
  const [open, setOpen] = useState<string>();
  const remove = async (name: string) => {
    if (!window.confirm(`Delete the exercise ${name} and all its scores?`)) return;
    if (await action.run(() => client.deleteExercise(name)) && open === name) setOpen(undefined);
    list.reload();
  };
  return (
    <>
      <Card title="Exercises">
        <Loading show={list.loading && !list.data} />
        <ErrorBox error={list.error} />
        {list.data?.length ? (
          <table>
            <thead>
              <tr>
                <th>Exercise</th>
                <th>Objectives</th>
                <th>Points</th>
                <th>Ranges</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {list.data.map((x) => (
                <tr key={x.name}>
                  <td>
                    {x.title} <span className="muted small">{x.name}</span>
                  </td>
                  <td>{x.objectives}</td>
                  <td>{x.points}</td>
                  <td>{x.ranges.join(', ')}</td>
                  <td>
                    <button onClick={() => setOpen(open === x.name ? undefined : x.name)}>{open === x.name ? 'Close' : 'Open'}</button>{' '}
                    {user.isAdmin ? (
                      <button className="danger" disabled={action.busy} onClick={() => remove(x.name)}>
                        Delete
                      </button>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : list.data ? (
          <p className="muted">No exercises for your ranges.</p>
        ) : null}
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>
      {open ? <Play key={open} name={open} /> : null}
      {user.isAdmin ? <Manage onChange={list.reload} /> : null}
    </>
  );
}

function Play({ name }: { name: string }) {
  const { client } = useSession();
  const ex = useAsync(() => client.exercise(name), [client, name]);
  const board = useAsync(() => client.scoreboard(name), [client, name]);
  useInterval(board.reload, 30000);
  const reload = () => {
    ex.reload();
    board.reload();
  };
  return (
    <>
      <Card title={ex.data ? `${ex.data.title}: range ${ex.data.rangeID}, ${ex.data.points} points` : name}>
        <Loading show={ex.loading && !ex.data} />
        <ErrorBox error={ex.error} />
        {ex.data?.description ? <p>{ex.data.description}</p> : null}
        {ex.data?.objectives.map((o) => <Objective key={o.id} exercise={name} o={o} onChange={reload} />)}
      </Card>
      <Card title="Scoreboard">
        <ErrorBox error={board.error} />
        <table>
          <thead>
            <tr>
              <th>#</th>
              <th>Range</th>
              <th>Points</th>
              <th>Solved</th>
              <th>Last solve</th>
            </tr>
          </thead>
          <tbody>
            {(board.data ?? []).map((s) => (
              <tr key={s.rangeID}>
                <td>{s.rank}</td>
                <td>{s.rangeID}</td>
                <td>{s.points}</td>
                <td>{s.solved}</td>
                <td>{s.lastSolve ? new Date(s.lastSolve).toLocaleString() : ''}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
    </>
  );
}

function Objective({ exercise, o, onChange }: { exercise: string; o: Exercise['objectives'][number]; onChange: () => void }) {
  const { client } = useSession();
  const action = useAction();
  const [answer, setAnswer] = useState('');
  const [wrong, setWrong] = useState(false);
  const submit = async () => {
    const r = (await action.run(() => client.submitAnswer(exercise, o.id, answer), () => undefined)) as { correct: boolean } | undefined;
    setWrong(r?.correct === false);
    if (r?.correct) onChange();
  };
  const hint = async (n: number, cost: number) => {
    if (cost > 0 && !window.confirm(`This hint costs ${cost} points. Reveal it?`)) return;
    await action.run(() => client.revealHint(exercise, o.id, n), () => undefined);
    onChange();
  };
  return (
    <section className="objective">
      <b>{o.title}</b> <span className="muted small">{o.points} points</span>{' '}
      {o.solved ? <span className="badge ok">solved{o.solvedBy ? ` by ${o.solvedBy}` : ''}</span> : null}
      {o.description ? <p className="pre">{o.description}</p> : null}
      {o.hints.map((h, i) =>
        h.text ? (
          <p className="small" key={i}>
            Hint {i + 1}: {h.text}
          </p>
        ) : (
          <button className="link" key={i} disabled={action.busy} onClick={() => hint(i + 1, h.cost)}>
            Reveal hint {i + 1} (−{h.cost})
          </button>
        ),
      )}
      {!o.solved ? (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <input
            placeholder="Answer"
            aria-label={`Answer for ${o.title}`}
            value={answer}
            onChange={(e) => {
              setAnswer(e.target.value);
              setWrong(false);
            }}
            required
          />
          <button type="submit" disabled={action.busy}>
            Submit
          </button>
          {wrong ? <span className="badge state-error">wrong answer</span> : null}
        </form>
      ) : null}
      <ErrorBox error={action.error} />
    </section>
  );
}

const EXAMPLE = `title: Corp breach
description: Get from the web server to domain admin.
objectives:
  - id: foothold
    title: Read /root/flag.txt on the web server
    points: 100
    answers: ["FLAG{example}"]
    hints:
      - {text: "Which ports are open?", cost: 10}
`;

function Manage({ onChange }: { onChange: () => void }) {
  const { client } = useSession();
  const action = useAction();
  const [name, setName] = useState('');
  const [yaml, setYaml] = useState(EXAMPLE);
  const [ranges, setRanges] = useState('');
  const run = async (fn: () => Promise<unknown>) => {
    await action.run(fn);
    onChange();
  };
  return (
    <Card title="Manage (admin)">
      <div className="row wrap">
        <input placeholder="Exercise name, e.g. corp-breach" value={name} onChange={(e) => setName(e.target.value)} />
        <button className="primary" disabled={action.busy || !name.trim()} onClick={() => run(() => client.saveExercise(name.trim(), yaml))}>
          Save exercise
        </button>
        <input placeholder="Range IDs that play it" value={ranges} onChange={(e) => setRanges(e.target.value)} />
        <button
          disabled={action.busy || !name.trim()}
          onClick={() => run(() => client.assignExercise(name.trim(), ranges.split(/[\s,]+/).filter(Boolean)))}
        >
          Set ranges
        </button>
      </div>
      <textarea className="code" rows={14} spellCheck={false} aria-label="Exercise YAML" value={yaml} onChange={(e) => setYaml(e.target.value)} />
      <p className="muted small">Saving replaces an exercise of the same name. Answers are never shown to players.</p>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
