import type React from 'react';
import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { ApiError, LanistaClient } from '../api/client';
import type { SignupState } from '../api/types';
import { ErrorBox, Loading } from '../components';
import { useInterval } from '../hooks';
import { Logo } from '../icons';
import { clearTicket, loadTicket, passwordProblem, saveTicket } from '../signup';

/** Without a session, also when somebody is signed in: this is about a new account. */
const CLIENT = new LanistaClient({ baseUrl: '', apiKey: '' });

interface Props {
  invite: string;
  signedInAs?: string;
  /** The password is empty after a reload. */
  onReady: (userID: string, password: string) => Promise<void>;
}

/** Where an invite link leads. */
export function SignUpPage({ invite, signedInAs, onReady }: Props) {
  const [ticket, setTicket] = useState(() => loadTicket(invite));
  const [status, setStatus] = useState<{ state: SignupState; userID: string }>();
  const [password, setPassword] = useState('');
  const [error, setError] = useState<unknown>();

  useEffect(() => {
    document.title = 'New account · Lanista';
  }, []);
  const startOver = useCallback(() => {
    clearTicket();
    setTicket('');
    setStatus(undefined);
    setPassword('');
    setError(undefined);
  }, []);
  const look = useCallback(async () => {
    if (!ticket) return;
    try {
      setStatus(await CLIENT.signupStatus(ticket));
      setError(undefined);
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) startOver(); // it is too old
      else setError(e);
    }
  }, [ticket, startOver]);
  useEffect(() => void look(), [look]);
  const open = status?.state !== 'done' && status?.state !== 'rejected';
  useInterval(() => void look(), status?.state === 'approved' ? 2000 : 5000, ticket !== '' && open);

  return (
    <div className="login">
      <div className="card">
        <div className="brand">
          <Logo /> Lanista
        </div>
        {signedInAs ? (
          <p className="alert muted small">
            You are signed in as {signedInAs}. This page makes another account. <a href="#/">Back to Lanista</a>
          </p>
        ) : null}
        {!ticket ? (
          <SignUpForm
            invite={invite}
            onSent={(sent, state, userID, typed) => {
              saveTicket({ invite, ticket: sent });
              setPassword(typed);
              setStatus({ state, userID });
              setTicket(sent);
            }}
          />
        ) : status ? (
          <SignUpState
            {...status}
            startOver={startOver}
            signIn={async () => {
              clearTicket();
              await onReady(status.userID, password);
            }}
          />
        ) : (
          <Loading show={!error} />
        )}
        <ErrorBox error={error} />
      </div>
    </div>
  );
}

export function SignUpState({ state, userID, signIn, startOver }: { state: SignupState; userID: string; signIn: () => void; startOver: () => void }) {
  switch (state) {
    case 'waiting':
      return (
        <div role="status">
          <h2>Almost done, {userID}</h2>
          <p>An admin has to approve your account. This page shows when it is ready. You can close it and open the link again later, in this browser.</p>
        </div>
      );
    case 'approved':
      return (
        <div role="status">
          <h2>Your account is being made</h2>
          <p>This takes about a minute.</p>
        </div>
      );
    case 'done':
      return (
        <div role="status">
          <h2>Your account is ready</h2>
          <p>
            Your user ID is <b>{userID}</b>.
          </p>
          <button className="primary" onClick={signIn}>
            Sign in
          </button>
        </div>
      );
    case 'rejected':
      return (
        <div role="status">
          <h2>Not approved</h2>
          <p>An admin has not approved this account. Ask them why, if you did not expect that.</p>
          <button onClick={startOver}>Try again</button>
        </div>
      );
    default:
      return (
        <div role="status">
          <h2>Something went wrong</h2>
          <p>Lanista could not make your account. An admin has to look at it: they see the reason, and can try again. You do not have to do anything.</p>
        </div>
      );
  }
}

function SignUpForm({ invite, onSent }: { invite: string; onSent: (ticket: string, state: SignupState, userID: string, password: string) => void }) {
  const [approve, setApprove] = useState<boolean>();
  const [checkError, setCheckError] = useState<unknown>();
  const [form, setForm] = useState({ name: '', userID: '', password: '', again: '' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  useEffect(() => {
    CLIENT.checkInvite(invite)
      .then((r) => setApprove(r.approve))
      .catch(setCheckError);
  }, [invite]);

  if (checkError) {
    if (!(checkError instanceof ApiError && checkError.status === 404)) return <ErrorBox error={checkError} />;
    return (
      <div role="alert">
        <h2>This link does not work</h2>
        <p>It is not complete, too old, used up or deleted. Ask the person who gave it to you for a new one.</p>
      </div>
    );
  }
  if (approve === undefined) return <Loading show />;

  const send = async (e: FormEvent) => {
    e.preventDefault();
    const problem = passwordProblem(form.password, form.again);
    setError(problem || undefined);
    if (problem) return;
    setBusy(true);
    const userID = form.userID.trim();
    try {
      const r = await CLIENT.signUp(invite, userID, form.name.trim(), form.password);
      onSent(r.ticket, r.state, userID, form.password);
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };
  const set = (key: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement>) => setForm((f) => ({ ...f, [key]: e.target.value }));
  return (
    <form onSubmit={send}>
      <h2>Make your account</h2>
      <label className="field">
        Your name
        <input value={form.name} onChange={set('name')} autoComplete="name" maxLength={64} autoFocus required />
      </label>
      <label className="field">
        User ID
        <input
          value={form.userID}
          onChange={set('userID')}
          placeholder="JD"
          pattern="[A-Za-z][A-Za-z0-9]{0,19}"
          title="Letters and digits, 20 at most, and a letter first"
          autoComplete="username"
          autoCapitalize="characters"
          spellCheck={false}
          required
        />
        <span className="muted small">Short, for example your initials. You sign in with it, and your range gets this name.</span>
      </label>
      <label className="field">
        Password
        <input type="password" value={form.password} onChange={set('password')} autoComplete="new-password" minLength={8} required />
      </label>
      <label className="field">
        Password again
        <input type="password" value={form.again} onChange={set('again')} autoComplete="new-password" required />
      </label>
      <ErrorBox error={error} />
      <button className="primary" type="submit" disabled={busy}>
        {busy ? 'Sending…' : approve ? 'Ask for an account' : 'Make my account'}
      </button>
      {approve ? <p className="muted small">An admin has to approve it after that.</p> : null}
    </form>
  );
}
