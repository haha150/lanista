import { useState, type FormEvent } from 'react';
import { allowSummary, installFailures } from '../api/client';
import type { Blueprint, InstallResult } from '../api/types';
import { Card, download, ErrorBox, Loading, Notice, PickButton } from '../components';
import { useSession } from '../context';
import { useAction, useAsync } from '../hooks';

const installed = (r: unknown) => {
  const failed = installFailures(r as InstallResult);
  return failed.length ? `Installed, except:\n${failed.join('\n')}` : 'Installed';
};

export function BlueprintsPage() {
  const { client, user, settings } = useSession();
  const list = useAsync(() => client.blueprints(), [client]);
  const action = useAction();
  const [open, setOpen] = useState<string>();
  const [form, setForm] = useState({ id: '', name: '', description: '' });
  const target = settings.rangeID ? `range ${settings.rangeID}` : 'your default range';
  const shown = list.data?.find((b) => b.blueprintID === open);

  const run = async (fn: () => Promise<unknown>, msg?: (r: unknown) => string) => {
    await action.run(fn, msg);
    list.reload();
  };
  const save = (e: FormEvent) => {
    e.preventDefault();
    void run(() => client.saveBlueprint(form.id.trim(), form.name.trim(), form.description.trim()));
  };
  const set = (k: keyof typeof form) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [k]: e.target.value }));

  return (
    <>
      <Card title="Your blueprints" actions={<button className="link" onClick={list.reload}>refresh</button>}>
        <p className="muted small">Ready-made range configs. Build the templates one needs (see Details), use it for a range, then deploy.</p>
        <Loading show={list.loading && !list.data} />
        <ErrorBox error={list.error} />
        {list.data?.length ? (
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>Blueprint</th>
                  <th>Owner</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {list.data.map((b) => (
                  <tr key={b.blueprintID}>
                    <td>
                      {b.name || b.blueprintID} <span className="muted small">{b.blueprintID}</span>
                      <div className="muted small">{b.description}</div>
                    </td>
                    <td>{b.ownerUserID}</td>
                    <td className="nowrap">
                      <button
                        disabled={action.busy}
                        onClick={() =>
                          window.confirm(`Replace the config of ${target} with ${b.name || b.blueprintID}? Nothing changes on the VMs until you deploy.`) &&
                          run(() => client.applyBlueprint(b.blueprintID))
                        }
                      >
                        Use for {target}
                      </button>{' '}
                      <button onClick={() => setOpen(open === b.blueprintID ? undefined : b.blueprintID)}>{open === b.blueprintID ? 'Close' : 'Details'}</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : list.data ? (
          <p>None yet. Save your range as one, or add a source below.</p>
        ) : null}
        <form className="row wrap" onSubmit={save}>
          <input placeholder="ID, e.g. web-lab" value={form.id} onChange={set('id')} required />
          <input placeholder="Name" value={form.name} onChange={set('name')} />
          <input placeholder="Description" value={form.description} onChange={set('description')} />
          <button type="submit" disabled={action.busy}>
            Save {target} as a blueprint
          </button>
          <PickButton
            label="Import a file"
            accept=".tar.gz,.tgz"
            disabled={action.busy}
            title="A .tar.gz from Export. The ID on the left, if there is one, replaces the ID in the file."
            onPick={([f]) => void run(() => client.importBlueprint(f, form.id.trim()), (r) => `${(r as { blueprintID: string }).blueprintID}: ${installed(r)}`)}
          />
        </form>
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>
      {shown ? <DetailCard key={shown.blueprintID} b={shown} mine={user.isAdmin || shown.ownerUserID === user.userID} run={run} busy={action.busy} close={() => setOpen(undefined)} /> : null}
      <SourcesCard onInstalled={list.reload} />
    </>
  );
}

function DetailCard({ b, mine, run, busy, close }: { b: Blueprint; mine: boolean; run: (fn: () => Promise<unknown>, msg?: (r: unknown) => string) => Promise<void>; busy: boolean; close: () => void }) {
  const { client, user } = useSession();
  const id = b.blueprintID;
  const detail = useAsync(() => client.blueprint(id), [client, id]);
  const config = useAsync(() => client.blueprintConfig(id), [client, id]);
  const [copyID, setCopyID] = useState('');
  const [who, setWho] = useState('');
  const [kind, setKind] = useState<'user' | 'group'>('user');
  const templates = detail.data?.templateStatus ?? [];
  const roles = detail.data?.roleStatus ?? [];
  const notBuilt = templates.filter((t) => !t.built).map((t) => t.name);
  const missing = roles.filter((r) => !r.installed).map((r) => r.name);

  const share = (e: FormEvent) => {
    e.preventDefault();
    const name = who.trim();
    void run(async () => ({ result: allowSummary(await (kind === 'user' ? client.shareBlueprintWithUser(id, name) : client.shareBlueprintWithGroup(id, name)), 'Shared with') }));
    setWho('');
  };
  const people: { name: string; kind: string; remove: () => Promise<unknown> }[] = [
    ...(b.sharedUsers ?? []).map((name) => ({ name, kind: 'user', remove: () => client.unshareBlueprintWithUser(id, name) })),
    ...(b.sharedGroups ?? []).map((name) => ({ name, kind: 'group', remove: () => client.unshareBlueprintWithGroup(id, name) })),
  ];

  return (
    <Card title={b.name || id}>
      <Loading show={detail.loading && !detail.data} />
      <ErrorBox error={detail.error} />
      {detail.data ? (
        <dl className="facts">
          <dt>Templates</dt>
          <dd>
            {notBuilt.length ? (
              <>
                <b>Build these first:</b> {notBuilt.join(', ')} – <a href="#/templates">Templates</a>
              </>
            ) : (
              templates.length ? 'All built' : 'None needed'
            )}
          </dd>
          <dt>Roles</dt>
          <dd>
            {missing.length ? (
              <>
                Not installed: {missing.join(', ')}{' '}
                <button disabled={busy} onClick={() => run(() => client.installBlueprintRoles(id), installed).then(detail.reload)}>
                  Install
                </button>
              </>
            ) : (
              roles.length ? 'All installed' : 'None needed'
            )}
          </dd>
        </dl>
      ) : null}
      <details>
        <summary>Config</summary>
        <ErrorBox error={config.error} />
        <pre className="log">{config.data}</pre>
      </details>
      <form
        className="row wrap"
        onSubmit={(e) => {
          e.preventDefault();
          void run(() => client.copyBlueprint(id, copyID.trim(), copyID.trim()), (r) => `Copied to ${(r as { blueprintID: string }).blueprintID}`).then(() => setCopyID(''));
        }}
      >
        <input aria-label="ID of the copy" placeholder="ID of the copy" value={copyID} onChange={(e) => setCopyID(e.target.value)} required />
        <button type="submit" disabled={busy}>
          Copy
        </button>
        <button type="button" disabled={busy} title="A file that you can import on another server" onClick={() => run(async () => download(`${id.replace(/\//g, '_')}.tar.gz`, await client.exportBlueprint(id), 'application/gzip'), () => 'Exported')}>
          Export as a file
        </button>
      </form>
      {mine ? (
        <>
          <h3>Sharing</h3>
          {people.length ? (
            <ul>
              {people.map((p) => (
                <li key={p.kind + p.name}>
                  {p.kind} {p.name}{' '}
                  <button className="link" disabled={busy} onClick={() => run(p.remove, () => `No longer shared with ${p.name}`)}>
                    remove
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="muted small">Only you and the admins can use it.</p>
          )}
          {user.isAdmin ? null : <p className="muted small">You can share with people in groups that you manage. An admin can share it with anyone.</p>}
          <form className="row wrap" onSubmit={share}>
            <select value={kind} onChange={(e) => setKind(e.target.value as 'user' | 'group')} aria-label="Share with">
              <option value="user">User ID</option>
              <option value="group">Group</option>
            </select>
            <input value={who} onChange={(e) => setWho(e.target.value)} required aria-label="Name" />
            <button type="submit" disabled={busy}>
              Share
            </button>
            <span className="spacer" />
            <button
              type="button"
              className="danger"
              disabled={busy}
              onClick={() => window.confirm(`Delete blueprint ${id}? Ranges made from it stay.`) && run(() => client.deleteBlueprint(id)).then(close)}
            >
              Delete blueprint
            </button>
          </form>
        </>
      ) : null}
    </Card>
  );
}

function SourcesCard({ onInstalled }: { onInstalled: () => void }) {
  const { client, user } = useSession();
  const sources = useAsync(() => client.sources(), [client]);
  const action = useAction();
  const [url, setUrl] = useState('');
  const [ref, setRef] = useState('');
  const [open, setOpen] = useState<string>();

  const run = async (fn: () => Promise<unknown>, msg: string) => {
    const r = await action.run(fn, () => msg);
    sources.reload();
    return r;
  };
  const add = async (address: string, version = '') => {
    const r = await run(() => client.addSource(address, version), 'Added. Choose what to install from it.');
    if (!r) return;
    setUrl('');
    setRef('');
    setOpen((r as { sourceID: string }).sourceID);
  };

  return (
    <Card title="Sources">
      <p className="muted small">
        Git repositories with blueprints. What you install from them runs on the server, so only add sources you trust.
      </p>
      <ErrorBox error={sources.error} />
      {(sources.data ?? []).map((s) => (
        <div key={s.sourceID} className="objective">
          <div className="row wrap">
            <b>{s.name || s.sourceID}</b> <span className="muted small">{s.url}</span>
            <span className="spacer" />
            <button onClick={() => setOpen(open === s.sourceID ? undefined : s.sourceID)}>{open === s.sourceID ? 'Close' : 'Blueprints in it'}</button>
            {s.type === 'git' ? (
              <button disabled={action.busy} onClick={() => run(() => client.syncSource(s.sourceID), 'Up to date').then(() => setOpen(undefined))}>
                Check for updates
              </button>
            ) : null}
            <button
              className="danger"
              disabled={action.busy}
              onClick={() => window.confirm(`Remove source ${s.sourceID} and its blueprints? Installed templates and roles stay.`) && run(() => client.deleteSource(s.sourceID), 'Removed').then(onInstalled)}
            >
              Remove
            </button>
          </div>
          {s.lastSyncError ? <div className="alert error small">{s.lastSyncError}</div> : null}
          {open === s.sourceID ? <Catalog id={s.sourceID} onInstalled={onInstalled} /> : null}
        </div>
      ))}
      <form className="row wrap" onSubmit={(e: FormEvent) => (e.preventDefault(), void add(url.trim(), ref.trim()))}>
        <input placeholder="https://github.com/…" type="url" value={url} onChange={(e) => setUrl(e.target.value)} required style={{ minWidth: '22rem' }} />
        <input placeholder="Branch, tag or commit (optional)" value={ref} onChange={(e) => setRef(e.target.value)} />
        <button type="submit" disabled={action.busy}>
          {action.busy ? 'Working…' : 'Add source'}
        </button>
        {sources.data && !sources.data.some((s) => ['community', `${user.userID}-community`].includes(s.sourceID)) ? (
          <button type="button" disabled={action.busy} onClick={() => add('community')} title="GOAD, detection labs and many templates, by Bad Sector Labs">
            Add the community collection
          </button>
        ) : null}
      </form>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}

function Catalog({ id, onInstalled }: { id: string; onInstalled: () => void }) {
  const { client } = useSession();
  const catalog = useAsync(() => client.sourceCatalog(id), [client, id]);
  const action = useAction();
  const items = catalog.data?.blueprints.items ?? [];
  const install = async (blueprint: string) => {
    await action.run(() => client.installFromSource(id, [blueprint]), installed);
    catalog.reload();
    onInstalled();
  };
  return (
    <>
      <Loading show={catalog.loading && !catalog.data} />
      <ErrorBox error={catalog.error} />
      {catalog.data && !items.length ? <p className="muted">It has no blueprints.</p> : null}
      <ul>
        {items.map((b) => (
          <li key={b.id}>
            <b>{b.name || b.id}</b> <span className="muted small">{b.description}</span>{' '}
            {b.state === 'installed' ? (
              <span className="badge ok">installed</span>
            ) : (
              <button disabled={action.busy} onClick={() => install(b.id)}>
                {b.state === 'upgrade_available' ? 'Update' : 'Install'}
              </button>
            )}
          </li>
        ))}
      </ul>
      {action.busy ? <p className="muted small">Installing… Downloading the roles can take a few minutes.</p> : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </>
  );
}
