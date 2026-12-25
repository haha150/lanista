import { useCallback, useState } from 'react';
import { parseVars } from '../api/client';
import { Card, ErrorBox, Loading, LogHistory, LogViewer, Notice, PickButton } from '../components';
import { useSession } from '../context';
import { useAction, useAsync, useInterval } from '../hooks';
import { folderOf, makeTar } from '../tar';

export function TemplatesPage() {
  const { client } = useSession();
  const templates = useAsync(() => client.templates(), [client]);
  const status = useAsync(() => client.templateStatus(), [client]);
  const action = useAction();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [parallel, setParallel] = useState(1);
  const [varsText, setVarsText] = useState('');
  const [filter, setFilter] = useState('');

  const building = (status.data ?? []).length > 0;
  useInterval(() => {
    status.reload();
    templates.reload();
  }, 5000, building);

  const toggle = (name: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(name)) n.delete(name);
      else n.add(name);
      return n;
    });

  const build = async (names: string[]) => {
    let vars: Record<string, string>;
    try {
      vars = parseVars(varsText);
    } catch (e) {
      await action.run(() => Promise.reject(e));
      return;
    }
    await action.run(() => client.buildTemplates({ templates: names, parallel, vars }));
    status.reload();
  };

  const fetchLogs = useCallback((cursor: number) => client.templateLogs(cursor), [client]);
  const list = (templates.data ?? []).filter((t) => t.name.toLowerCase().includes(filter.toLowerCase()));
  const unbuilt = (templates.data ?? []).filter((t) => !t.built).map((t) => t.name);

  return (
    <>
      <Card
        title="All templates"
        actions={
          <button className="link" onClick={() => { templates.reload(); status.reload(); }}>
            refresh
          </button>
        }
      >
        <Loading show={templates.loading && !templates.data} />
        <ErrorBox error={templates.error} />
        <div className="row">
          <input placeholder="filter" value={filter} onChange={(e) => setFilter(e.target.value)} />
          <span className="muted small">
            {(templates.data ?? []).filter((t) => t.built).length} built / {(templates.data ?? []).length} total
          </span>
        </div>
        <table>
          <thead>
            <tr>
              <th />
              <th>Name</th>
              <th>Built</th>
              <th>OS</th>
              <th>Status</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {list.map((t) => (
              <tr key={t.name}>
                <td>
                  <input type="checkbox" checked={selected.has(t.name)} onChange={() => toggle(t.name)} />
                </td>
                <td>{t.name}</td>
                <td>
                  <span className={`badge ${t.built ? 'ok' : ''}`}>{t.built ? 'built' : 'not built'}</span>
                </td>
                <td>{t.os ?? ''}</td>
                <td className="small">{t.status ?? ''}</td>
                <td>
                  {t.built || t.own ? (
                    <button
                      className="danger"
                      disabled={action.busy || building}
                      onClick={async () => {
                        const after = t.own ? 'Its files on the server are deleted too.' : 'You can build it again.';
                        if (!window.confirm(`Delete the template ${t.name}? Ranges that are deployed keep working. ${after}`)) return;
                        await action.run(() => client.deleteTemplate(t.name));
                        templates.reload();
                      }}
                    >
                      Delete
                    </button>
                  ) : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <AddTemplate onAdded={templates.reload} />
      </Card>

      <Card title="Build">
        <details className="small">
          <summary className="muted">Packer variables</summary>
          <label className="field">
            <span>
              One <code>KEY=VALUE</code> per line. Every selected template that knows the variable gets it.
            </span>
            <textarea className="code" rows={4} value={varsText} onChange={(e) => setVarsText(e.target.value)} placeholder="iso_url=http://isos.lab/win11.iso" />
          </label>
        </details>
        <div className="row wrap">
          <label className="small">
            parallel
            <input type="number" min={1} max={10} value={parallel} onChange={(e) => setParallel(Math.max(1, Number(e.target.value) || 1))} style={{ width: '4em' }} />
          </label>
          <button className="primary" disabled={action.busy || selected.size === 0} onClick={() => build([...selected])}>
            Build selected ({selected.size})
          </button>
          <button disabled={action.busy || unbuilt.length === 0} onClick={() => build(['all'])} title="Build every template that is not built yet">
            Build all unbuilt ({unbuilt.length})
          </button>
          <button className="danger" disabled={action.busy} onClick={async () => { if (window.confirm('Abort running template builds?')) { await action.run(() => client.abortTemplates()); status.reload(); } }}>
            Abort builds
          </button>
        </div>
        <Notice message={action.message} />
        <ErrorBox error={action.error} />
      </Card>

      <Card title="Build status">
        <ErrorBox error={status.error} />
        {building ? (
          <ul>
            {(status.data ?? []).map((s, i) => (
              <li key={i}>
                <strong>{s.template}</strong> <span className="muted">building for {s.user}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">No templates are building.</p>
        )}
      </Card>

      <Card title="Build logs">
        <LogViewer fetchChunk={fetchLogs} follow={building} />
        <LogHistory name="builds" list={() => client.templateLogHistory()} open={(id) => client.templateLogByID(id)} />
      </Card>

      <ISOCard />
    </>
  );
}

function AddTemplate({ onAdded }: { onAdded: () => void }) {
  const { client } = useSession();
  const action = useAction();
  const [force, setForce] = useState(false);
  const add = async (files: File[]) => {
    const folder = folderOf(files);
    await action.run(
      async () => {
        if (!folder.files.some((f) => /\.pkr\.(hcl|json)$/.test(f.path))) throw new Error(`${folder.name} has no Packer file (*.pkr.hcl), so it is not a template.`);
        return client.uploadTemplate(makeTar(folder.files), force);
      },
      () => `Added ${folder.name}. Tick it in the list and build it.`,
    );
    onAdded();
  };
  return (
    <>
      <div className="row wrap">
        <PickButton folder label={action.busy ? 'Working…' : 'Add your own template'} disabled={action.busy} title="Choose the folder of the template" onPick={(f) => void add(f)} />
        <label className="small">
          <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> replace my template with the same name
        </label>
        <span className="muted small">A folder with one Packer file. Its build runs on the server, so add only what you trust.</span>
      </div>
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </>
  );
}

const size = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.ceil(bytes / 1e6)} MB`);

function ISOCard() {
  const { client, user } = useSession();
  const isos = useAsync(() => client.isos(), [client]);
  const action = useAction();
  const [url, setUrl] = useState('');
  const [checksum, setChecksum] = useState('');
  const [progress, setProgress] = useState<string>();

  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    await action.run(fn, ok ? () => ok : undefined);
    setProgress(undefined);
    isos.reload();
  };
  const upload = (file: File) =>
    run(async () => {
      if (!/^[A-Za-z0-9][A-Za-z0-9._+-]*\.(iso|img)$/.test(file.name)) throw new Error('Rename the file first: only letters, digits and . _ + - and it must end in .iso or .img.');
      if (isos.data?.some((i) => i.name === file.name) && !window.confirm(`${file.name} is already there. Replace it?`)) return false;
      setProgress(`0 % of ${size(file.size)}`);
      return client.uploadISO(file, (sent) => setProgress(sent < file.size ? `${Math.floor((100 * sent) / file.size)} % of ${size(file.size)}` : 'Uploaded. The server is storing it…'));
    });

  return (
    <Card title="ISO files" actions={<button className="link" onClick={isos.reload}>refresh</button>}>
      <p className="muted small">Installation discs on the server. Most templates download their own; use these for a template that needs a file of yours.</p>
      <Loading show={isos.loading && !isos.data} />
      <ErrorBox error={isos.error} />
      {isos.data?.length ? (
        <div className="table-scroll">
          <table>
            <tbody>
              {isos.data.map((i) => (
                <tr key={i.volid}>
                  <td>
                    {i.name}
                    <div className="muted small">{i.volid}</div>
                  </td>
                  <td className="nowrap">{size(i.size)}</td>
                  <td>
                    {user.isAdmin ? (
                      <button className="danger" disabled={action.busy} onClick={() => window.confirm(`Delete ${i.name} from the server?`) && run(() => client.deleteISO(i.name))}>
                        Delete
                      </button>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : isos.data ? (
        <p className="muted">None yet.</p>
      ) : null}
      {user.isAdmin ? (
        <form
          className="row wrap"
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => client.downloadISO(url.trim(), checksum.trim()), 'The server is downloading it. It shows in the list when it is done.');
          }}
        >
          <PickButton label="Upload a file" accept=".iso,.img" disabled={action.busy} onPick={([f]) => void upload(f)} />
          <span className="muted small">or let the server download it:</span>
          <input type="url" aria-label="ISO address" placeholder="https://…/file.iso" value={url} onChange={(e) => setUrl(e.target.value)} required style={{ flex: 1, minWidth: '14em' }} />
          <input aria-label="Checksum" placeholder="SHA-256 (optional)" value={checksum} onChange={(e) => setChecksum(e.target.value)} />
          <button type="submit" disabled={action.busy}>
            Download
          </button>
        </form>
      ) : (
        <p className="muted small">Only admins can add and delete them.</p>
      )}
      {progress ? <p>{progress} – stay on this page.</p> : null}
      <Notice message={action.message} />
      <ErrorBox error={action.error} />
    </Card>
  );
}
