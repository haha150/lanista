import { ErrorBox, Loading } from '../components';
import { useSession } from '../context';
import { groupTags } from '../deployTags';
import { useAsync } from '../hooks';

/** The steps of a deploy, to run only some of them. */
export function DeployTags({ value, onChange }: { value: string[]; onChange: (tags: string[]) => void }) {
  const { client } = useSession();
  const tags = useAsync(() => client.deployTags(), [client]);
  return (
    <>
      <p className="muted small">
        Nothing ticked: everything runs. Use this to save time when you changed one thing in a range that is deployed already.{' '}
        {value.length ? (
          <button type="button" className="link" onClick={() => onChange([])}>
            clear all {value.length}
          </button>
        ) : null}
      </p>
      <Loading show={tags.loading && !tags.data} />
      <ErrorBox error={tags.error} />
      <div className="tags">
        {groupTags(tags.data ?? []).map(([name, all]) => (
          <fieldset key={name}>
            <legend>{name}</legend>
            {all.map(({ tag, does }) => (
              <label key={tag}>
                <input type="checkbox" checked={value.includes(tag)} onChange={(e) => onChange(e.target.checked ? [...value, tag] : value.filter((t) => t !== tag))} />
                <span>
                  <b>{tag}</b>
                  {does ? <span className="muted"> {does}</span> : null}
                </span>
              </label>
            ))}
          </fieldset>
        ))}
      </div>
    </>
  );
}
